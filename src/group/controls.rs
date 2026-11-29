use super::*;

impl Call {
    /// Joins the call again on the same connection slot and restores your
    /// sources. Use it when the call stopped carrying media but you are
    /// still in it, for example after the network changed.
    pub async fn rejoin(&mut self) -> Result<(), TgCallsError> {
        self.require_joined()?;
        let call = self.active_call.clone().ok_or(TgCallsError::NotJoined)?;
        let ntg_id = ntg_chat_id(self.chat_id);
        let params = self.ntg.rejoin(ntg_id).await?;

        let (tx, rx) = oneshot::channel();
        *self.connect_slot.lock().unwrap() = Some(tx);
        let transport = mtproto::join_call(&self.client, call, &params).await?;
        self.ntg.connect(ntg_id, &transport, false).await?;
        rx.await.expect("connection callback never fired")?;

        self.ntg
            .set_stream_sources(ntg_id, StreamMode::Capture, &self.media)
            .await?;
        self.push_media_state().await
    }

    /// Pauses the outgoing stream (audio and video). Other participants
    /// see your video as paused.
    pub async fn pause(&mut self) -> Result<(), TgCallsError> {
        self.require_joined()?;
        self.ntg.pause(ntg_chat_id(self.chat_id)).await?;
        self.push_media_state().await
    }

    pub async fn resume(&mut self) -> Result<(), TgCallsError> {
        self.require_joined()?;
        self.ntg.resume(ntg_chat_id(self.chat_id)).await?;
        self.push_media_state().await
    }

    /// Silences your mic without leaving or changing the source.
    pub async fn mute(&mut self) -> Result<(), TgCallsError> {
        self.require_joined()?;
        self.ntg.mute(ntg_chat_id(self.chat_id)).await?;
        self.push_media_state().await
    }

    pub async fn unmute(&mut self) -> Result<(), TgCallsError> {
        self.require_joined()?;
        self.ntg.unmute(ntg_chat_id(self.chat_id)).await?;
        self.push_media_state().await
    }

    /// Sets how loud `user_id` sounds to *you* in this call. 0 = muted for
    /// you, 10000 = 100% (default), up to 20000 = 200%. This is a
    /// per-listener preference, not a broadcast-wide control.
    pub async fn set_volume(&self, user_id: i64, volume: i32) -> Result<(), TgCallsError> {
        self.require_joined()?;
        let call = self
            .active_call
            .as_ref()
            .ok_or(TgCallsError::NotJoined)?
            .clone();
        let access_hash = mtproto::get_user_access_hash(&self.client, user_id).await?;
        mtproto::set_volume(&self.client, call, user_id, access_hash, volume).await
    }
}
