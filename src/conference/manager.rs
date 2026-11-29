use super::*;
use crate::error::TgCallsError;
use crate::ChatId;
use ferogram::middleware::{BoxFuture, Middleware, Next};
use ferogram::tl;
use ferogram::Update;
use ntgcalls::MediaDescription;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A [`ConferenceEvent`] handler tagged with which chat it's for -
/// `ConferenceCalls` covers many chats, unlike a single `ConferenceCall`'s
/// handler.
pub(super) type ManagerEventHandler = Arc<dyn Fn(ChatId, ConferenceEvent) + Send + Sync>;

/// Chat-keyed manager on top of [`crate::ConferenceCall`] - the `Calls` equivalent
/// for conferences. One instance covers every chat your client runs a
/// conference in; register it once as middleware and `UpdateGroupCallChainBlocks`
/// gets routed to the right chat automatically, the same way `Calls`
/// auto-routes `UpdateGroupCallParticipants`.
///
/// Each tracked chat still gets its own dedicated actor thread underneath
/// (see the module docs for why) - this type just keeps a `chat_id ->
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

    /// Registers a handler for [`ConferenceEvent`] across every tracked
    /// chat. Set before a chat's first `create()`/`join()` - a chat
    /// already started won't pick up a handler registered after the fact
    /// (same rule as `Calls::on_event`).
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

        // Spawned outside the lock: starting a conference (an OS thread
        // plus its own Tokio runtime) shouldn't hold up lookups for every
        // other chat while it happens. If two callers race for the same
        // chat_id, the loser's conference is simply dropped here - its
        // thread exits on its own once the sender goes away, since
        // nothing was ever joined on it yet (same rule as
        // `Calls::get_or_create`).
        let handler = self.event_handler.lock().unwrap().clone();
        let bus = self.bus.clone();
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

    /// Starts or joins `chat_id`'s conference with any [`ConferenceTarget`] -
    /// `create`/`join` below cover the two common cases; use this directly
    /// for [`ConferenceTarget::JoinBySlug`]/[`ConferenceTarget::JoinByInviteMessage`]
    /// (e.g. via [`ConferenceInvite::target`]), which don't have their own
    /// dedicated manager method since there's no single natural `chat_id`
    /// to key a slug-joined conference under - that choice is yours.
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

    /// Starts a brand new conference in `chat_id` and rings everyone in
    /// `invite`. Ring more people later with [`crate::ConferenceCalls::invite`].
    /// Whether video is signaled is derived from `media`, not a separate
    /// flag - see `media_has_video`.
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

    /// Joins (or rejoins) an existing conference already linked to
    /// `chat_id`. `last_block` if you already have one cached for this
    /// chat (e.g. persisted from a previous run) - `None` for a fresh
    /// join. For joining via a shared link or an explicit invite message
    /// instead, use [`Self::start`] with [`ConferenceTarget::JoinBySlug`] /
    /// [`ConferenceTarget::JoinByInviteMessage`] - see
    /// [`ConferenceTarget::Join`]'s docs for why those aren't the same
    /// thing as this.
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

    /// Rings another user into `chat_id`'s already-running conference. See
    /// [`crate::ConferenceCall::invite`] - `video: None` auto-derives from
    /// whatever's playing, `Some(v)` overrides it for this invite.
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

    /// Leaves every tracked chat concurrently and tears down their worker
    /// threads. Not a `Drop` impl for the same reason as `Calls::shutdown` -
    /// call it yourself from your own shutdown handling.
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

    /// Broadcasts an `UpdateGroupCallChainBlocks` to every tracked chat;
    /// each one checks whether it's actually theirs before acting on it
    /// (see [`crate::ConferenceCall::apply_chain_blocks`]). Runs automatically
    /// once `ConferenceCalls` is registered as middleware.
    pub(super) async fn route_encrypted_message(
        &self,
        u: &tl::types::UpdateGroupCallEncryptedMessage,
    ) {
        let conferences: Vec<_> = self.active.lock().await.values().cloned().collect();
        for conference in conferences {
            conference.apply_encrypted_message(u);
        }
    }

    pub(super) async fn route_chain_blocks(&self, u: &tl::types::UpdateGroupCallChainBlocks) {
        let conferences: Vec<_> = self.active.lock().await.values().cloned().collect();
        for conference in conferences {
            conference.apply_chain_blocks(u);
        }
    }
}
impl Middleware for ConferenceCalls {
    fn call(&self, update: Update, next: Next) -> BoxFuture {
        let conferences = self.clone();
        Box::pin(async move {
            if let Update::Raw(raw) = &update {
                if let tl::enums::Update::GroupCallChainBlocks(u) = &raw.inner {
                    conferences.route_chain_blocks(u).await;
                }
                if let tl::enums::Update::GroupCallEncryptedMessage(u) = &raw.inner {
                    conferences.route_encrypted_message(u).await;
                }
            }
            next.run(update).await
        })
    }
}
