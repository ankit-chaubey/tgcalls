use super::*;

const JOIN_MAX_RETRIES: u32 = 3;

const JOIN_RETRY_BASE_DELAY: Duration = Duration::from_millis(500);

fn is_transient(err: &TgCallsError) -> bool {
    if !matches!(err, TgCallsError::Ferogram(_) | TgCallsError::NtgCalls(_)) {
        return false;
    }
    let msg = err.to_string().to_uppercase();
    msg.contains("FLOOD_WAIT")
        || msg.contains("TIMEOUT")
        || msg.contains("-500")
        || msg.contains("INTERNAL")
        || msg.contains("CONNECTION")
}

impl Call {
    pub async fn join(&mut self, media: impl Into<MediaDescription>) -> Result<(), TgCallsError> {
        self.join_inner(media.into(), false).await
    }

    /// Like `join`, but starts a new voice chat first if none is active yet, instead of failing with `NoActiveGroupCall`.
    pub async fn create_and_join(
        &mut self,
        media: impl Into<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        self.join_inner(media.into(), true).await
    }

    pub(super) async fn join_inner(
        &mut self,
        media: MediaDescription,
        auto_start: bool,
    ) -> Result<(), TgCallsError> {
        if self.state != CallState::Idle {
            return Err(TgCallsError::AlreadyJoined);
        }

        let mut attempt = 0;
        loop {
            match self.try_join(media.clone(), auto_start).await {
                Ok(()) => return Ok(()),
                Err(e) if attempt < JOIN_MAX_RETRIES && is_transient(&e) => {
                    attempt += 1;
                    let delay = JOIN_RETRY_BASE_DELAY * 2u32.pow(attempt - 1);
                    warn!(
                        "tgcalls: join attempt {} failed ({}), retrying in {:?}",
                        attempt, e, delay
                    );
                    self.state = CallState::Idle;
                    self.active_call = None;
                    tokio::time::sleep(delay).await;
                }
                Err(e) => {
                    self.state = CallState::Idle;
                    return Err(e);
                }
            }
        }
    }

    async fn try_join(
        &mut self,
        media: MediaDescription,
        auto_start: bool,
    ) -> Result<(), TgCallsError> {
        self.state = CallState::Joining;

        let call = if auto_start {
            mtproto::resolve_or_create_call(&self.client, self.chat_id).await?
        } else {
            mtproto::resolve_call(&self.client, self.chat_id).await?
        };
        let ntg_id = ntg_chat_id(self.chat_id);

        let params_json = self.ntg.create_call(ntg_id).await?;
        debug!(
            "tgcalls: create params ({} bytes): {}",
            params_json.len(),
            params_json
        );

        let (tx, rx) = oneshot::channel();
        *self.connect_slot.lock().unwrap() = Some(tx);

        let transport_json = mtproto::join_call(&self.client, call.clone(), &params_json).await?;
        debug!(
            "tgcalls: transport received ({} bytes): {}",
            transport_json.len(),
            transport_json
        );

        self.ntg.connect(ntg_id, &transport_json, false).await?;

        rx.await.expect("connection callback never fired")?;

        self.sync = MediaStateSync::default();
        self.start_state_sync(call.clone());
        self.ntg
            // sources set before the connection is up are silently dropped.
            .set_stream_sources(ntg_id, StreamMode::Capture, &media)
            .await?;
        self.media = media;

        if let Err(e) = self
            .sync
            // join announces video on, send the real state so audio-only joins do not look like video ones.
            .refresh(&self.client, call.clone(), &self.ntg, ntg_id)
            .await
        {
            warn!("tgcalls: initial media state sync failed: {}", e);
        }

        self.active_call = Some(call);
        self.state = CallState::Joined;
        info!("tgcalls: joined chat {}", self.chat_id);
        debug!("tgcalls: stream sources configured");
        Ok(())
    }

    pub async fn leave(&mut self) -> Result<(), TgCallsError> {
        if self.state != CallState::Joined {
            return Err(TgCallsError::NotJoined);
        }
        self.state = CallState::Leaving;

        if self.presentation_active {
            if let Err(e) = self.stop_presentation().await {
                warn!("tgcalls: stop_presentation error (ignored): {}", e);
            }
        }

        if let Err(e) = self.ntg.stop(ntg_chat_id(self.chat_id)).await {
            warn!("tgcalls: ntg stop error (ignored): {}", e);
        }

        let leave_result = match self.active_call.take() {
            Some(call) => mtproto::leave_call(&self.client, call, 0).await,
            None => Ok(()),
        };

        // reset even if the leave RPC failed, otherwise we are stuck in Leaving for good.
        self.video_subs.lock().unwrap().clear();
        self.media = no_media();
        self.state = CallState::Idle;

        if let Err(e) = leave_result {
            warn!(
                "tgcalls: leaveGroupCall signaling failed (state still reset, safe to retry): {}",
                e
            );
            return Err(e);
        }

        info!("tgcalls: left chat {}", self.chat_id);
        Ok(())
    }
}
