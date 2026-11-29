use super::*;
use crate::{error::TgCallsError, Call, GroupEvent};
use ferogram::tl;
use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, Frame, FrameData, MediaDescription, MediaState,
    RemoteSource, SsrcGroup, StreamDevice, StreamMode, VideoDescription,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

pub(super) type EventHandler = Arc<dyn Fn(ChatId, GroupEvent) + Send + Sync>;

pub(super) type FramesHandler =
    Arc<dyn Fn(ChatId, StreamMode, StreamDevice, Vec<Frame>) + Send + Sync>;

pub(super) type RemoteSourceHandler = Arc<dyn Fn(ChatId, RemoteSource) + Send + Sync>;

/// Everything a chat's worker registers on its `Call` when it starts.
#[derive(Clone, Default)]
pub(super) struct Handlers {
    pub(super) event: Option<EventHandler>,
    pub(super) frames: Option<FramesHandler>,
    pub(super) remote_source: Option<RemoteSourceHandler>,
    pub(super) bus: Option<Bus>,
}

pub(super) type Reply<T> = oneshot::Sender<Result<T, TgCallsError>>;

pub(super) enum Command {
    Play(MediaDescription, Option<Duration>, Reply<()>),
    Seek(MediaDescription, Option<Duration>, Duration, Reply<()>),
    Record(MediaDescription, Reply<()>),
    Leave(Reply<()>),
    Pause(Reply<()>),
    Rejoin(Reply<()>),
    Resume(Reply<()>),
    Mute(Reply<()>),
    Unmute(Reply<()>),
    SetVolume(i64, i32, Reply<()>),
    SetVideo(Option<VideoDescription>, Reply<()>),
    SetAudio(Option<AudioDescription>, Reply<()>),
    SetScreen(Option<VideoDescription>, Reply<()>),
    SetSources(StreamMode, MediaDescription, Reply<()>),
    AddIncomingVideo(i64, String, Vec<SsrcGroup>, Reply<u32>),
    RemoveIncomingVideo(String, Reply<bool>),
    PlayedSeconds(StreamMode, Reply<u64>),
    CpuUsage(Reply<f64>),
    MediaState(Reply<MediaState>),
    CurrentMedia(Reply<MediaDescription>),
    ExternalFrame(StreamDevice, Vec<u8>, FrameData, Reply<()>),
    GetParticipants(Reply<Vec<tl::types::GroupCallParticipant>>),
    CallType(Reply<CallType>),
    ConnectionMode(Reply<ConnectionMode>),
    Progress(Reply<Progress>),
    Status(Reply<CallStatus>),
    IsJoined(oneshot::Sender<bool>),
    RouteUpdate(tl::types::UpdateGroupCallParticipants),
    RouteCallEnded(i64),
    RouteMessage(tl::types::UpdateGroupCallMessage),
    SendMessage(String, Reply<()>),
}

/// A running chat's actor thread - just a channel handle, the `Call` itself
/// never leaves its thread.
#[derive(Clone)]
pub(super) struct Worker {
    pub(super) tx: mpsc::UnboundedSender<Command>,
}

impl Worker {
    pub(super) fn spawn(client: ferogram::Client, chat_id: i64, handlers: Handlers) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<Command>();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tgcalls worker: failed to start runtime");

            rt.block_on(async move {
                let mut call = Call::new(client, chat_id);
                let (handler, bus) = (handlers.event, handlers.bus);
                call.on_event(move |event| {
                    let chat = ChatId::from(chat_id);
                    if let Some(handler) = &handler {
                        handler(chat, event.clone());
                    }
                    if let Some(bus) = &bus {
                        let _ = bus.send((chat, event.into()));
                    }
                });
                if let Some(handler) = handlers.frames {
                    call.on_frames(move |_id, mode, device, frames| {
                        handler(ChatId::from(chat_id), mode, device, frames)
                    });
                }
                if let Some(handler) = handlers.remote_source {
                    call.on_remote_source_change(move |_id, source| {
                        handler(ChatId::from(chat_id), source)
                    });
                }

                // Tracks the *current* stream's position, since ntgcalls'
                // own time() accumulates across the whole session rather
                // than resetting per-track (confirmed against the native
                // source: sink objects are created once and reused across
                // set_stream_sources calls). `baseline_secs` is time()'s
                // value captured right after the current track started, so
                // `time() - baseline_secs` is always this track's elapsed
                // time regardless of what came before it.
                let mut track_duration: Option<Duration> = None;
                let mut seek_offset = Duration::ZERO;
                let mut baseline_secs: u64 = 0;

                while let Some(cmd) = rx.recv().await {
                    match cmd {
                        Command::Play(media, duration, reply) => {
                            let result = if call.is_joined() {
                                call.set_sources(StreamMode::Capture, &media).await
                            } else {
                                call.create_and_join(media).await
                            };
                            if result.is_ok() {
                                track_duration = duration;
                                seek_offset = Duration::ZERO;
                                baseline_secs =
                                    call.played_seconds(StreamMode::Capture).await.unwrap_or(0);
                            }
                            let _ = reply.send(result);
                        }
                        Command::Seek(media, duration, offset, reply) => {
                            let result = if call.is_joined() {
                                call.set_sources(StreamMode::Capture, &media).await
                            } else {
                                call.create_and_join(media).await
                            };
                            if result.is_ok() {
                                track_duration = duration;
                                seek_offset = offset;
                                baseline_secs =
                                    call.played_seconds(StreamMode::Capture).await.unwrap_or(0);
                            }
                            let _ = reply.send(result);
                        }
                        Command::Record(media, reply) => {
                            let result = async {
                                if !call.is_joined() {
                                    call.create_and_join(silent_media()).await?;
                                }
                                call.set_sources(StreamMode::Playback, &media).await
                            }
                            .await;
                            let _ = reply.send(result);
                        }
                        Command::Leave(reply) => {
                            let result = call.leave().await;
                            let _ = reply.send(result);
                            break;
                        }
                        Command::Pause(reply) => {
                            let _ = reply.send(call.pause().await);
                        }
                        Command::Rejoin(reply) => {
                            let _ = reply.send(call.rejoin().await);
                        }
                        Command::Resume(reply) => {
                            let _ = reply.send(call.resume().await);
                        }
                        Command::Mute(reply) => {
                            let _ = reply.send(call.mute().await);
                        }
                        Command::Unmute(reply) => {
                            let _ = reply.send(call.unmute().await);
                        }
                        Command::SetVolume(user_id, volume, reply) => {
                            let _ = reply.send(call.set_volume(user_id, volume).await);
                        }
                        Command::SetVideo(camera, reply) => {
                            let _ = reply.send(call.set_video(camera).await);
                        }
                        Command::SetAudio(microphone, reply) => {
                            let _ = reply.send(call.set_audio(microphone).await);
                        }
                        Command::SetSources(mode, media, reply) => {
                            let _ = reply.send(call.set_sources(mode, &media).await);
                        }
                        Command::AddIncomingVideo(user_id, endpoint, groups, reply) => {
                            let _ = reply
                                .send(call.add_incoming_video(user_id, &endpoint, &groups).await);
                        }
                        Command::RemoveIncomingVideo(endpoint, reply) => {
                            let _ = reply.send(call.remove_incoming_video(&endpoint).await);
                        }
                        Command::PlayedSeconds(mode, reply) => {
                            let _ = reply.send(call.played_seconds(mode).await);
                        }
                        Command::CpuUsage(reply) => {
                            let _ = reply.send(call.cpu_usage().await);
                        }
                        Command::SetScreen(screen, reply) => {
                            let _ = reply.send(call.set_screen(screen).await);
                        }
                        Command::MediaState(reply) => {
                            let _ = reply.send(call.media_state().await);
                        }
                        Command::CurrentMedia(reply) => {
                            let _ = reply.send(Ok(call.current_media().clone()));
                        }
                        Command::ExternalFrame(device, data, frame_data, reply) => {
                            let _ = reply
                                .send(call.send_external_frame(device, &data, &frame_data).await);
                        }
                        Command::GetParticipants(reply) => {
                            let _ = reply.send(call.get_participants().await);
                        }
                        Command::CallType(reply) => {
                            let _ = reply.send(call.call_type().await);
                        }
                        Command::ConnectionMode(reply) => {
                            let _ = reply.send(call.connection_mode().await);
                        }
                        Command::Progress(reply) => {
                            let result =
                                call.played_seconds(StreamMode::Capture).await.map(|raw| {
                                    let delta =
                                        Duration::from_secs(raw.saturating_sub(baseline_secs));
                                    Progress {
                                        elapsed: seek_offset + delta,
                                        total: track_duration,
                                    }
                                });
                            let _ = reply.send(result);
                        }
                        Command::Status(reply) => {
                            let result = async {
                                let raw =
                                    call.played_seconds(StreamMode::Capture).await.unwrap_or(0);
                                let delta = Duration::from_secs(raw.saturating_sub(baseline_secs));
                                let progress = Progress {
                                    elapsed: seek_offset + delta,
                                    total: track_duration,
                                };
                                let media_state = call.media_state().await.ok();
                                Ok(CallStatus {
                                    joined: call.is_joined(),
                                    call_type: call.call_type().await.ok(),
                                    connection_mode: call.connection_mode().await.ok(),
                                    muted: media_state.as_ref().map(|s| s.muted).unwrap_or(false),
                                    video_paused: media_state
                                        .as_ref()
                                        .map(|s| s.video_paused)
                                        .unwrap_or(false),
                                    video_stopped: media_state
                                        .map(|s| s.video_stopped)
                                        .unwrap_or(true),
                                    presentation_active: call.is_presentation_active(),
                                    progress,
                                })
                            }
                            .await;
                            let _ = reply.send(result);
                        }
                        Command::IsJoined(reply) => {
                            let _ = reply.send(call.is_joined());
                        }
                        Command::RouteUpdate(u) => {
                            let matches = matches!(
                                &u.call,
                                tl::enums::InputGroupCall::InputGroupCall(g)
                                    if call.group_call_id() == Some(g.id)
                            );
                            if matches {
                                let _ = call.handle_participants_update(&u.participants).await;
                            }
                        }
                        Command::RouteCallEnded(discarded_id) => {
                            call.handle_call_ended(discarded_id);
                        }
                        Command::RouteMessage(u) => call.handle_call_message(&u),
                        Command::SendMessage(text, reply) => {
                            let _ = reply.send(call.send_message(text).await);
                        }
                    }
                }
            });
        });

        Self { tx }
    }

    pub(super) async fn send<T>(
        &self,
        build: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, TgCallsError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(build(reply_tx))
            .map_err(|_| TgCallsError::WorkerGone)?;
        reply_rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }
}

pub(super) fn silent_media() -> MediaDescription {
    MediaDescription {
        microphone: None,
        speaker: None,
        camera: None,
        screen: None,
    }
}
