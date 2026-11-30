//! High-level chat-keyed manager on top of [`Call`].

mod builder;
mod events;
mod play;
mod query;
mod status;
mod worker;

use crate::media::Source;
use crate::mtproto::{self, GroupCallUpdate};
use crate::{error::TgCallsError, GroupEvent};
use crate::{ChatId, ConferenceCalls, P2PCall};
use ferogram::middleware::{BoxFuture, Middleware, Next};
use ferogram::Update;
use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, Frame, FrameData, MediaDescription, MediaState,
    RemoteSource, SsrcGroup, StreamDevice, StreamMode, VideoDescription,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

pub use builder::CallsBuilder;
use builder::Defaults;
pub(crate) use events::Bus;
pub use events::{Event, Events};
pub use status::*;
use worker::*;

/// Chat-keyed manager on top of [`crate::Call`]. One instance covers every chat
/// your bot is in; register it once as middleware and video auto-subscribe
/// works everywhere for free.
///
/// ```rust,no_run
/// # use ferogram::filters::Dispatcher;
/// # use tgcalls::Calls;
/// # async fn example(client: ferogram::Client) {
/// let calls = Calls::new(client);
/// let mut dp = Dispatcher::new();
/// dp.middleware(calls.clone());
///
/// calls.play(-100123456789, "video.mp4").await.unwrap();
/// # }
/// ```
#[derive(Clone)]
pub struct Calls {
    client: ferogram::Client,
    active: Arc<tokio::sync::Mutex<HashMap<i64, Worker>>>,
    handlers: Arc<std::sync::Mutex<Handlers>>,
    max_concurrent: Option<usize>,
    defaults: Defaults,
    conferences: ConferenceCalls,
    bus: Bus,
}

impl Calls {
    pub fn new(client: ferogram::Client) -> Self {
        Self::builder(client).build()
    }

    pub fn builder(client: ferogram::Client) -> CallsBuilder {
        CallsBuilder::new(client)
    }

    fn from_parts(
        client: ferogram::Client,
        max_concurrent: Option<usize>,
        defaults: Defaults,
    ) -> Self {
        let bus = events::bus();
        let handlers = Handlers {
            bus: Some(bus.clone()),
            ..Handlers::default()
        };
        Self {
            conferences: ConferenceCalls::new(client.clone(), max_concurrent, bus.clone()),
            client,
            active: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            handlers: Arc::new(std::sync::Mutex::new(handlers)),
            max_concurrent,
            defaults,
            bus,
        }
    }

    /// Every group and conference event as a stream you can `await` in a loop.
    pub fn events(&self) -> Events {
        Events::new(&self.bus)
    }

    /// The encrypted conference calls.
    pub fn conference(&self) -> &ConferenceCalls {
        &self.conferences
    }

    /// A one to one call with `user_id`.
    pub fn p2p(&self, user_id: i64) -> P2PCall {
        P2PCall::new(self.client.clone(), user_id)
    }

    fn source(&self, source: impl Into<Source>) -> Source {
        let d = &self.defaults;
        source.into().or_defaults(d.audio, d.video, &d.binaries)
    }

    /// Registers a handler for [`GroupEvent`] across every tracked chat, stream end, participant changes, unexpected removal, the call ending.
    pub fn on_event(&self, handler: impl Fn(ChatId, GroupEvent) + Send + Sync + 'static) {
        self.handlers.lock().unwrap().event = Some(Arc::new(handler));
    }

    /// Registers a callback for raw decoded frames from every tracked chat (see [`crate::Call::on_frames`]; the first argument is the `chat_id`).
    pub fn on_frames(
        &self,
        handler: impl Fn(ChatId, StreamMode, StreamDevice, Vec<Frame>) + Send + Sync + 'static,
    ) {
        self.handlers.lock().unwrap().frames = Some(Arc::new(handler));
    }

    /// Registers a callback for remote video sources appearing or disappearing, from every tracked chat.
    pub fn on_remote_source_change(
        &self,
        handler: impl Fn(ChatId, RemoteSource) + Send + Sync + 'static,
    ) {
        self.handlers.lock().unwrap().remote_source = Some(Arc::new(handler));
    }

    async fn get_or_create(&self, chat_id: i64) -> Result<Worker, TgCallsError> {
        if let Some(worker) = self.active.lock().await.get(&chat_id) {
            return Ok(worker.clone());
        }

        if let Some(max) = self.max_concurrent {
            if self.active.lock().await.len() >= max {
                return Err(TgCallsError::TooManyConcurrentCalls(max));
            }
        }

        let handlers = self.handlers.lock().unwrap().clone();
        let worker = Worker::spawn(self.client.clone(), chat_id, handlers);

        let mut active = self.active.lock().await;
        Ok(active.entry(chat_id).or_insert(worker).clone())
    }

    async fn get(&self, chat_id: i64) -> Result<Worker, TgCallsError> {
        self.active
            .lock()
            .await
            .get(&chat_id)
            .cloned()
            .ok_or(TgCallsError::NotJoined)
    }

    /// Chats that currently have a tracked call.
    pub async fn chats(&self) -> Vec<ChatId> {
        self.active
            .lock()
            .await
            .keys()
            .copied()
            .map(ChatId::from)
            .collect()
    }

    /// Leaves every tracked chat concurrently and tears down their worker threads.
    pub async fn shutdown(&self) -> Vec<(ChatId, Result<(), TgCallsError>)> {
        let chat_ids: Vec<i64> = self.active.lock().await.keys().copied().collect();

        let mut tasks = tokio::task::JoinSet::new();
        for chat_id in chat_ids {
            let calls = self.clone();
            tasks.spawn(async move {
                let result = calls.leave(chat_id).await;
                (ChatId::from(chat_id), result)
            });
        }

        let mut results = Vec::new();
        while let Some(joined) = tasks.join_next().await {
            if let Ok(pair) = joined {
                results.push(pair);
            }
        }
        results.extend(self.conferences.shutdown().await);
        results
    }

    pub async fn is_joined(&self, chat_id: impl Into<ChatId>) -> bool {
        let chat_id = chat_id.into().get();
        let Some(worker) = self.active.lock().await.get(&chat_id).cloned() else {
            return false;
        };
        let (tx, rx) = oneshot::channel();
        if worker.tx.send(Command::IsJoined(tx)).is_err() {
            return false;
        }
        rx.await.unwrap_or(false)
    }

    async fn route(&self, update: GroupCallUpdate) {
        let workers: Vec<_> = self.active.lock().await.values().cloned().collect();
        for worker in workers {
            let command = match &update {
                GroupCallUpdate::Participants(u) => Command::RouteUpdate(u.clone()),
                GroupCallUpdate::Message(m) => Command::RouteMessage(m.clone()),
                GroupCallUpdate::Ended(id) => Command::RouteCallEnded(*id),
                _ => return,
            };
            let _ = worker.tx.send(command);
        }
    }
}
impl Middleware for Calls {
    fn call(&self, update: Update, next: Next) -> BoxFuture {
        let calls = self.clone();
        Box::pin(async move {
            if let Some(group_update) = mtproto::group_call_update(&update) {
                calls.route(group_update).await;
            }
            calls.conferences.call(update, next).await
        })
    }
}
