use super::*;
use crate::error::TgCallsError;
use ferogram::middleware::{BoxFuture, Middleware, Next};
use ferogram::tl;
use ferogram::Update;
use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, FrameData, MediaDescription, MediaState, SsrcGroup,
    StreamDevice, StreamMode, VideoDescription,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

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
/// ```rust,no_run
/// # use ferogram::filters::Dispatcher;
/// # use tgcalls::ConferenceCalls;
/// # async fn example(client: ferogram::Client) {
/// let conferences = ConferenceCalls::new(client);
/// let mut dp = Dispatcher::new();
/// dp.middleware(conferences.clone());
///
/// conferences.create(-100123456789, vec![987654321], None).await.unwrap();
/// # }
/// ```
/// A [`ConferenceEvent`] handler tagged with which chat it's for -
/// `ConferenceCalls` covers many chats, unlike a single `ConferenceCall`'s
/// handler.
pub(super) type ManagerEventHandler = Arc<dyn Fn(i64, ConferenceEvent) + Send + Sync>;

#[derive(Clone)]
pub struct ConferenceCalls {
    client: ferogram::Client,
    active: Arc<tokio::sync::Mutex<HashMap<i64, Arc<ConferenceCall>>>>,
    event_handler: Arc<Mutex<Option<ManagerEventHandler>>>,
    max_concurrent: Option<usize>,
}

impl ConferenceCalls {
    pub fn new(client: ferogram::Client) -> Self {
        Self {
            client,
            active: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            event_handler: Arc::new(Mutex::new(None)),
            max_concurrent: None,
        }
    }

    /// Same as [`crate::ConferenceCalls::new`], but caps how many chats can have
    /// an active conference at once. Each tracked chat gets its own
    /// dedicated actor thread (see the module docs) - fine at tens or low
    /// hundreds of concurrent conferences, but unbounded growth isn't free
    /// at very high counts. `start`/`create`/`join` return
    /// [`TgCallsError::TooManyConcurrentCalls`] instead of starting a new
    /// conference once the limit is hit; chats already active are
    /// unaffected (same rule as `Calls::with_concurrency_limit`).
    pub fn with_concurrency_limit(client: ferogram::Client, max_concurrent: usize) -> Self {
        Self {
            max_concurrent: Some(max_concurrent),
            ..Self::new(client)
        }
    }

    /// Registers a handler for [`ConferenceEvent`] across every tracked
    /// chat. Set before a chat's first `create()`/`join()` - a chat
    /// already started won't pick up a handler registered after the fact
    /// (same rule as `Calls::on_event`).
    pub fn on_event(&self, handler: impl Fn(i64, ConferenceEvent) + Send + Sync + 'static) {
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
        let conference = Arc::new(ConferenceCall::new(
            self.client.clone(),
            chat_id,
            move |event| {
                if let Some(handler) = &handler {
                    handler(chat_id, event);
                }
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
        chat_id: i64,
        target: ConferenceTarget,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let conference = self.get_or_create(chat_id).await?;
        conference.start(target, media).await
    }

    /// Starts a brand new conference in `chat_id` and rings everyone in
    /// `invite`. Ring more people later with [`crate::ConferenceCalls::invite`].
    /// Whether video is signaled is derived from `media`, not a separate
    /// flag - see `media_has_video`.
    pub async fn create(
        &self,
        chat_id: i64,
        invite: Vec<i64>,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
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
        chat_id: i64,
        last_block: Option<Vec<u8>>,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        self.start(chat_id, ConferenceTarget::Join { last_block }, media)
            .await
    }

    /// Rings another user into `chat_id`'s already-running conference. See
    /// [`crate::ConferenceCall::invite`] - `video: None` auto-derives from
    /// whatever's playing, `Some(v)` overrides it for this invite.
    pub async fn invite(
        &self,
        chat_id: i64,
        user_id: i64,
        video: Option<bool>,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.invite(user_id, video).await
    }

    /// Replaces everything `chat_id`'s conference is capturing or playing
    /// back. See [`crate::ConferenceCall::set_sources`].
    pub async fn set_sources(
        &self,
        chat_id: i64,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.set_sources(mode, media).await
    }

    pub async fn mute(&self, chat_id: i64) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.mute().await
    }

    pub async fn unmute(&self, chat_id: i64) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.unmute().await
    }

    pub async fn pause(&self, chat_id: i64) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.pause().await
    }

    pub async fn resume(&self, chat_id: i64) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.resume().await
    }

    pub async fn set_video(
        &self,
        chat_id: i64,
        camera: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.set_video(camera).await
    }

    pub async fn set_audio(
        &self,
        chat_id: i64,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.set_audio(microphone).await
    }

    pub async fn set_screen(
        &self,
        chat_id: i64,
        screen: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.set_screen(screen).await
    }

    pub async fn media_state(&self, chat_id: i64) -> Result<MediaState, TgCallsError> {
        self.get(chat_id).await?.media_state().await
    }

    /// What `chat_id`'s conference is currently capturing.
    pub async fn current_media(&self, chat_id: i64) -> Result<MediaDescription, TgCallsError> {
        Ok(self.get(chat_id).await?.current_media())
    }

    /// See [`crate::ConferenceCall::send_external_frame`].
    pub async fn send_external_frame(
        &self,
        chat_id: i64,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id)
            .await?
            .send_external_frame(device, frame, frame_data)
            .await
    }

    /// See [`crate::ConferenceCall::add_incoming_video`].
    pub async fn add_incoming_video(
        &self,
        chat_id: i64,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        self.get(chat_id)
            .await?
            .add_incoming_video(user_id, endpoint, ssrc_groups)
            .await
    }

    pub async fn remove_incoming_video(
        &self,
        chat_id: i64,
        endpoint: &str,
    ) -> Result<bool, TgCallsError> {
        self.get(chat_id)
            .await?
            .remove_incoming_video(endpoint)
            .await
    }

    pub async fn played_seconds(
        &self,
        chat_id: i64,
        mode: StreamMode,
    ) -> Result<u64, TgCallsError> {
        self.get(chat_id).await?.played_seconds(mode).await
    }

    pub async fn call_type(&self, chat_id: i64) -> Result<CallType, TgCallsError> {
        self.get(chat_id).await?.call_type().await
    }

    pub async fn connection_mode(&self, chat_id: i64) -> Result<ConnectionMode, TgCallsError> {
        self.get(chat_id).await?.connection_mode().await
    }

    pub async fn cpu_usage(&self, chat_id: i64) -> Result<f64, TgCallsError> {
        self.get(chat_id).await?.cpu_usage().await
    }

    /// See [`crate::ConferenceCall::set_volume`].
    pub async fn set_volume(
        &self,
        chat_id: i64,
        user_id: i64,
        volume: i32,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.set_volume(user_id, volume).await
    }

    /// See [`crate::ConferenceCall::send_message`].
    pub async fn send_message(
        &self,
        chat_id: i64,
        text: impl Into<String>,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.send_message(text).await
    }

    /// See [`crate::ConferenceCall::get_participants`].
    pub async fn get_participants(
        &self,
        chat_id: i64,
    ) -> Result<Vec<tl::types::GroupCallParticipant>, TgCallsError> {
        self.get(chat_id).await?.get_participants().await
    }

    /// See [`crate::ConferenceCall::rejoin`].
    pub async fn rejoin(&self, chat_id: i64) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.rejoin().await
    }

    /// See [`crate::ConferenceCall::remove`].
    pub async fn remove(
        &self,
        chat_id: i64,
        user_ids: Vec<i64>,
        only_left: bool,
    ) -> Result<(), TgCallsError> {
        self.get(chat_id).await?.remove(user_ids, only_left).await
    }

    /// Chats with a tracked conference.
    pub async fn chats(&self) -> Vec<i64> {
        self.active.lock().await.keys().copied().collect()
    }

    /// Leaves `chat_id`'s conference and tears down its worker thread.
    pub async fn leave(&self, chat_id: i64) -> Result<(), TgCallsError> {
        let conference = self.get(chat_id).await?;
        let result = conference.leave().await;
        self.active.lock().await.remove(&chat_id);
        result
    }

    /// The safety-number-style verification emoji for `chat_id`'s
    /// conference. See [`crate::ConferenceCall::fingerprint_emojis`].
    pub async fn fingerprint_emojis(&self, chat_id: i64) -> Result<String, TgCallsError> {
        self.get(chat_id).await?.fingerprint_emojis().await
    }

    pub async fn is_joined(&self, chat_id: i64) -> bool {
        match self.active.lock().await.get(&chat_id) {
            Some(conference) => conference.is_joined().await,
            None => false,
        }
    }

    /// `chat_id`'s conference invite link. See [`crate::ConferenceCall::invite_link`].
    pub async fn invite_link(&self, chat_id: i64) -> Option<String> {
        self.get(chat_id).await.ok()?.invite_link().await
    }

    /// Leaves every tracked chat concurrently and tears down their worker
    /// threads. Not a `Drop` impl for the same reason as `Calls::shutdown` -
    /// call it yourself from your own shutdown handling.
    pub async fn shutdown(&self) -> Vec<(i64, Result<(), TgCallsError>)> {
        let chat_ids: Vec<i64> = self.active.lock().await.keys().copied().collect();

        let mut tasks = tokio::task::JoinSet::new();
        for chat_id in chat_ids {
            let conferences = self.clone();
            tasks.spawn(async move {
                let result = conferences.leave(chat_id).await;
                (chat_id, result)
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
