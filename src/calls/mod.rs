//! High-level chat-keyed manager on top of [`Call`].
//!
//! `ntgcalls::NTgCalls` is `Send` but deliberately not `Sync` - the native
//! instance can move between threads but two threads can never touch it at
//! once. Every one of its methods takes `&self` internally, so any async
//! call into it captures `&NTgCalls` across an internal await, which can
//! never be `Send` regardless of how `Call` itself is wrapped. There's no
//! way around this other than the standard fix for a `Send`-not-`Sync`
//! resource: give each chat's `Call` a dedicated thread that owns it for
//! life, and talk to it only through channels. That's what this module is.
//! [`CallsBuilder::max_concurrent`] caps how many of those threads can
//! exist at once, for anyone running enough chats that this starts to
//! matter.

mod builder;
mod events;
mod play;
mod query;
mod status;
mod worker;

use crate::media::Source;
use crate::{error::TgCallsError, GroupEvent};
use crate::{ChatId, ConferenceCalls, P2PCall};
use ferogram::middleware::{BoxFuture, Middleware, Next};
use ferogram::tl;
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
    /// Works alongside [`Calls::on_event`] and needs no setup before a chat's
    /// first call, unlike the callbacks.
    pub fn events(&self) -> Events {
        Events::new(&self.bus)
    }

    /// The encrypted conference calls. Shares this manager's client, limit and
    /// middleware, so registering `Calls` as middleware routes both.
    pub fn conference(&self) -> &ConferenceCalls {
        &self.conferences
    }

    /// A one to one call with `user_id`. The call is driven by hand, see [`P2PCall`].
    pub fn p2p(&self, user_id: i64) -> P2PCall {
        P2PCall::new(self.client.clone(), user_id)
    }

    fn source(&self, source: impl Into<Source>) -> Source {
        let d = &self.defaults;
        source.into().or_defaults(d.audio, d.video, &d.binaries)
    }

    /// Registers a handler for [`GroupEvent`] across every tracked chat -
    /// stream end, participant changes, unexpected removal, the call
    /// ending. Set before a chat's first `play()`/`record()` - a chat
    /// already joined won't pick up a handler registered after the fact.
    pub fn on_event(&self, handler: impl Fn(ChatId, GroupEvent) + Send + Sync + 'static) {
        self.handlers.lock().unwrap().event = Some(Arc::new(handler));
    }

    /// Registers a callback for raw decoded frames from every tracked chat
    /// (see [`crate::Call::on_frames`]; the first argument is the `chat_id`). Same
    /// timing rule as [`Calls::on_event`]: set it before a chat's first
    /// `play()`/`record()`. Fires on ntgcalls' native thread - keep it cheap.
    pub fn on_frames(
        &self,
        handler: impl Fn(ChatId, StreamMode, StreamDevice, Vec<Frame>) + Send + Sync + 'static,
    ) {
        self.handlers.lock().unwrap().frames = Some(Arc::new(handler));
    }

    /// Registers a callback for remote video sources appearing or
    /// disappearing, from every tracked chat. See [`Calls::on_frames`].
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

        // Spawned outside the lock: starting a worker (an OS thread plus
        // its own Tokio runtime) shouldn't hold up lookups for every other
        // chat while it happens. If two callers race for the same
        // chat_id, the loser's worker is simply dropped here - its thread
        // exits on its own once the sender goes away, since nothing was
        // ever joined on it yet.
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

    /// Leaves every tracked chat concurrently and tears down their worker
    /// threads. Returns each chat's leave result, so one bad chat doesn't
    /// block reporting on the rest.
    ///
    /// Not a `Drop` impl - `Calls` is cheap to clone (every clone shares the
    /// same state), so tying shutdown to one clone's lifetime would fire at
    /// the wrong time whenever any clone happened to drop first. Call this
    /// once, yourself, from your own shutdown handling (e.g. on Ctrl+C).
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

    /// Broadcasts a `GroupCallParticipants` update to every tracked chat;
    /// each worker checks whether it's actually theirs before acting on it.
    /// Runs automatically once `Calls` is registered as middleware.
    async fn route_update(&self, u: &tl::types::UpdateGroupCallParticipants) {
        let workers: Vec<_> = self.active.lock().await.values().cloned().collect();
        for worker in workers {
            let _ = worker.tx.send(Command::RouteUpdate(u.clone()));
        }
    }

    /// Same broadcast-and-let-the-worker-check pattern, for a discarded
    /// group call (the voice chat ending for everyone).
    async fn route_message(&self, u: &tl::types::UpdateGroupCallMessage) {
        let workers: Vec<_> = self.active.lock().await.values().cloned().collect();
        for worker in workers {
            let _ = worker.tx.send(Command::RouteMessage(u.clone()));
        }
    }

    async fn route_call_ended(&self, discarded_id: i64) {
        let workers: Vec<_> = self.active.lock().await.values().cloned().collect();
        for worker in workers {
            let _ = worker.tx.send(Command::RouteCallEnded(discarded_id));
        }
    }
}
impl Middleware for Calls {
    fn call(&self, update: Update, next: Next) -> BoxFuture {
        let calls = self.clone();
        Box::pin(async move {
            if let Update::Raw(raw) = &update {
                match &raw.inner {
                    tl::enums::Update::GroupCallParticipants(u) => {
                        calls.route_update(u).await;
                    }
                    tl::enums::Update::GroupCallMessage(u) => {
                        calls.route_message(u).await;
                    }
                    tl::enums::Update::GroupCall(u) => {
                        if let tl::enums::GroupCall::Discarded(d) = &u.call {
                            calls.route_call_ended(d.id).await;
                        }
                    }
                    _ => {}
                }
            }
            calls.conferences.call(update, next).await
        })
    }
}
