use super::*;

impl Call {
    /// `user_id` is the participant whose video you want to subscribe to.
    pub async fn add_incoming_video(
        &mut self,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        self.require_joined()?;
        Ok(self
            .ntg
            .add_incoming_video(ntg_chat_id(self.chat_id), user_id, endpoint, ssrc_groups)
            .await?)
    }

    pub async fn remove_incoming_video(&mut self, endpoint: &str) -> Result<bool, TgCallsError> {
        self.require_joined()?;
        Ok(self
            .ntg
            .remove_incoming_video(ntg_chat_id(self.chat_id), endpoint)
            .await?)
    }

    pub async fn send_external_frame(
        &mut self,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> Result<(), TgCallsError> {
        self.require_joined()?;
        Ok(self
            .ntg
            .send_external_frame(ntg_chat_id(self.chat_id), device, frame, frame_data)
            .await?)
    }

    pub async fn send_broadcast_timestamp(&mut self, timestamp: i64) -> Result<(), TgCallsError> {
        self.require_joined()?;
        Ok(self
            .ntg
            .send_broadcast_timestamp(ntg_chat_id(self.chat_id), timestamp)
            .await?)
    }

    pub async fn send_broadcast_part(
        &mut self,
        segment_id: i64,
        part_id: i32,
        status: MediaSegmentPartStatus,
        quality_update: bool,
        frame: &[u8],
    ) -> Result<(), TgCallsError> {
        self.require_joined()?;
        Ok(self
            .ntg
            .send_broadcast_part(
                ntg_chat_id(self.chat_id),
                segment_id,
                part_id,
                status,
                quality_update,
                Some(frame),
            )
            .await?)
    }

    /// Replaces everything being captured (`StreamMode::Capture`: mic,
    /// camera, screen) or played back (`StreamMode::Playback`: where
    /// incoming audio / video goes, e.g. a recording target) in one call.
    /// Anything missing from `media` is removed. For changing one source
    /// and keeping the rest, use [`crate::Call::set_audio`], [`crate::Call::set_video`]
    /// or [`crate::Call::set_screen`].
    pub async fn set_sources(
        &mut self,
        stream_mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        self.require_joined()?;
        self.ntg
            .set_stream_sources(ntg_chat_id(self.chat_id), stream_mode, media)
            .await?;
        if stream_mode == StreamMode::Capture {
            self.media = media.clone();
            // Dropping the screen source ends the share, so close the
            // presentation connection too instead of leaving it dangling.
            if self.presentation_active && media.screen.is_none() {
                self.stop_presentation().await?;
            }
            self.push_media_state().await?;
        }
        Ok(())
    }

    /// Turns the camera on (`Some`), swaps it, or turns it off (`None`)
    /// without touching the mic or screen. Works at any time while joined.
    pub async fn set_video(
        &mut self,
        camera: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        let mut media = self.media.clone();
        media.camera = camera;
        self.set_sources(StreamMode::Capture, &media).await
    }

    /// Sets, swaps or removes the outgoing audio source. To silence the
    /// mic while keeping the source, use [`crate::Call::mute`] instead.
    pub async fn set_audio(
        &mut self,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        let mut media = self.media.clone();
        media.microphone = microphone;
        self.set_sources(StreamMode::Capture, &media).await
    }

    /// Starts screen sharing (`Some`), swaps the shared source, or stops
    /// sharing (`None`). Handles the separate presentation connection.
    pub async fn set_screen(
        &mut self,
        screen: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        match screen {
            Some(s) if self.presentation_active => {
                let mut media = self.media.clone();
                media.screen = Some(s);
                self.set_sources(StreamMode::Capture, &media).await
            }
            Some(s) => self.join_presentation(s).await,
            None => {
                self.stop_presentation().await?;
                if self.media.screen.is_some() {
                    let mut media = self.media.clone();
                    media.screen = None;
                    self.set_sources(StreamMode::Capture, &media).await?;
                }
                Ok(())
            }
        }
    }

    /// What is currently being captured (mic, camera, screen).
    pub fn current_media(&self) -> &MediaDescription {
        &self.media
    }

    /// Forwards ntgcalls' state changes to Telegram, in order, and to the
    /// event handler. ntgcalls calls back on its native thread, so the
    /// callback only queues; a task on this runtime does the RPC.
    pub(super) fn start_state_sync(&mut self, call: tl::enums::InputGroupCall) {
        let (tx, mut rx) = mpsc::unbounded_channel::<MediaState>();
        self.ntg.on_upgrade(move |_chat_id, state| {
            let _ = tx.send(state);
        });
        let client = self.client.clone();
        let handler = self.event_handler.clone();
        let sync = self.sync.clone();
        tokio::spawn(async move {
            while let Some(state) = rx.recv().await {
                if let Some(h) = &handler {
                    h(GroupEvent::MediaStateChanged(state.clone()));
                }
                if let Err(e) = sync.push(&client, call.clone(), &state).await {
                    warn!("tgcalls: media state sync failed: {}", e);
                }
            }
        });
    }

    /// Tells Telegram the state ntgcalls has right now. Every control calls
    /// this directly, because ntgcalls' own state callback does not fire
    /// for every change. A push that changes nothing is skipped.
    pub(super) async fn push_media_state(&self) -> Result<(), TgCallsError> {
        let call = self.active_call.clone().ok_or(TgCallsError::NotJoined)?;
        self.sync
            .refresh(&self.client, call, &self.ntg, ntg_chat_id(self.chat_id))
            .await
    }
}
