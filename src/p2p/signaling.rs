use super::*;
use crate::mtproto::{PhoneCallState, PhoneUpdate};

impl P2PCall {
    /// Pump signaling in both directions until ICE+DTLS is up or fails.
    pub async fn run_signaling(
        &mut self,
        sig_out_rx: &mut mpsc::Receiver<Vec<u8>>,
        conn_rx: &mut mpsc::Receiver<bool>,
        stream: &mut ferogram::UpdateStream,
    ) -> Result<bool, TgCallsError> {
        let call_id = self.call_id.ok_or(TgCallsError::P2PNotActive)?;
        let call_access_hash = self.call_access_hash.ok_or(TgCallsError::P2PNotActive)?;
        let peer = mtproto::input_phone_call(call_id, call_access_hash);

        let client_clone = self.client.clone();
        let (out_err_tx, mut out_err_rx) = mpsc::channel::<TgCallsError>(4);
        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);

        tokio::spawn(async move {
            while let Some(bytes) = out_rx.recv().await {
                debug!("p2p: sending {} signaling bytes to Telegram", bytes.len());
                if let Err(e) =
                    mtproto::send_p2p_signaling(&client_clone, peer.clone(), &bytes).await
                {
                    let _ = out_err_tx.try_send(e);
                    break;
                }
            }
        });

        while let Ok(bytes) = sig_out_rx.try_recv() {
            let _ = out_tx.try_send(bytes);
        }

        loop {
            tokio::select! {
                biased;

                Some(bytes) = sig_out_rx.recv() => {
                    let _ = out_tx.try_send(bytes);
                }

                Some(e) = out_err_rx.recv() => {
                    return Err(e);
                }

                maybe_upd = stream.next_raw() => {
                    let upd = match maybe_upd {
                        Some(u) => u,
                        None => return Err(TgCallsError::TransportParse("client disconnected during signaling".into())),
                    };

                    match mtproto::phone_update(upd.inner) {
                        Some(PhoneUpdate::Signaling { call_id: id, data }) if id == call_id => {
                            debug!("p2p: received {} signaling bytes from Telegram", data.len());
                            self.ntg.send_signaling_data(self.user_id, &data).await?;
                        }
                        Some(PhoneUpdate::State(PhoneCallState::Discarded { id, .. }))
                            if id == call_id =>
                        {
                            return Err(TgCallsError::TransportParse("call discarded during signaling".into()));
                        }
                        _ => {}
                    }
                }

                Some(connected) = conn_rx.recv() => {
                    if connected {
                        info!("p2p: ICE+DTLS connected");
                        self.state = P2PCallState::Connected;
                        while let Ok(bytes) = sig_out_rx.try_recv() {
                            let _ = out_tx.try_send(bytes);
                        }
                        return Ok(true);
                    } else {
                        warn!("p2p: WebRTC connection failed or timed out");
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// Feed incoming signaling bytes from updatePhoneCallSignalingData manually (run_signaling already does this for you internally).
    pub async fn receive_signaling_data(&self, data: &[u8]) -> Result<(), TgCallsError> {
        if matches!(self.state, P2PCallState::Idle | P2PCallState::Ended) {
            return Err(TgCallsError::P2PNotActive);
        }
        Ok(self.ntg.send_signaling_data(self.user_id, data).await?)
    }

    /// Feed this raw `PhoneCall` updates from your own update loop after `connect()` has succeeded, to detect the other side hanging up on an already-live call.
    pub fn handle_update(&mut self, call: &ferogram::tl::enums::PhoneCall) -> Option<P2PEvent> {
        let ferogram::tl::enums::PhoneCall::Discarded(d) = call else {
            return None;
        };
        if Some(d.id) != self.call_id {
            return None;
        }
        self.state = P2PCallState::Ended;
        Some(P2PEvent::Discarded(d.reason.clone()))
    }

    pub(super) async fn wait_for_accept(
        &self,
        call_id: i64,
        stream: &mut ferogram::UpdateStream,
    ) -> Result<(Vec<u8>, Vec<String>), TgCallsError> {
        loop {
            let upd = tokio::time::timeout(std::time::Duration::from_secs(90), stream.next_raw())
                .await
                .map_err(|_| {
                    TgCallsError::TransportParse("timed out waiting for remote to accept".into())
                })?
                .ok_or_else(|| {
                    TgCallsError::TransportParse(
                        "client disconnected while waiting for accept".into(),
                    )
                })?;

            let Some(PhoneUpdate::State(state)) = mtproto::phone_update(upd.inner) else {
                continue;
            };
            match state {
                PhoneCallState::Accepted { id, g_b, versions } if id == call_id => {
                    info!(
                        "p2p: remote accepted call {}, {} versions",
                        call_id,
                        versions.len()
                    );
                    return Ok((g_b, versions));
                }
                PhoneCallState::Discarded { id, reason } if id == call_id => {
                    warn!(
                        "p2p: call {} discarded while waiting for accept, reason: {:?}",
                        call_id, reason
                    );
                    return Err(TgCallsError::TransportParse(format!(
                        "call discarded: {:?}",
                        reason
                    )));
                }
                PhoneCallState::Discarded { id, .. } => {
                    debug!("p2p: ignoring stale Discarded for call {}", id);
                }
                other => {
                    debug!(
                        "p2p: unexpected PhoneCall update while waiting for accept: {:?}",
                        other
                    );
                }
            }
        }
    }

    pub(super) async fn wait_for_confirm(
        &self,
        call_id: i64,
        stream: &mut ferogram::UpdateStream,
    ) -> Result<Vec<RTCServer>, TgCallsError> {
        loop {
            let upd = tokio::time::timeout(std::time::Duration::from_secs(30), stream.next_raw())
                .await
                .map_err(|_| {
                    TgCallsError::TransportParse(
                        "timed out waiting for phoneCall after confirm".into(),
                    )
                })?
                .ok_or_else(|| {
                    TgCallsError::TransportParse(
                        "client disconnected while waiting for confirm".into(),
                    )
                })?;

            let Some(PhoneUpdate::State(state)) = mtproto::phone_update(upd.inner) else {
                continue;
            };
            match state {
                PhoneCallState::Ready { id, servers, .. } if id == call_id => {
                    info!(
                        "p2p: got phoneCall for {}, {} connections",
                        call_id,
                        servers.len()
                    );
                    return Ok(servers);
                }
                PhoneCallState::Discarded { id, reason } if id == call_id => {
                    warn!(
                        "p2p: call {} discarded after confirmCall, reason: {:?}",
                        call_id, reason
                    );
                    return Err(TgCallsError::TransportParse(format!(
                        "call discarded: {:?}",
                        reason
                    )));
                }
                PhoneCallState::Discarded { id, .. } => {
                    debug!("p2p: ignoring stale Discarded for call {}", id);
                }
                other => {
                    debug!(
                        "p2p: unexpected PhoneCall update while waiting for confirm: {:?}",
                        other
                    );
                }
            }
        }
    }
}
