use super::*;
use crate::group::{no_media, peer_user_id};
use crate::{error::TgCallsError, mtproto::MediaStateSync};
use ferogram::tl;
use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, Frame, FrameData, MediaDescription, MediaState,
    NTgCalls, RemoteSource, SsrcGroup, StreamDevice, StreamMode, StreamType, SubchainRequest,
    VideoDescription,
};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use tracing::warn;

/// Whether `media` actually carries a camera/screen source - this is what
/// `video`/`video_stopped` mean everywhere in this module, derived instead
/// of taken as a separate parameter. A hand-passed `video: bool` next to a
/// `media` argument can trivially disagree with what's actually being
/// streamed (pass audio-only media but say `video: true`, or vice versa) -
/// there's exactly one source of truth for whether video is present, which
/// is the `MediaDescription` itself.
pub(super) fn media_has_video(media: &Option<MediaDescription>) -> bool {
    media
        .as_ref()
        .is_some_and(|m| m.camera.is_some() || m.screen.is_some())
}

/// Tells Telegram the media state ntgcalls has right now. Every control
/// calls this directly, because ntgcalls' own state callback does not fire
/// for every change. Failures are logged, not returned: the local change
/// already happened, and other participants also hear about it from
/// ntgcalls itself.
pub(super) async fn push_media_state(
    sync: &MediaStateSync,
    client: &ferogram::Client,
    ntg: &NTgCalls,
    ntg_id: i64,
    call: &Option<tl::enums::InputGroupCall>,
) {
    let Some(call) = call else { return };
    if let Err(e) = sync.refresh(client, call.clone(), ntg, ntg_id).await {
        warn!("tgcalls: media state sync failed: {}", e);
    }
}

/// One mid-call change to your own media, run on the actor thread.
pub(super) enum Control {
    Mute,
    Unmute,
    Pause,
    Resume,
    Video(Option<VideoDescription>),
    Audio(Option<AudioDescription>),
    Screen(Option<VideoDescription>),
}

pub(super) enum Command {
    Control(Control, Reply<()>),
    ExternalFrame {
        device: StreamDevice,
        data: Vec<u8>,
        frame_data: FrameData,
        reply: Reply<()>,
    },
    SetVolume {
        user_id: i64,
        volume: i32,
        reply: Reply<()>,
    },
    SendMessage {
        data: Vec<u8>,
        reply: Reply<()>,
    },
    IncomingMessage {
        call: tl::enums::InputGroupCall,
        from_user_id: i64,
        encrypted: Vec<u8>,
    },
    Participants(Reply<Vec<tl::types::GroupCallParticipant>>),
    MediaState(Reply<MediaState>),
    StateChanged(MediaState),
    Start {
        target: ConferenceTarget,
        media: Option<MediaDescription>,
        reply: Reply<()>,
    },
    Leave(Reply<()>),
    FingerprintEmojis(Reply<String>),
    IsJoined(oneshot::Sender<bool>),
    /// The conference's invite link (`t.me/call/<slug>`), if the server
    /// sent one back when it was created. `None` if you joined an existing
    /// conference rather than creating it - joining doesn't hand back a
    /// link the way creating does.
    InviteLink(oneshot::Sender<Option<String>>),
    /// Ring another user into an already-running conference. See
    /// [`ConferenceTarget::Create`] for ringing people at creation time -
    /// this is for adding someone mid-call. `video: None` signals the
    /// invitee based on whatever's currently playing (`media_has_video`);
    /// `Some(v)` overrides that - e.g. to ring someone as a video call
    /// while you're only actually streaming audio, or the reverse.
    Invite {
        user_id: i64,
        video: Option<bool>,
        reply: Reply<()>,
    },
    /// Replace what you're capturing or playing back in an already-running
    /// conference. Lets you join with `media: None` and start sending
    /// later - e.g. once [`ConferenceEvent::ParticipantsChanged`] fires,
    /// so you're not sending to an empty room.
    SetSources {
        mode: StreamMode,
        media: MediaDescription,
        reply: Reply<()>,
    },
    IncomingVideo {
        user_id: i64,
        endpoint: String,
        ssrc_groups: Vec<SsrcGroup>,
        reply: Reply<u32>,
    },
    RemoveIncomingVideo {
        endpoint: String,
        reply: Reply<bool>,
    },
    PlayedSeconds {
        mode: StreamMode,
        reply: Reply<u64>,
    },
    CallType(Reply<CallType>),
    ConnectionMode(Reply<ConnectionMode>),
    CpuUsage(Reply<f64>),
    /// Feed in an `UpdateGroupCallChainBlocks` you received on the normal
    /// update stream (someone else's new block) - wire this the same way
    /// `Calls` wires `route_update` for classic group calls.
    ApplyBlocks {
        call: tl::enums::InputGroupCall,
        sub_chain_id: i32,
        blocks: Vec<Vec<u8>>,
        next_offset: i32,
    },
    // Fed in from the raw ntgcalls callbacks - see the module docs. Each
    // of these is handled inline in the loop below, which is the only
    // place that ever touches `ntg`.
    OutboundBlock(Vec<u8>),
    SubchainRequest(SubchainRequest),
    RequestParticipants,
    E2eFailure,
    E2eParticipants(Vec<i64>),
    Rejoin(Reply<()>),
    Remove {
        user_ids: Vec<i64>,
        only_left: bool,
        reply: Reply<()>,
    },
    EmojisUpdated(String),
    StreamEnded(StreamType, StreamDevice),
    Frames {
        mode: StreamMode,
        device: StreamDevice,
        frames: Vec<Frame>,
    },
    RemoteSourceChanged(RemoteSource),
}

impl ConferenceCall {
    /// Spawns the worker thread, registers every conference-related
    /// ntgcalls callback, and wires them straight back into this actor.
    /// `handler` receives [`ConferenceEvent`]s and is called from inside
    /// the actor's own Tokio context, so it's free to `tokio::spawn` or
    /// `.await` things itself.
    pub fn new(
        client: ferogram::Client,
        chat_id: i64,
        handler: impl Fn(ConferenceEvent) + Send + Sync + 'static,
    ) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<Command>();
        let actor_tx = tx.clone();
        let media_view = Arc::new(Mutex::new(no_media()));
        let media_mirror = media_view.clone();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tgcalls conference worker: failed to start runtime");

            rt.block_on(async move {
                let mut actor =
                    Actor::new(client, chat_id, Box::new(handler), media_mirror, &actor_tx);
                while let Some(cmd) = rx.recv().await {
                    actor.handle(cmd).await;
                }
                actor.shutdown().await;
            });
        });

        Self {
            tx,
            chat_id,
            media: media_view,
        }
    }

    /// Starts or joins the conference. See [`ConferenceTarget`]. Whether
    /// video is signaled is derived from `media` (does it have a
    /// camera/screen source), not a separate flag - see `media_has_video`.
    pub async fn start(
        &self,
        target: ConferenceTarget,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Start {
                target,
                media,
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    pub async fn leave(&self) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Leave(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// The safety-number-style verification emoji. Compare this with
    /// every other participant out of band (voice, in person, ...) - a
    /// mismatch means someone's being MITM'd.
    pub async fn fingerprint_emojis(&self) -> Result<String, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::FingerprintEmojis(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    pub async fn is_joined(&self) -> bool {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Command::IsJoined(reply)).is_err() {
            return false;
        }
        rx.await.unwrap_or(false)
    }

    /// The conference's invite link (`t.me/call/<slug>`) - share this to
    /// let anyone join, no per-user invite needed. Only set if you created
    /// the conference (`ConferenceTarget::Create`); joining an existing one
    /// doesn't hand back a link.
    pub async fn invite_link(&self) -> Option<String> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Command::InviteLink(reply)).is_err() {
            return None;
        }
        rx.await.ok().flatten()
    }

    /// Rings another user into an already-running conference - the
    /// mid-call equivalent of [`ConferenceTarget::Create`]'s `invite`
    /// list. Call this as many times as you have people to add; there's
    /// no fixed participant limit enforced here (Telegram's own cap on
    /// this call type is 200 participants).
    ///
    /// `video: None` signals the invitee based on whatever's currently
    /// playing (from the last `start()`/`set_sources()` - see `media_has_video`).
    /// Pass `Some(v)` to override that for this specific invite - e.g. you
    /// might ring someone as a video call while only actually streaming
    /// audio to the room, or vice versa; the ring hint and your own stream
    /// don't have to match.
    pub async fn invite(&self, user_id: i64, video: Option<bool>) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Invite {
                user_id,
                video,
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Replaces everything being captured (`StreamMode::Capture`: mic,
    /// camera, screen) or played back (`StreamMode::Playback`: where
    /// incoming audio / video goes, e.g. a recording target) in one call.
    /// Anything missing from `media` is removed. Useful if you joined with
    /// `media: None` and want to hold off sending until
    /// [`ConferenceEvent::ParticipantsChanged`] fires, so you're not
    /// sending to an empty room. For changing one source and keeping the
    /// rest, use [`crate::ConferenceCall::set_audio`], [`crate::ConferenceCall::set_video`]
    /// or [`crate::ConferenceCall::set_screen`].
    pub async fn set_sources(
        &self,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        let media = media.clone();
        self.ask(|reply| Command::SetSources { mode, media, reply })
            .await
    }

    /// Sends a command to the actor thread and waits for its reply.
    pub(super) async fn ask<T>(
        &self,
        build: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(build(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Runs one control change on the actor thread and waits for it.
    pub(super) async fn control(&self, control: Control) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Control(control, reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Silences your mic without leaving or changing the source.
    pub async fn mute(&self) -> Result<(), TgCallsError> {
        self.control(Control::Mute).await
    }

    pub async fn unmute(&self) -> Result<(), TgCallsError> {
        self.control(Control::Unmute).await
    }

    /// Pauses your outgoing stream (audio and video).
    pub async fn pause(&self) -> Result<(), TgCallsError> {
        self.control(Control::Pause).await
    }

    pub async fn resume(&self) -> Result<(), TgCallsError> {
        self.control(Control::Resume).await
    }

    /// Turns the camera on (`Some`), swaps it, or turns it off (`None`)
    /// without touching the mic or screen.
    pub async fn set_video(&self, camera: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.control(Control::Video(camera)).await
    }

    /// Sets, swaps or removes the outgoing audio source. To silence the
    /// mic while keeping the source, use [`crate::ConferenceCall::mute`].
    pub async fn set_audio(
        &self,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        self.control(Control::Audio(microphone)).await
    }

    /// Starts (`Some`), swaps or stops (`None`) screen sharing.
    pub async fn set_screen(&self, screen: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.control(Control::Screen(screen)).await
    }

    pub async fn media_state(&self) -> Result<MediaState, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::MediaState(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// What is currently being captured (mic, camera, screen).
    pub fn current_media(&self) -> MediaDescription {
        self.media.lock().unwrap().clone()
    }

    /// Pushes one raw frame into a source configured with
    /// `MediaSource::External` (see [`crate::Media::external`]).
    pub async fn send_external_frame(
        &self,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::ExternalFrame {
                device,
                data: frame.to_vec(),
                frame_data: frame_data.clone(),
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Sets how loud `user_id` sounds to *you*. 0 = muted for you, 10000 =
    /// 100% (default), up to 20000 = 200%. A per-listener preference, not a
    /// broadcast-wide control.
    pub async fn set_volume(&self, user_id: i64, volume: i32) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::SetVolume {
                user_id,
                volume,
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Subscribes to a remote video stream. `user_id` is whose stream it
    /// is; same arguments as [`crate::Call::add_incoming_video`].
    pub async fn add_incoming_video(
        &self,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        let endpoint = endpoint.to_owned();
        let ssrc_groups = ssrc_groups.to_vec();
        self.ask(|reply| Command::IncomingVideo {
            user_id,
            endpoint,
            ssrc_groups,
            reply,
        })
        .await
    }

    pub async fn remove_incoming_video(&self, endpoint: &str) -> Result<bool, TgCallsError> {
        let endpoint = endpoint.to_owned();
        self.ask(|reply| Command::RemoveIncomingVideo { endpoint, reply })
            .await
    }

    /// Seconds of the given stream played so far.
    pub async fn played_seconds(&self, mode: StreamMode) -> Result<u64, TgCallsError> {
        self.ask(|reply| Command::PlayedSeconds { mode, reply })
            .await
    }

    pub async fn call_type(&self) -> Result<CallType, TgCallsError> {
        self.ask(Command::CallType).await
    }

    pub async fn connection_mode(&self) -> Result<ConnectionMode, TgCallsError> {
        self.ask(Command::ConnectionMode).await
    }

    /// CPU used by the native call stack, as a fraction of one core.
    pub async fn cpu_usage(&self) -> Result<f64, TgCallsError> {
        self.ask(Command::CpuUsage).await
    }

    /// Fetches every current participant (paginated internally).
    pub async fn get_participants(
        &self,
    ) -> Result<Vec<tl::types::GroupCallParticipant>, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Participants(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Feed in an `UpdateGroupCallChainBlocks` received on the normal
    /// update stream. Register this the same way `Calls` registers
    /// `route_update` for classic group calls - see `examples/conference_calls.rs`.
    /// Safe to call for updates that belong to a different call/chat - it
    /// checks the update's `call` id against this conference's own before
    /// touching `ntg`, same pattern as `Calls`' `RouteUpdate`. That's what
    /// lets [`crate::ConferenceCalls`] broadcast to every tracked chat instead of
    /// needing its own filtering logic.
    pub fn apply_chain_blocks(&self, u: &tl::types::UpdateGroupCallChainBlocks) {
        let _ = self.tx.send(Command::ApplyBlocks {
            call: u.call.clone(),
            sub_chain_id: u.sub_chain_id,
            blocks: u.blocks.clone(),
            next_offset: u.next_offset,
        });
    }

    /// Sends an end-to-end encrypted text message to everyone in the
    /// conference. Needs to be joined.
    pub async fn send_message(&self, text: impl Into<String>) -> Result<(), TgCallsError> {
        self.send_message_bytes(text.into().into_bytes()).await
    }

    /// Same as [`crate::ConferenceCall::send_message`] for an arbitrary payload.
    pub async fn send_message_bytes(&self, data: Vec<u8>) -> Result<(), TgCallsError> {
        self.ask(|reply| Command::SendMessage { data, reply }).await
    }

    /// Hands an `UpdateGroupCallEncryptedMessage` from the raw update
    /// stream to the conference, which decrypts it and fires
    /// [`ConferenceEvent::Message`] if it belongs to this call. Ignored
    /// otherwise. [`crate::ConferenceCalls`] does this for you as middleware.
    pub fn apply_encrypted_message(&self, u: &tl::types::UpdateGroupCallEncryptedMessage) {
        let Some(from_user_id) = peer_user_id(&u.from_id) else {
            return;
        };
        let _ = self.tx.send(Command::IncomingMessage {
            call: u.call.clone(),
            from_user_id,
            encrypted: u.encrypted_message.clone(),
        });
    }

    /// Joins the conference again and restores your sources. This already
    /// happens automatically when the key chain fails
    /// ([`ConferenceEvent::Rejoined`]); call it yourself to recover from
    /// anything else that left the call silent.
    pub async fn rejoin(&self) -> Result<(), TgCallsError> {
        self.ask(Command::Rejoin).await
    }

    /// Removes participants from the conference. `only_left` removes just
    /// those who already left; otherwise they are kicked.
    pub async fn remove(&self, user_ids: Vec<i64>, only_left: bool) -> Result<(), TgCallsError> {
        self.ask(|reply| Command::Remove {
            user_ids,
            only_left,
            reply,
        })
        .await
    }

    pub fn chat_id(&self) -> i64 {
        self.chat_id
    }
}
