use super::*;
use crate::error::TgCallsError;
use crate::ChatId;
use ntgcalls::{
    AudioDescription, FrameData, MediaDescription, SsrcGroup, StreamDevice, StreamMode,
    VideoDescription,
};

impl ConferenceCalls {
    /// Replaces everything `chat_id`'s conference is capturing or playing
    /// back. See [`crate::ConferenceCall::set_sources`].
    pub async fn set_sources(
        &self,
        chat_id: impl Into<ChatId>,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.set_sources(mode, media).await
    }

    pub async fn mute(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.mute().await
    }

    pub async fn unmute(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.unmute().await
    }

    pub async fn pause(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.pause().await
    }

    pub async fn resume(&self, chat_id: impl Into<ChatId>) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.resume().await
    }

    pub async fn set_video(
        &self,
        chat_id: impl Into<ChatId>,
        camera: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.set_video(camera).await
    }

    pub async fn set_audio(
        &self,
        chat_id: impl Into<ChatId>,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.set_audio(microphone).await
    }

    pub async fn set_screen(
        &self,
        chat_id: impl Into<ChatId>,
        screen: Option<VideoDescription>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.set_screen(screen).await
    }

    /// See [`crate::ConferenceCall::send_external_frame`].
    pub async fn send_external_frame(
        &self,
        chat_id: impl Into<ChatId>,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .send_external_frame(device, frame, frame_data)
            .await
    }

    /// See [`crate::ConferenceCall::add_incoming_video`].
    pub async fn add_incoming_video(
        &self,
        chat_id: impl Into<ChatId>,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .add_incoming_video(user_id, endpoint, ssrc_groups)
            .await
    }

    pub async fn remove_incoming_video(
        &self,
        chat_id: impl Into<ChatId>,
        endpoint: &str,
    ) -> Result<bool, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id)
            .await?
            .remove_incoming_video(endpoint)
            .await
    }

    /// See [`crate::ConferenceCall::set_volume`].
    pub async fn set_volume(
        &self,
        chat_id: impl Into<ChatId>,
        user_id: i64,
        volume: i32,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.set_volume(user_id, volume).await
    }

    /// See [`crate::ConferenceCall::send_message`].
    pub async fn send_message(
        &self,
        chat_id: impl Into<ChatId>,
        text: impl Into<String>,
    ) -> Result<(), TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.send_message(text).await
    }
}
