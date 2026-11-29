use super::*;
use crate::error::TgCallsError;
use ntgcalls::{
    CallType, ConnectionMode, FrameData, MediaDescription, MediaState, SsrcGroup, StreamDevice,
    StreamMode,
};
use tracing::warn;

impl Actor {
    pub(super) async fn set_sources(
        &mut self,
        mode: StreamMode,
        media: MediaDescription,
        reply: Reply<()>,
    ) {
        let result = if self.state != ConferenceState::Joined {
            Err(TgCallsError::NotJoined)
        } else {
            let result = self
                .ntg
                .set_stream_sources(self.ntg_id, mode, &media)
                .await
                .map_err(TgCallsError::from);
            // Only what you send changes the media self.state
            // Telegram shows; playback targets don't.
            if result.is_ok() && mode == StreamMode::Capture {
                self.has_video = media.camera.is_some() || media.screen.is_some();
                self.current = media;
                *self.media_mirror.lock().unwrap() = self.current.clone();
                push_media_state(
                    &self.sync,
                    &self.client,
                    &self.ntg,
                    self.ntg_id,
                    &self.active_call,
                )
                .await;
            }
            result
        };
        let _ = reply.send(result);
    }

    pub(super) async fn incoming_video(
        &mut self,
        user_id: i64,
        endpoint: String,
        ssrc_groups: Vec<SsrcGroup>,
        reply: Reply<u32>,
    ) {
        let result = if self.state != ConferenceState::Joined {
            Err(TgCallsError::NotJoined)
        } else {
            self.ntg
                .add_incoming_video(self.ntg_id, user_id, &endpoint, &ssrc_groups)
                .await
                .map_err(TgCallsError::from)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn remove_incoming_video(&mut self, endpoint: String, reply: Reply<bool>) {
        let result = if self.state != ConferenceState::Joined {
            Err(TgCallsError::NotJoined)
        } else {
            self.ntg
                .remove_incoming_video(self.ntg_id, &endpoint)
                .await
                .map_err(TgCallsError::from)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn played_seconds(&mut self, mode: StreamMode, reply: Reply<u64>) {
        let result = if self.state != ConferenceState::Joined {
            Err(TgCallsError::NotJoined)
        } else {
            self.ntg
                .time(self.ntg_id, mode)
                .await
                .map_err(TgCallsError::from)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn call_type(&mut self, reply: Reply<CallType>) {
        let result = if self.state != ConferenceState::Joined {
            Err(TgCallsError::NotJoined)
        } else {
            self.ntg
                .get_call_type(self.ntg_id)
                .await
                .map_err(TgCallsError::from)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn connection_mode(&mut self, reply: Reply<ConnectionMode>) {
        let result = if self.state != ConferenceState::Joined {
            Err(TgCallsError::NotJoined)
        } else {
            self.ntg
                .get_connection_mode(self.ntg_id)
                .await
                .map_err(TgCallsError::from)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn cpu_usage(&mut self, reply: Reply<f64>) {
        let _ = reply.send(self.ntg.cpu_usage().await.map_err(TgCallsError::from));
    }

    pub(super) async fn control(&mut self, control: Control, reply: Reply<()>) {
        let result: Result<(), TgCallsError> = async {
            if self.state != ConferenceState::Joined {
                return Err(TgCallsError::NotJoined);
            }
            match control {
                Control::Mute => {
                    self.ntg.mute(self.ntg_id).await?;
                }
                Control::Unmute => {
                    self.ntg.unmute(self.ntg_id).await?;
                }
                Control::Pause => {
                    self.ntg.pause(self.ntg_id).await?;
                }
                Control::Resume => {
                    self.ntg.resume(self.ntg_id).await?;
                }
                source => {
                    let mut next = self.current.clone();
                    match source {
                        Control::Video(c) => next.camera = c,
                        Control::Audio(m) => next.microphone = m,
                        Control::Screen(sc) => next.screen = sc,
                        _ => unreachable!("handled above"),
                    }
                    self.ntg
                        .set_stream_sources(self.ntg_id, StreamMode::Capture, &next)
                        .await?;
                    self.has_video = next.camera.is_some() || next.screen.is_some();
                    self.current = next;
                    *self.media_mirror.lock().unwrap() = self.current.clone();
                }
            }
            push_media_state(
                &self.sync,
                &self.client,
                &self.ntg,
                self.ntg_id,
                &self.active_call,
            )
            .await;
            Ok(())
        }
        .await;
        let _ = reply.send(result);
    }

    pub(super) async fn external_frame(
        &mut self,
        device: StreamDevice,
        data: Vec<u8>,
        frame_data: FrameData,
        reply: Reply<()>,
    ) {
        let result = if self.state == ConferenceState::Joined {
            self.ntg
                .send_external_frame(self.ntg_id, device, &data, &frame_data)
                .await
                .map_err(TgCallsError::from)
        } else {
            Err(TgCallsError::NotJoined)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn media_state(&mut self, reply: Reply<MediaState>) {
        let result = if self.state == ConferenceState::Joined {
            self.ntg
                .get_state(self.ntg_id)
                .await
                .map_err(TgCallsError::from)
        } else {
            Err(TgCallsError::NotJoined)
        };
        let _ = reply.send(result);
    }

    pub(super) async fn state_changed(&mut self, st: MediaState) {
        (self.handler)(ConferenceEvent::MediaStateChanged(st.clone()));
        if let Some(call) = &self.active_call {
            if let Err(e) = self.sync.push(&self.client, call.clone(), &st).await {
                warn!("tgcalls: media self.state self.sync failed: {}", e);
            }
        }
    }
}
