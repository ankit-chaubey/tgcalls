use super::*;
use crate::mtproto::{ChainBlocks, EncryptedMessage, MediaStateSync};
use ferogram::tl;
use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, Frame, FrameData, MediaDescription, MediaState,
    NTgCalls, RemoteSource, SsrcGroup, StreamDevice, StreamMode, StreamType, SubchainRequest,
    VideoDescription,
};
use tokio::sync::oneshot;
use tracing::warn;

pub(super) fn media_has_video(media: &Option<MediaDescription>) -> bool {
    media
        .as_ref()
        .is_some_and(|m| m.camera.is_some() || m.screen.is_some())
}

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
    IncomingMessage(EncryptedMessage),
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
    InviteLink(oneshot::Sender<Option<String>>),
    Invite {
        user_id: i64,
        video: Option<bool>,
        reply: Reply<()>,
    },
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
    ApplyBlocks(ChainBlocks),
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
