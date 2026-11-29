mod controls;
mod events;
mod signaling;
mod streams;
mod util;

use ntgcalls::{
    AudioDescription, CallType, ConnectionInfo, ConnectionMode, ConnectionState, DhConfig,
    MediaDescription, MediaState, NTgCalls, RTCServer, StreamMode, VideoDescription,
};

use crate::error::TgCallsError;
use crate::group::no_media;
use crate::mtproto;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

pub use events::*;
use util::*;

pub struct P2PCall {
    client: ferogram::Client,
    user_id: i64,
    ntg: NTgCalls,
    state: P2PCallState,
    call_id: Option<i64>,
    call_access_hash: Option<i64>,
    /// Current capture sources. ntgcalls replaces the whole set on every
    /// `set_stream_sources`, so single-source changes start from this.
    media: std::sync::Mutex<MediaDescription>,
    /// Held across a whole read-modify-write of `media`, so two concurrent
    /// single-source changes (say `set_video` and `set_audio` from
    /// different tasks) can't each start from the same snapshot and have
    /// one overwrite the other.
    media_gate: tokio::sync::Mutex<()>,
}

impl P2PCall {
    pub fn new(client: ferogram::Client, user_id: i64) -> Self {
        Self {
            client,
            user_id,
            ntg: NTgCalls::new(),
            state: P2PCallState::Idle,
            call_id: None,
            call_access_hash: None,
            media: std::sync::Mutex::new(no_media()),
            media_gate: tokio::sync::Mutex::new(()),
        }
    }

    /// Outgoing call: ring the user, do DH exchange, connect, then set media.
    pub async fn request(
        &mut self,
        video: bool,
        stream: &mut ferogram::UpdateStream,
    ) -> Result<(Vec<RTCServer>, Vec<String>), TgCallsError> {
        if self.state != P2PCallState::Idle {
            return Err(TgCallsError::P2PAlreadyActive);
        }
        self.state = P2PCallState::Requesting;

        let dh = mtproto::get_dh_config(&self.client).await?;
        let dh_config = DhConfig {
            g: dh.g,
            p: dh.p.clone(),
            random: dh.random.clone(),
        };

        self.ntg.create_p2p_call(self.user_id).await?;

        let g_a_hash_bytes = self
            .ntg
            .init_exchange(self.user_id, &dh_config, None)
            .await?;
        debug!(
            "p2p: init_exchange done, g_a_hash {} bytes",
            g_a_hash_bytes.len()
        );

        let access_hash = mtproto::get_user_access_hash(&self.client, self.user_id).await?;

        let result = mtproto::request_call(
            &self.client,
            self.user_id,
            access_hash,
            video,
            rand_i32(),
            g_a_hash_bytes,
        )
        .await?;

        let ferogram::tl::enums::phone::PhoneCall::PhoneCall(phone_call) = result;

        let (call_id, call_access_hash) = match phone_call.phone_call {
            ferogram::tl::enums::PhoneCall::Waiting(w) => (w.id, w.access_hash),
            ferogram::tl::enums::PhoneCall::Requested(r) => (r.id, r.access_hash),
            other => {
                return Err(TgCallsError::TransportParse(format!(
                    "unexpected PhoneCall state after requestCall: {:?}",
                    other
                )))
            }
        };

        self.call_id = Some(call_id);
        self.call_access_hash = Some(call_access_hash);
        info!("p2p: call {} requested to user {}", call_id, self.user_id);

        let (g_b, versions) = self.wait_for_accept(call_id, stream).await?;

        let auth = self.ntg.exchange_keys(self.user_id, &g_b, 0).await?;
        debug!(
            "p2p: exchange_keys done, fingerprint={}",
            auth.key_fingerprint
        );

        let confirm_result = mtproto::confirm_call(
            &self.client,
            call_id,
            call_access_hash,
            auth.g_a_or_b,
            auth.key_fingerprint,
        )
        .await?;

        let servers = match confirm_result {
            ferogram::tl::enums::phone::PhoneCall::PhoneCall(pc) => match pc.phone_call {
                ferogram::tl::enums::PhoneCall::PhoneCall(c) => {
                    info!(
                        "p2p: confirmCall returned phoneCall with {} connections",
                        c.connections.len()
                    );
                    connections_to_rtc(&c.connections)
                }
                other => {
                    warn!(
                        "p2p: confirmCall returned unexpected PhoneCall state: {:?}",
                        other
                    );
                    self.wait_for_confirm(call_id, stream).await?
                }
            },
        };

        info!("p2p: call confirmed with user {}", self.user_id);
        self.state = P2PCallState::Exchanging;
        Ok((servers, versions))
    }

    /// Incoming call: accept it, do DH exchange, return servers for connect().
    pub async fn accept(
        &mut self,
        call: ferogram::tl::types::PhoneCallRequested,
    ) -> Result<(Vec<RTCServer>, Vec<String>), TgCallsError> {
        if self.state != P2PCallState::Idle {
            return Err(TgCallsError::P2PAlreadyActive);
        }

        let dh = mtproto::get_dh_config(&self.client).await?;
        let dh_config = DhConfig {
            g: dh.g,
            p: dh.p.clone(),
            random: dh.random.clone(),
        };

        self.ntg.create_p2p_call(self.user_id).await?;
        let g_b = self
            .ntg
            .init_exchange(self.user_id, &dh_config, Some(&call.g_a_hash))
            .await?;
        debug!("p2p: accept init_exchange done, g_b {} bytes", g_b.len());

        mtproto::received_call(&self.client, call.id, call.access_hash).await?;
        let result = mtproto::accept_call(&self.client, call.id, call.access_hash, g_b).await?;

        self.call_id = Some(call.id);
        self.call_access_hash = Some(call.access_hash);

        let ferogram::tl::enums::phone::PhoneCall::PhoneCall(phone_call) = result;

        let (servers, versions) = match phone_call.phone_call {
            ferogram::tl::enums::PhoneCall::Accepted(a) => {
                let s = extract_versions(&a.protocol);
                (vec![], s)
            }
            ferogram::tl::enums::PhoneCall::PhoneCall(c) => {
                let auth = self
                    .ntg
                    .exchange_keys(self.user_id, &c.g_a_or_b, c.key_fingerprint)
                    .await?;
                debug!(
                    "p2p: accept exchange_keys done, fingerprint={}",
                    auth.key_fingerprint
                );
                let servers = connections_to_rtc(&c.connections);
                let versions = extract_versions(&c.protocol);
                (servers, versions)
            }
            other => {
                return Err(TgCallsError::TransportParse(format!(
                    "unexpected PhoneCall state after acceptCall: {:?}",
                    other
                )))
            }
        };

        self.state = P2PCallState::Exchanging;
        info!("p2p: accepted call {} from user {}", call.id, self.user_id);
        Ok((servers, versions))
    }

    /// Connect to STUN/TURN servers and wire up signaling callbacks.
    ///
    /// Returns (sig_out_rx, conn_rx) channels for the signaling pump.
    /// `sig_out_rx`: outgoing signaling bytes ntgcalls wants sent to Telegram.
    /// `conn_rx`:    connection state: `true` = ICE+DTLS connected, `false` = failed.
    pub async fn connect(
        &mut self,
        servers: &[RTCServer],
        versions: &[String],
        p2p_allowed: bool,
    ) -> Result<(mpsc::Receiver<Vec<u8>>, mpsc::Receiver<bool>), TgCallsError> {
        let (sig_out_tx, sig_out_rx) = mpsc::channel::<Vec<u8>>(64);
        let (conn_tx, conn_rx) = mpsc::channel::<bool>(8);

        self.ntg.on_signaling_data(move |_user_id, data: Vec<u8>| {
            if sig_out_tx.try_send(data).is_err() {
                tracing::error!("try_send returned error")
            }
        });

        self.ntg
            .on_connection_change(move |_user_id, info: ConnectionInfo| match info.state {
                ConnectionState::Connected => {
                    let _ = conn_tx.try_send(true);
                }
                ConnectionState::Failed | ConnectionState::Timeout | ConnectionState::Closed => {
                    let _ = conn_tx.try_send(false);
                }
                ConnectionState::Connecting => {}
            });

        // custom_parameters: unused for now.
        self.ntg
            .connect_p2p(self.user_id, servers, versions, p2p_allowed, None)
            .await?;
        self.state = P2PCallState::Connecting;
        debug!("p2p: connect_p2p called with {} servers", servers.len());

        Ok((sig_out_rx, conn_rx))
    }

    /// Hang up and discard the call.
    pub async fn end(&mut self) {
        if self.state == P2PCallState::Ended || self.state == P2PCallState::Idle {
            return;
        }
        if let Err(e) = self.ntg.stop(self.user_id).await {
            warn!("p2p: stop error (ignored): {}", e);
        }
        if let (Some(id), Some(hash)) = (self.call_id, self.call_access_hash) {
            if let Err(e) =
                mtproto::discard_call(&self.client, mtproto::input_phone_call(id, hash), 0, false)
                    .await
            {
                warn!("p2p: discard_call error (ignored): {}", e);
            }
        }
        self.state = P2PCallState::Ended;
        *self.media.lock().unwrap() = no_media();
        info!("p2p: ended call with user {}", self.user_id);
    }

    pub fn state(&self) -> P2PCallState {
        self.state
    }

    pub fn call_id(&self) -> Option<i64> {
        self.call_id
    }

    pub fn call_peer(&self) -> Option<ferogram::tl::enums::InputPhoneCall> {
        let call_id = self.call_id?;
        let call_access_hash = self.call_access_hash?;
        Some(mtproto::input_phone_call(call_id, call_access_hash))
    }
}
impl Drop for P2PCall {
    fn drop(&mut self) {
        if self.state != P2PCallState::Idle && self.state != P2PCallState::Ended {
            warn!("p2p: P2PCall dropped without calling end()");
            let ntg = std::mem::take(&mut self.ntg);
            let user_id = self.user_id;
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let handle2 = handle.clone();
                handle.spawn_blocking(move || {
                    handle2.block_on(async move {
                        let _ = ntg.stop(user_id).await;
                    });
                });
            }
        }
    }
}
