use super::*;
use crate::error::TgCallsError;
use crate::ChatId;
use ferogram::tl;
use ntgcalls::{CallType, ConnectionMode, MediaDescription, MediaState, StreamMode};

impl ConferenceCalls {
    pub async fn media_state(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<MediaState, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.media_state().await
    }

    /// What `chat_id`'s conference is currently capturing.
    pub async fn current_media(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<MediaDescription, TgCallsError> {
        let chat_id = chat_id.into().get();
        Ok(self.get(chat_id).await?.current_media())
    }

    pub async fn played_seconds(
        &self,
        chat_id: impl Into<ChatId>,
        mode: StreamMode,
    ) -> Result<u64, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.played_seconds(mode).await
    }

    pub async fn call_type(&self, chat_id: impl Into<ChatId>) -> Result<CallType, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.call_type().await
    }

    pub async fn connection_mode(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<ConnectionMode, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.connection_mode().await
    }

    pub async fn cpu_usage(&self, chat_id: impl Into<ChatId>) -> Result<f64, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.cpu_usage().await
    }

    /// See [`crate::ConferenceCall::get_participants`].
    pub async fn get_participants(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<Vec<tl::types::GroupCallParticipant>, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.get_participants().await
    }

    /// The safety-number-style verification emoji for `chat_id`'s
    /// conference. See [`crate::ConferenceCall::fingerprint_emojis`].
    pub async fn fingerprint_emojis(
        &self,
        chat_id: impl Into<ChatId>,
    ) -> Result<String, TgCallsError> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await?.fingerprint_emojis().await
    }

    pub async fn is_joined(&self, chat_id: impl Into<ChatId>) -> bool {
        let chat_id = chat_id.into().get();
        match self.active.lock().await.get(&chat_id) {
            Some(conference) => conference.is_joined().await,
            None => false,
        }
    }

    /// `chat_id`'s conference invite link. See [`crate::ConferenceCall::invite_link`].
    pub async fn invite_link(&self, chat_id: impl Into<ChatId>) -> Option<String> {
        let chat_id = chat_id.into().get();
        self.get(chat_id).await.ok()?.invite_link().await
    }
}
