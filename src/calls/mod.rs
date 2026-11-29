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
mod status;
mod worker;

use crate::media::Source;
use crate::ChatId;
use crate::{error::TgCallsError, CallEvent};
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
        Self {
            client,
            active: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            handlers: Arc::new(std::sync::Mutex::new(Handlers::default())),
            max_concurrent,
            defaults,
        }
    }

    fn source(&self, source: impl Into<Source>) -> Source {
        let d = &self.defaults;
        source.into().or_defaults(d.audio, d.video, &d.binaries)
    }

    /// Registers a handler for [`CallEvent`] across every tracked chat -
    /// stream end, participant changes, unexpected removal, the call
    /// ending. Set before a chat's first `play()`/`record()` - a chat
    /// already joined won't pick up a handler registered after the fact.
    pub fn on_event(&self, handler: impl Fn(ChatId, CallEvent) + Send + Sync + 'static) {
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

    /// Joins and streams `source`, or switches the stream if already joined.
    /// Starts a new voice chat first if none is active yet. Takes a path or
    /// URL, or a [`Source`] for control over quality and routing: the file
    /// is read by ntgcalls itself when it can, and ffmpeg only runs for what
    /// it cannot read. For a custom mix (devices, external frames) use
    /// [`Calls::play_media`]; for screen share, camera and mic changes
    /// mid-call use [`Calls::set_screen`], [`Calls::set_video`] and
    /// [`Calls::set_audio`].
    pub async fn play(
        &self,
        chat_id: impl Into<ChatId>,
        source: impl Into<Source>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let resolved = self.source(source).resolve().await;
        let worker = self.get_or_create(chat_id).await?;
        worker
            .send(|r| Command::Play(resolved.media, resolved.duration, r))
            .await
    }

    /// Joins and streams exactly `media`, or switches to it if already
    /// joined: any mix of mic, camera and screen, custom resolution,
    /// devices or external frames. Starts a new voice chat first if none is
    /// active yet. Sources left as `None` are removed.
    pub async fn play_media(
        &self,
        chat_id: impl Into<ChatId>,
        media: MediaDescription,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let worker = self.get_or_create(chat_id).await?;
        worker.send(|r| Command::Play(media, None, r)).await
    }

    /// Restarts the stream at `offset` into `source`: fast, keyframe-based,
    /// not frame-accurate, and done by ffmpeg. Joins first if not already in
    /// the call. Only meaningful for a seekable source, not a live stream.
    pub async fn seek(
        &self,
        chat_id: impl Into<ChatId>,
        source: impl Into<Source>,
        offset: Duration,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let resolved = self.source(source).seek(offset).resolve().await;
        let worker = self.get_or_create(chat_id).await?;
        worker
            .send(|r| Command::Seek(resolved.media, resolved.duration, offset, r))
            .await
    }

    /// Records `media` (see `Media::record_audio`/`record_video`/
    /// `record_screen`), joining silently first if not already in the call.
    pub async fn record(
        &self,
        chat_id: impl Into<ChatId>,
        media: MediaDescription,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get_or_create(chat_id)
            .await?
            .send(|r| Command::Record(media, r))
            .await
    }

    /// How far into the current stream `chat_id` is. `total`/`remaining`
    /// are `None` for sources ffprobe couldn't measure (a live stream, a
    /// device, a recording target).
    pub async fn progress(&self, chat_id: impl Into<ChatId>) -> Result<Progress, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Progress).await
    }

    /// A one-call snapshot of `chat_id`'s call: joined state, call type,
    /// connection mode, mute/video-pause flags, and progress - instead of
    /// five separate round trips.
    pub async fn status(&self, chat_id: impl Into<ChatId>) -> Result<CallStatus, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Status).await
    }

    /// Leaves `chat_id`'s call and tears down its worker thread.
    pub async fn leave(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let worker = self.get(chat_id).await?;
        let result = worker.send(Command::Leave).await;
        self.active.lock().await.remove(&chat_id);
        result
    }

    /// Joins `chat_id`'s call again and restores its sources, see
    /// [`crate::Call::rejoin`].
    pub async fn rejoin(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Rejoin).await
    }

    pub async fn pause(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Pause).await
    }

    pub async fn resume(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Resume).await
    }

    pub async fn mute(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Mute).await
    }

    pub async fn unmute(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Unmute).await
    }

    pub async fn set_volume(
        &self,
        chat_id: impl Into<ChatId>,
        user_id: i64,
        volume: i32,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(|r| Command::SetVolume(user_id, volume, r))
            .await
    }

    /// Camera on (`Some`), swapped, or off (`None`), without touching the
    /// mic or screen. Works at any time while joined.
    pub async fn set_video(
        &self,
        chat_id: impl Into<ChatId>,
        camera: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(|r| Command::SetVideo(camera, r))
            .await
    }

    /// Sets, swaps or removes the outgoing audio source. To silence the mic
    /// while keeping the source, use [`Calls::mute`].
    pub async fn set_audio(
        &self,
        chat_id: impl Into<ChatId>,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(|r| Command::SetAudio(microphone, r))
            .await
    }

    /// Posts a text message in `chat_id`'s call live chat (voice chats only).
    /// Incoming messages arrive as [`CallEvent::Message`].
    pub async fn send_message(
        &self,
        chat_id: impl Into<ChatId>,
        text: impl Into<String>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let text = text.into();
        self.get(chat_id)
            .await?
            .send(|r| Command::SendMessage(text, r))
            .await
    }

    /// Starts screen sharing (`Some`), swaps the shared source, or stops
    /// sharing (`None`).
    pub async fn set_screen(
        &self,
        chat_id: impl Into<ChatId>,
        screen: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(|r| Command::SetScreen(screen, r))
            .await
    }

    /// Replaces everything `chat_id` is capturing or playing back, in one
    /// call. See [`crate::Call::set_sources`]. This does not track progress; use
    /// [`Calls::play_media`] when you want `progress()` and `seek()`.
    pub async fn set_sources(
        &self,
        chat_id: impl Into<ChatId>,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let media = media.clone();
        self.get(chat_id)
            .await?
            .send(|r| Command::SetSources(mode, media, r))
            .await
    }

    /// Subscribes to a remote video stream in `chat_id`. See
    /// [`crate::Call::add_incoming_video`]. The manager already does this
    /// automatically as participants' video changes.
    pub async fn add_incoming_video(
        &self,
        chat_id: impl Into<ChatId>,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        let chat_id = chat_id.into().get();
        let endpoint = endpoint.to_owned();
        let groups = ssrc_groups.to_vec();
        self.get(chat_id)
            .await?
            .send(|r| Command::AddIncomingVideo(user_id, endpoint, groups, r))
            .await
    }

    pub async fn remove_incoming_video(
        &self,
        chat_id: impl Into<ChatId>,
        endpoint: &str,
    ) -> Result<bool, TgCallsError> {
        let chat_id = chat_id.into().get();
        let endpoint = endpoint.to_owned();
        self.get(chat_id)
            .await?
            .send(|r| Command::RemoveIncomingVideo(endpoint, r))
            .await
    }

    /// Raw seconds ntgcalls has played for the stream, accumulated over the
    /// whole session. [`Calls::progress`] is the per-track version.
    pub async fn played_seconds(
        &self,
        chat_id: impl Into<ChatId>,
        mode: StreamMode,
    ) -> Result<u64, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(|r| Command::PlayedSeconds(mode, r))
            .await
    }

    /// CPU used by `chat_id`'s native call stack, as a fraction of one core.
    pub async fn cpu_usage(&self, chat_id: impl Into<ChatId>) -> Result<f64, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::CpuUsage).await
    }

    /// Current mute / pause / camera / screen flags for `chat_id`.
    pub async fn media_state(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<MediaState, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::MediaState).await
    }

    /// What `chat_id` is currently capturing (mic, camera, screen).
    pub async fn current_media(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<MediaDescription, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::CurrentMedia).await
    }

    /// Pushes one raw frame into a source configured with
    /// `MediaSource::External` (see `Media::external_video` and
    /// `Media::external_audio`).
    pub async fn send_external_frame(
        &self,
        chat_id: impl Into<ChatId>,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let data = frame.to_vec();
        let frame_data = frame_data.clone();
        self.get(chat_id)
            .await?
            .send(|r| Command::ExternalFrame(device, data, frame_data, r))
            .await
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

    pub async fn get_participants(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<Vec<tl::types::GroupCallParticipant>, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(Command::GetParticipants)
            .await
    }

    pub async fn call_type(&self, chat_id: impl Into<ChatId>) -> Result<CallType, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::CallType).await
    }

    pub async fn connection_mode(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<ConnectionMode, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::ConnectionMode).await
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
            next.run(update).await
        })
    }
}
