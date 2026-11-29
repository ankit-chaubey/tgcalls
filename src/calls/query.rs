use super::*;

impl Calls {
    /// How far into the current stream `chat_id` is. `total`/`remaining`
    /// are `None` for sources ffprobe couldn't measure (a live stream, a
    /// device, a recording target).
    pub async fn progress(&self, chat_id: impl Into<ChatId>) -> Result<Progress, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Progress).await
    }

    /// A one-call snapshot of `chat_id`'s call: joined state, call type,
    /// connection mode, mute/video-pause flags, and progress - instead of
    /// five separate round trips.
    pub async fn status(&self, chat_id: impl Into<ChatId>) -> Result<CallStatus, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::Status).await
    }

    /// Raw seconds ntgcalls has played for the stream, accumulated over the
    /// whole session. [`Calls::progress`] is the per-track version.
    pub async fn played_seconds(
        &self,
        chat_id: impl Into<ChatId>,
        mode: StreamMode,
    ) -> Result<u64, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(|r| Command::PlayedSeconds(mode, r))
            .await
    }

    /// CPU used by `chat_id`'s native call stack, as a fraction of one core.
    pub async fn cpu_usage(&self, chat_id: impl Into<ChatId>) -> Result<f64, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::CpuUsage).await
    }

    /// Current mute / pause / camera / screen flags for `chat_id`.
    pub async fn media_state(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<MediaState, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::MediaState).await
    }

    /// What `chat_id` is currently capturing (mic, camera, screen).
    pub async fn current_media(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<MediaDescription, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::CurrentMedia).await
    }

    pub async fn get_participants(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<Vec<tl::types::GroupCallParticipant>, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send(Command::GetParticipants)
            .await
    }

    pub async fn call_type(&self, chat_id: impl Into<ChatId>) -> Result<CallType, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::CallType).await
    }

    pub async fn connection_mode(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<ConnectionMode, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send(Command::ConnectionMode).await
    }
}
