use super::*;

impl Call {
    pub(super) async fn join_presentation(
        &mut self,
        screen: VideoDescription,
    ) -> Result<(), TgCallsError> {
        self.require_joined()?;
        if self.presentation_active {
            return Err(TgCallsError::AlreadyJoined);
        }
        let ntg_id = ntg_chat_id(self.chat_id);
        let params_json = self.ntg.init_presentation(ntg_id).await?;
        debug!("tgcalls: presentation params ({} bytes)", params_json.len());

        let call = self
            .active_call
            .as_ref()
            .ok_or(TgCallsError::NotJoined)?
            .clone();
        let transport_json = mtproto::join_presentation(&self.client, call, &params_json).await?;
        debug!(
            "tgcalls: presentation transport received ({} bytes)",
            transport_json.len()
        );

        self.ntg.connect(ntg_id, &transport_json, true).await?;

        // ntgcalls drops every device missing from the description, so keep mic and camera.
        let mut desc = self.media.clone();
        desc.screen = Some(screen);
        if let Err(e) = self
            .ntg
            .set_stream_sources(ntg_id, StreamMode::Capture, &desc)
            .await
        {
            let _ = self.ntg.stop_presentation(ntg_id).await;
            if let Some(call) = self.active_call.clone() {
                let _ = mtproto::leave_presentation(&self.client, call).await;
            }
            return Err(e.into());
        }
        self.media = desc;

        self.presentation_active = true;
        if let Err(e) = self.push_media_state().await {
            warn!(
                "tgcalls: media state sync after presentation start failed: {}",
                e
            );
        }
        info!("tgcalls: presentation started in chat {}", self.chat_id);
        Ok(())
    }

    pub(super) async fn stop_presentation(&mut self) -> Result<(), TgCallsError> {
        self.require_joined()?;
        if !self.presentation_active {
            return Ok(());
        }
        let ntg_id = ntg_chat_id(self.chat_id);
        if let Err(e) = self.ntg.stop_presentation(ntg_id).await {
            warn!("tgcalls: ntg stop_presentation error (ignored): {}", e);
        }
        let call = self
            .active_call
            .as_ref()
            .ok_or(TgCallsError::NotJoined)?
            .clone();
        let leave_result = mtproto::leave_presentation(&self.client, call).await;

        self.presentation_active = false;
        self.media.screen = None;
        if let Err(e) = self.push_media_state().await {
            warn!(
                "tgcalls: media state sync after presentation stop failed: {}",
                e
            );
        }

        leave_result?;
        info!("tgcalls: presentation stopped in chat {}", self.chat_id);
        Ok(())
    }

    pub(crate) fn is_presentation_active(&self) -> bool {
        self.presentation_active
    }
}
