use super::*;

impl P2PCall {
    pub(super) fn require_active(&self) -> Result<(), TgCallsError> {
        if matches!(self.state, P2PCallState::Idle | P2PCallState::Ended) {
            return Err(TgCallsError::P2PNotActive);
        }
        Ok(())
    }

    /// Silences the mic. The other side is told by ntgcalls itself.
    pub async fn mute(&self) -> Result<(), TgCallsError> {
        self.require_active()?;
        self.ntg.mute(self.user_id).await?;
        Ok(())
    }

    pub async fn unmute(&self) -> Result<(), TgCallsError> {
        self.require_active()?;
        self.ntg.unmute(self.user_id).await?;
        Ok(())
    }

    /// Pauses the outgoing stream (audio and video).
    pub async fn pause(&self) -> Result<(), TgCallsError> {
        self.require_active()?;
        self.ntg.pause(self.user_id).await?;
        Ok(())
    }

    pub async fn resume(&self) -> Result<(), TgCallsError> {
        self.require_active()?;
        self.ntg.resume(self.user_id).await?;
        Ok(())
    }

    pub async fn media_state(&self) -> Result<MediaState, TgCallsError> {
        self.require_active()?;
        Ok(self.ntg.get_state(self.user_id).await?)
    }

    /// Seconds of the given stream played so far.
    pub async fn played_seconds(&self, stream_mode: StreamMode) -> Result<u64, TgCallsError> {
        self.require_active()?;
        Ok(self.ntg.time(self.user_id, stream_mode).await?)
    }

    /// CPU used by the native call stack, as a fraction of one core.
    pub async fn cpu_usage(&self) -> Result<f64, TgCallsError> {
        Ok(self.ntg.cpu_usage().await?)
    }

    pub async fn call_type(&self) -> Result<CallType, TgCallsError> {
        self.require_active()?;
        Ok(self.ntg.get_call_type(self.user_id).await?)
    }

    pub async fn connection_mode(&self) -> Result<ConnectionMode, TgCallsError> {
        self.require_active()?;
        Ok(self.ntg.get_connection_mode(self.user_id).await?)
    }
}
