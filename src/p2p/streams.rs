use super::*;

impl P2PCall {
    /// Replaces everything being captured (`StreamMode::Capture`) or played
    /// back (`StreamMode::Playback`, e.g. a recording target) in one call.
    /// Anything missing from `media` is removed. Call after
    /// `run_signaling()` returns true. To change one source and keep the
    /// rest, use [`P2PCall::set_audio`], [`P2PCall::set_video`] or
    /// [`P2PCall::set_screen`].
    pub async fn set_sources(
        &self,
        stream_mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        if matches!(self.state, P2PCallState::Idle | P2PCallState::Ended) {
            return Err(TgCallsError::P2PNotActive);
        }
        self.ntg
            .set_stream_sources(self.user_id, stream_mode, media)
            .await?;
        if stream_mode == StreamMode::Capture {
            *self.media.lock().unwrap() = media.clone();
        }
        Ok(())
    }

    /// Turns the camera on (`Some`), swaps it, or turns it off (`None`)
    /// without touching the mic or screen. Works at any time during the call.
    pub async fn set_video(&self, camera: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.update_media(|m| m.camera = camera).await
    }

    /// Sets, swaps or removes the outgoing audio source. To silence the
    /// mic while keeping the source, use [`P2PCall::mute`] instead.
    pub async fn set_audio(
        &self,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        self.update_media(|m| m.microphone = microphone).await
    }

    /// Starts (`Some`), swaps or stops (`None`) screen sharing.
    pub async fn set_screen(&self, screen: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.update_media(|m| m.screen = screen).await
    }

    /// Changes one source and keeps the rest. See `media_gate`.
    pub(super) async fn update_media(
        &self,
        change: impl FnOnce(&mut MediaDescription),
    ) -> Result<(), TgCallsError> {
        let _gate = self.media_gate.lock().await;
        let mut media = self.media.lock().unwrap().clone();
        change(&mut media);
        self.set_sources(StreamMode::Capture, &media).await
    }

    /// What is currently being captured (mic, camera, screen).
    pub fn current_media(&self) -> MediaDescription {
        self.media.lock().unwrap().clone()
    }

    /// P2P calls only ever have one peer, so both `user_id` args are the
    /// same peer this P2PCall was constructed with.
    /// Subscribes to a remote video stream. `user_id` is whose stream it
    /// is (the peer, in a private call); same arguments as on
    /// [`crate::Call::add_incoming_video`], so generic code can use either.
    pub async fn add_incoming_video(
        &self,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[ntgcalls::SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        self.require_active()?;
        Ok(self
            .ntg
            .add_incoming_video(self.user_id, user_id, endpoint, ssrc_groups)
            .await?)
    }

    pub async fn remove_incoming_video(&self, endpoint: &str) -> Result<bool, TgCallsError> {
        if matches!(self.state, P2PCallState::Idle | P2PCallState::Ended) {
            return Err(TgCallsError::P2PNotActive);
        }
        Ok(self
            .ntg
            .remove_incoming_video(self.user_id, endpoint)
            .await?)
    }

    /// Registers a frame callback. Uses its own callback slot, independent
    /// of the signaling/connection callbacks `connect()` sets up.
    pub fn on_frames(
        &mut self,
        callback: impl Fn(i64, StreamMode, ntgcalls::StreamDevice, Vec<ntgcalls::Frame>)
            + Send
            + Sync
            + 'static,
    ) {
        self.ntg.on_frames(callback);
    }

    /// Registers a callback for when a stream (or a recording target)
    /// reaches its end. Same meaning as `GroupEvent::StreamEnded` on group
    /// calls. Fires on ntgcalls' native thread, like the other callbacks.
    pub fn on_stream_end(
        &mut self,
        callback: impl Fn(ntgcalls::StreamType, ntgcalls::StreamDevice) + Send + Sync + 'static,
    ) {
        self.ntg
            .on_stream_end(move |_user_id, stream_type, device| callback(stream_type, device));
    }

    /// Registers a callback for changes to your own media state (mute,
    /// camera, screen, pause), the P2P counterpart of
    /// `GroupEvent::MediaStateChanged`. Fires on ntgcalls' native thread, so
    /// hand the state to a channel or `tokio::spawn` for anything real. The
    /// other side is told by ntgcalls itself; this is only for your own UI.
    pub fn on_media_state(&mut self, callback: impl Fn(MediaState) + Send + Sync + 'static) {
        self.ntg.on_upgrade(move |_user_id, state| callback(state));
    }

    /// See the note on [`P2PCall::on_frames`].
    pub fn on_remote_source_change(
        &mut self,
        callback: impl Fn(i64, ntgcalls::RemoteSource) + Send + Sync + 'static,
    ) {
        self.ntg.on_remote_source_change(callback);
    }

    pub async fn send_external_frame(
        &self,
        device: ntgcalls::StreamDevice,
        frame: &[u8],
        frame_data: &ntgcalls::FrameData,
    ) -> Result<(), TgCallsError> {
        Ok(self
            .ntg
            .send_external_frame(self.user_id, device, frame, frame_data)
            .await?)
    }
}
