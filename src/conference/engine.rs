use super::*;
use crate::group::{no_media, ntg_chat_id};
use crate::mtproto::MediaStateSync;
use ferogram::tl;
use ntgcalls::{ConnectionInfo, ConnectionState, MediaDescription, NTgCalls};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

pub(super) type Handler = Box<dyn Fn(ConferenceEvent) + Send + Sync>;

/// Everything the conference thread owns. Only this thread ever touches `ntg`.
pub(super) struct Actor {
    pub(super) client: ferogram::Client,
    pub(super) chat_id: i64,
    pub(super) ntg_id: i64,
    pub(super) ntg: NTgCalls,
    pub(super) connect_slot: ConnectSlot,
    pub(super) state: ConferenceState,
    pub(super) active_call: Option<tl::enums::InputGroupCall>,
    pub(super) has_video: bool,
    pub(super) current: MediaDescription,
    pub(super) sync: MediaStateSync,
    pub(super) invite_link: Option<String>,
    pub(super) media_mirror: Arc<Mutex<MediaDescription>>,
    pub(super) handler: Handler,
}

impl Actor {
    pub(super) fn new(
        client: ferogram::Client,
        chat_id: i64,
        handler: Handler,
        media_mirror: Arc<Mutex<MediaDescription>>,
        actor_tx: &mpsc::UnboundedSender<Command>,
    ) -> Self {
        let mut ntg = NTgCalls::new();
        let connect_slot: ConnectSlot = Arc::new(Mutex::new(None));
        register(&mut ntg, &connect_slot, actor_tx);
        Self {
            client,
            chat_id,
            ntg_id: ntg_chat_id(chat_id),
            ntg,
            connect_slot,
            state: ConferenceState::Idle,
            active_call: None,
            has_video: false,
            current: no_media(),
            sync: MediaStateSync::default(),
            invite_link: None,
            media_mirror,
            handler,
        }
    }

    pub(super) async fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Start {
                target,
                media,
                reply,
            } => self.start(target, media, reply).await,
            Command::Leave(reply) => self.leave(reply).await,
            Command::FingerprintEmojis(reply) => self.fingerprint_emojis(reply).await,
            Command::IsJoined(reply) => self.is_joined(reply).await,
            Command::InviteLink(reply) => self.invite_link(reply).await,
            Command::Invite {
                user_id,
                video,
                reply,
            } => self.invite(user_id, video, reply).await,
            Command::SetSources { mode, media, reply } => {
                self.set_sources(mode, media, reply).await
            }
            Command::IncomingVideo {
                user_id,
                endpoint,
                ssrc_groups,
                reply,
            } => {
                self.incoming_video(user_id, endpoint, ssrc_groups, reply)
                    .await
            }
            Command::RemoveIncomingVideo { endpoint, reply } => {
                self.remove_incoming_video(endpoint, reply).await
            }
            Command::PlayedSeconds { mode, reply } => self.played_seconds(mode, reply).await,
            Command::CallType(reply) => self.call_type(reply).await,
            Command::ConnectionMode(reply) => self.connection_mode(reply).await,
            Command::SendMessage { data, reply } => self.send_message(data, reply).await,
            Command::IncomingMessage {
                call,
                from_user_id,
                encrypted,
            } => self.incoming_message(call, from_user_id, encrypted).await,
            Command::CpuUsage(reply) => self.cpu_usage(reply).await,
            Command::Control(control, reply) => self.control(control, reply).await,
            Command::ExternalFrame {
                device,
                data,
                frame_data,
                reply,
            } => self.external_frame(device, data, frame_data, reply).await,
            Command::SetVolume {
                user_id,
                volume,
                reply,
            } => self.set_volume(user_id, volume, reply).await,
            Command::Participants(reply) => self.participants(reply).await,
            Command::MediaState(reply) => self.media_state(reply).await,
            Command::StateChanged(st) => self.state_changed(st).await,
            Command::ApplyBlocks {
                call,
                sub_chain_id,
                blocks,
                next_offset,
            } => {
                self.apply_blocks(call, sub_chain_id, blocks, next_offset)
                    .await
            }
            Command::OutboundBlock(block) => self.outbound_block(block).await,
            Command::SubchainRequest(req) => self.subchain_request(req).await,
            Command::RequestParticipants => self.request_participants().await,
            Command::E2eFailure => self.e2e_failure().await,
            Command::Rejoin(reply) => self.rejoin(reply).await,
            Command::E2eParticipants(holders) => self.e2e_participants(holders).await,
            Command::Remove {
                user_ids,
                only_left,
                reply,
            } => self.remove(user_ids, only_left, reply).await,
            Command::EmojisUpdated(emoji) => {
                (self.handler)(ConferenceEvent::FingerprintUpdated(emoji));
            }
            Command::StreamEnded(stream_type, device) => {
                (self.handler)(ConferenceEvent::StreamEnded(stream_type, device));
            }
            Command::Frames {
                mode,
                device,
                frames,
            } => {
                (self.handler)(ConferenceEvent::Frames {
                    mode,
                    device,
                    frames,
                });
            }
            Command::RemoteSourceChanged(source) => {
                (self.handler)(ConferenceEvent::RemoteSourceChanged(source));
            }
        }
    }

    pub(super) async fn shutdown(&mut self) {
        let _ = self.ntg.stop(self.ntg_id).await;
    }
}

/// Every callback does exactly one thing: push a `Command`. Nothing async and
/// nothing touching `ntg`, so they are safe to fire from ntgcalls' native thread.
fn register(
    ntg: &mut NTgCalls,
    connect_slot: &ConnectSlot,
    actor_tx: &mpsc::UnboundedSender<Command>,
) {
    {
        let connect_slot = connect_slot.clone();
        ntg.on_connection_change(move |_chat_id, info: ConnectionInfo| {
            let mut slot = connect_slot.lock().unwrap();
            match info.state {
                ConnectionState::Connected => {
                    if let Some(tx) = slot.take() {
                        let _ = tx.send(Ok(()));
                    }
                }
                ConnectionState::Failed | ConnectionState::Timeout | ConnectionState::Closed => {
                    if let Some(tx) = slot.take() {
                        let _ = tx.send(Err(ntgcalls::Error {
                            kind: ntgcalls::ErrorKind::Connection,
                            message: format!("connection ended: {:?}", info.state),
                        }));
                    }
                }
                ConnectionState::Connecting => {}
            }
        });
    }

    // Every callback here does exactly one thing: push a
    // `Command`. Nothing async, nothing touching `ntg` - safe
    // to fire from ntgcalls' native WebRTC thread.
    {
        let tx = actor_tx.clone();
        ntg.on_stream_end(move |_chat_id, stream_type, device| {
            let _ = tx.send(Command::StreamEnded(stream_type, device));
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_frames(move |_chat_id, mode, device, frames| {
            let _ = tx.send(Command::Frames {
                mode,
                device,
                frames,
            });
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_remote_source_change(move |_chat_id, source| {
            let _ = tx.send(Command::RemoteSourceChanged(source));
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_upgrade(move |_chat_id, state| {
            let _ = tx.send(Command::StateChanged(state));
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_outbound_block(move |_chat_id, block| {
            let _ = tx.send(Command::OutboundBlock(block));
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_subchain_request(move |_chat_id, req| {
            let _ = tx.send(Command::SubchainRequest(req));
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_request_participants(move |_chat_id, _req| {
            let _ = tx.send(Command::RequestParticipants);
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_e2e_failure(move |_chat_id| {
            let _ = tx.send(Command::E2eFailure);
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_e2e_participants(move |_chat_id, participants| {
            let _ = tx.send(Command::E2eParticipants(participants));
        });
    }
    {
        let tx = actor_tx.clone();
        ntg.on_update_emojis(move |_chat_id, emoji| {
            let _ = tx.send(Command::EmojisUpdated(emoji));
        });
    }
}
