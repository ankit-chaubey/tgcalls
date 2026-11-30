use super::*;

impl Calls {
    /// Joins and streams `source`, or switches the stream if already joined.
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

    /// Joins and streams exactly `media`, or switches to it if already joined: any mix of mic, camera and screen, custom resolution, devices or external frames.
    pub async fn play_media(
        &self,
        chat_id: impl Into<ChatId>,
        media: impl Into<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let media = media.into();
        let worker = self.get_or_create(chat_id).await?;
        worker.send(|r| Command::Play(media, None, r)).await
    }

    /// Restarts the stream at `offset` into `source`: fast, keyframe-based, not frame-accurate, and done by ffmpeg.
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

    /// Records `media` (see `Media::record_audio`/`record_video`/ `record_screen`), joining silently first if not already in the call.
    pub async fn record(
        &self,
        chat_id: impl Into<ChatId>,
        media: impl Into<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let media = media.into();
        self.get_or_create(chat_id)
            .await?
            .send(|r| Command::Record(media, r))
            .await
    }

    /// Leaves `chat_id`'s call and tears down its worker thread.
    pub async fn leave(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        let worker = self.get(chat_id).await?;
        let result = worker.send(Command::Leave).await;
        self.active.lock().await.remove(&chat_id);
        result
    }

    /// Joins `chat_id`'s call again and restores its sources, see [`crate::Call::rejoin`].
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

    /// Camera on (`Some`), swapped, or off (`None`), without touching the mic or screen.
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

    /// Sets, swaps or removes the outgoing audio source.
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

    /// Starts screen sharing (`Some`), swaps the shared source, or stops sharing (`None`).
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

    /// Replaces everything `chat_id` is capturing or playing back, in one call.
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

    /// Subscribes to a remote video stream in `chat_id`.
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

    /// Pushes one raw frame into a source configured with `MediaSource::External` (see [`crate::Media::external`]).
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
}
