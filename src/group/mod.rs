mod controls;
mod events;
mod join;
mod participants;
mod presentation;
mod query;
mod streams;
mod updates;

use std::collections::HashMap;

use crate::error::TgCallsError;
use crate::mtproto::{self, peer_user_id, CallMessage, MediaStateSync};
use ferogram::tl;
use ntgcalls::{
    AudioDescription, CallType, ConnectionInfo, ConnectionMode, ConnectionState, FrameData,
    MediaDescription, MediaSegmentPartStatus, MediaState, NTgCalls, SsrcGroup, StreamDevice,
    StreamMode, VideoDescription,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

pub use events::*;
use participants::*;

type ConnectSlot = Arc<Mutex<Option<oneshot::Sender<Result<(), ntgcalls::Error>>>>>;

pub struct Call {
    client: ferogram::Client,
    chat_id: i64,
    ntg: NTgCalls,
    connect_slot: ConnectSlot,
    state: CallState,
    active_call: Option<ferogram::tl::enums::InputGroupCall>,
    presentation_active: bool,
    media: MediaDescription,
    sync: MediaStateSync,
    video_subs: Arc<Mutex<HashMap<i64, VideoSubs>>>,
    event_handler: Option<EventHandler>,
}

pub(crate) fn no_media() -> MediaDescription {
    MediaDescription {
        microphone: None,
        speaker: None,
        camera: None,
        screen: None,
    }
}

// -100xxxxxxxxxx supergroup ids become the bare channel id ntgcalls wants.
pub(crate) fn ntg_chat_id(chat_id: i64) -> i64 {
    if chat_id < 0 {
        let abs = -chat_id;
        if abs > 1_000_000_000_000 {
            abs - 1_000_000_000_000
        } else {
            abs
        }
    } else {
        chat_id
    }
}

impl Call {
    pub fn new(client: ferogram::Client, chat_id: i64) -> Self {
        let mut ntg = NTgCalls::new();
        let connect_slot: ConnectSlot = Arc::new(Mutex::new(None));

        {
            let connect_slot = connect_slot.clone();
            ntg.on_connection_change(move |_chat_id, info: ConnectionInfo| {
                let mut slot = connect_slot.lock().unwrap();
                match info.state {
                    ConnectionState::Connected => {
                        debug!(target: "tgcalls", "connection established");
                        if let Some(tx) = slot.take() {
                            let _ = tx.send(Ok(()));
                        }
                    }
                    ConnectionState::Failed
                    | ConnectionState::Timeout
                    | ConnectionState::Closed => {
                        warn!(target: "tgcalls", "connection ended: {:?}", info.state);
                        if let Some(tx) = slot.take() {
                            let _ = tx.send(Err(ntgcalls::Error {
                                kind: ntgcalls::ErrorKind::Connection,
                                message: format!("connection ended: {:?}", info.state),
                            }));
                        }
                    }
                    ConnectionState::Connecting => {
                        debug!(target: "tgcalls", "connecting...");
                    }
                }
            });
        }

        Self {
            client,
            chat_id,
            ntg,
            connect_slot,
            state: CallState::Idle,
            active_call: None,
            presentation_active: false,
            media: no_media(),
            sync: MediaStateSync::default(),
            video_subs: Arc::new(Mutex::new(HashMap::new())),
            event_handler: None,
        }
    }

    /// Registers a handler for everything in [`GroupEvent`], stream end, participant changes, unexpected removal, the call ending.
    pub fn on_event(&mut self, handler: impl Fn(GroupEvent) + Send + Sync + 'static) {
        let handler: EventHandler = Arc::new(handler);
        let stream_end_handler = handler.clone();
        let rt_handle = tokio::runtime::Handle::current();
        self.ntg
            .on_stream_end(move |_chat_id, stream_type, device| {
                let stream_end_handler = stream_end_handler.clone();
                let event = GroupEvent::StreamEnded(stream_type, device);
                rt_handle.spawn(async move {
                    stream_end_handler(event);
                });
            });
        self.event_handler = Some(handler);
    }

    /// Registers a callback for raw decoded frames: `Capture` is your own outgoing audio / video as it is about to be sent, `Playback` is someone else's after decoding.
    pub fn on_frames(
        &mut self,
        callback: impl Fn(i64, StreamMode, StreamDevice, Vec<ntgcalls::Frame>) + Send + Sync + 'static,
    ) {
        self.ntg.on_frames(callback);
    }

    /// Registers a callback for when a remote participant's video source appears or disappears.
    pub fn on_remote_source_change(
        &mut self,
        callback: impl Fn(i64, ntgcalls::RemoteSource) + Send + Sync + 'static,
    ) {
        self.ntg.on_remote_source_change(callback);
    }

    fn emit(&self, event: GroupEvent) {
        if let Some(handler) = &self.event_handler {
            handler(event);
        }
    }
}
impl Drop for Call {
    fn drop(&mut self) {
        if self.state != CallState::Joined {
            return;
        }
        warn!("tgcalls: Call dropped while still joined - stopping stream");

        // NTgCalls isn't Sync, so block_on is the only way to stop it from Drop.
        let ntg = std::mem::take(&mut self.ntg);
        let chat_id = ntg_chat_id(self.chat_id);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let handle2 = handle.clone();
            handle.spawn_blocking(move || {
                handle2.block_on(async move {
                    let _ = ntg.stop(chat_id).await;
                });
            });
        }
    }
}
