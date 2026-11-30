use super::*;
use crate::error::TgCallsError;
use crate::mtproto::{self, GroupCallUpdate};
use crate::ChatId;
use ferogram::middleware::{BoxFuture, Middleware, Next};
use ferogram::Update;
use ntgcalls::MediaDescription;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) type ManagerEventHandler = Arc<dyn Fn(ChatId, ConferenceEvent) + Send + Sync>;

/// Chat-keyed manager on top of [`crate::ConferenceCall`], the `Calls` equivalent
/// for conferences. One instance covers every chat your client runs a
/// conference in; register it once as middleware and `UpdateGroupCallChainBlocks`
/// gets routed to the right chat automatically, the same way `Calls`
/// auto-routes `UpdateGroupCallParticipants`.
///
/// Each tracked chat still gets its own dedicated actor thread underneath
/// (see the module docs for why), this type just keeps a `chat_id ->
/// ConferenceCall` map and broadcasts routed updates to all of them, each
/// one self-filtering by call id (see [`crate::ConferenceCall::apply_chain_blocks`]).
///
/// Get it from [`Calls::conference`](crate::Calls::conference); registering
/// `Calls` as middleware routes the conference updates too.
///
/// ```rust,no_run
/// # use ferogram::filters::Dispatcher;
/// # use tgcalls::Calls;
/// # async fn example(client: ferogram::Client) {
/// let calls = Calls::new(client);
/// let mut dp = Dispatcher::new();
/// dp.middleware(calls.clone());
///
/// calls.conference().create(-100123456789, vec![987654321], None).await.unwrap();
/// # }
/// ```
#[derive(Clone)]
pub struct ConferenceCalls {
    pub(super) client: ferogram::Client,
    pub(super) active: Arc<tokio::sync::Mutex<HashMap<i64, Arc<ConferenceCall>>>>,
    pub(super) event_handler: Arc<Mutex<Option<ManagerEventHandler>>>,
    pub(super) bus: crate::calls::Bus,
    pub(super) max_concurrent: Option<usize>,
}

impl ConferenceCalls {
    pub(crate) fn new(
        client: ferogram::Client,
        max_concurrent: Option<usize>,
        bus: crate::calls::Bus,
    ) -> Self {
        Self {
            client,
            active: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            event_handler: Arc::new(Mutex::new(None)),
            max_concurrent,
            bus,
        }
    }

    /// Registers a handler for [`ConferenceEvent`] across every tracked chat.
    pub fn on_event(&self, handler: impl Fn(ChatId, ConferenceEvent) + Send + Sync + 'static) {
        *self.event_handler.lock().unwrap() = Some(Arc::new(handler));
    }

    pub(super) async fn get_or_create(
        &self,
        chat_id: i64,
    ) -> Result<Arc<ConferenceCall>, TgCallsError> {
        if let Some(conference) = self.active.lock().await.get(&chat_id) {
            return Ok(conference.clone());
        }

        if let Some(max) = self.max_concurrent {
            if self.active.lock().await.len() >= max {
                return Err(TgCallsError::TooManyConcurrentCalls(max));
            }
        }

        let handler = self.event_handler.lock().unwrap().clone();
        let bus = self.bus.clone();
        // built outside the lock so starting a thread does not block lookups for other chats.
        let conference = Arc::new(ConferenceCall::new(
            self.client.clone(),
            chat_id,
            move |event| {
                let chat = ChatId::from(chat_id);
                if let Some(handler) = &handler {
                    handler(chat, event.clone());
                }
                let _ = bus.send((chat, event.into()));
            },
        ));

        let mut active = self.active.lock().await;
        Ok(active.entry(chat_id).or_insert(conference).clone())
    }

    pub(super) async fn get(&self, chat_id: i64) -> Result<Arc<ConferenceCall>, TgCallsError> {
        self.active
            .lock()
            .await
            .get(&chat_id)
            .cloned()
            .ok_or(TgCallsError::NotJoined)
    }

    /// Starts or joins `chat_id`'s conference with any [`ConferenceTarget`].
    pub async fn start(
        &self,
        chat_id: impl Into<ChatId>,
        target: ConferenceTarget,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let conference = self.get_or_create(chat_id).await?;
        conference.start(target, media).await
    }

    /// Starts a brand new conference in `chat_id` and rings everyone in `invite`.
    pub async fn create(
        &self,
        chat_id: impl Into<ChatId>,
        invite: Vec<i64>,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.start(chat_id, ConferenceTarget::Create { invite }, media)
            .await
    }

    /// Joins (or rejoins) an existing conference already linked to `chat_id`.
    pub async fn join(
        &self,
        chat_id: impl Into<ChatId>,
        last_block: Option<Vec<u8>>,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.start(chat_id, ConferenceTarget::Join { last_block }, media)
            .await
    }

    /// Rings another user into `chat_id`'s already-running conference.
    pub async fn invite(
        &self,
        chat_id: impl Into<ChatId>,
        user_id: i64,
        video: Option<bool>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.invite(user_id, video).await
    }

    /// See [`crate::ConferenceCall::rejoin`].
    pub async fn rejoin(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.rejoin().await
    }

    /// See [`crate::ConferenceCall::remove`].
    pub async fn remove(
        &self,
        chat_id: impl Into<ChatId>,
        user_ids: Vec<i64>,
        only_left: bool,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.remove(user_ids, only_left).await
    }

    /// Chats with a tracked conference.
    pub async fn chats(&self) -> Vec<ChatId> {
        self.active
            .lock()
            .await
            .keys()
            .copied()
            .map(ChatId::from)
            .collect()
    }

    /// Leaves `chat_id`'s conference and tears down its worker thread.
    pub async fn leave(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let conference = self.get(chat_id).await?;
        let result = conference.leave().await;
        self.active.lock().await.remove(&chat_id);
        result
    }

    /// Leaves every tracked chat concurrently and tears down their worker threads.
    pub async fn shutdown(&self) -> Vec<(ChatId, Result<(), TgCallsError>)> {
        let chat_ids: Vec<i64> = self.active.lock().await.keys().copied().collect();

        let mut tasks = tokio::task::JoinSet::new();
        for chat_id in chat_ids {
            let conferences = self.clone();
            tasks.spawn(async move {
                let result = conferences.leave(chat_id).await;
                (ChatId::from(chat_id), result)
            });
        }

        let mut results = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            if let Ok(pair) = joined {
                results.push(pair);
            }
        }
        results
    }

    async fn route(&self, update: GroupCallUpdate) {
        let conferences: Vec<_> = self.active.lock().await.values().cloned().collect();
        for conference in conferences {
            match &update {
                GroupCallUpdate::ChainBlocks(b) => conference.push_blocks(b.clone()),
                GroupCallUpdate::Encrypted(m) => conference.push_message(m.clone()),
                _ => return,
            }
        }
    }
}
impl Middleware for ConferenceCalls {
    fn call(&self, update: Update, next: Next) -> BoxFuture {
        let conferences = self.clone();
        Box::pin(async move {
            if let Some(group_update) = mtproto::group_call_update(&update) {
                conferences.route(group_update).await;
            }
            next.run(update).await
        })
    }
}
