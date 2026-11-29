use super::*;
use crate::{error::TgCallsError, mtproto};
use ferogram::tl;
use tracing::warn;

impl Actor {
    pub(super) async fn send_message(&mut self, data: Vec<u8>, reply: Reply<()>) {
        let result = match (&self.active_call, self.state == ConferenceState::Joined) {
            (Some(call), true) => {
                async {
                    let encrypted = self.ntg.encrypt_message(self.ntg_id, &data).await?;
                    mtproto::send_encrypted_message(&self.client, call.clone(), encrypted).await
                }
                .await
            }
            _ => Err(TgCallsError::NotJoined),
        };
        let _ = reply.send(result);
    }

    pub(super) async fn incoming_message(
        &mut self,
        call: tl::enums::InputGroupCall,
        from_user_id: i64,
        encrypted: Vec<u8>,
    ) {
        let matches = match (&self.active_call, &call) {
            (
                Some(tl::enums::InputGroupCall::InputGroupCall(a)),
                tl::enums::InputGroupCall::InputGroupCall(b),
            ) => a.id == b.id,
            _ => false,
        };
        if matches {
            match self
                .ntg
                .decrypt_message(self.ntg_id, from_user_id, &encrypted)
                .await
            {
                Ok(data) => (self.handler)(ConferenceEvent::Message { from_user_id, data }),
                Err(e) => warn!("tgcalls: decrypt_message failed: {}", e),
            }
        }
    }

    pub(super) async fn set_volume(&mut self, user_id: i64, volume: i32, reply: Reply<()>) {
        let result = match (&self.active_call, self.state == ConferenceState::Joined) {
            (Some(call), true) => {
                async {
                    let access_hash = mtproto::get_user_access_hash(&self.client, user_id).await?;
                    mtproto::set_volume(&self.client, call.clone(), user_id, access_hash, volume)
                        .await
                }
                .await
            }
            _ => Err(TgCallsError::NotJoined),
        };
        let _ = reply.send(result);
    }

    pub(super) async fn participants(
        &mut self,
        reply: Reply<Vec<tl::types::GroupCallParticipant>>,
    ) {
        let result = match (&self.active_call, self.state == ConferenceState::Joined) {
            (Some(call), true) => mtproto::get_participants(&self.client, call.clone()).await,
            _ => Err(TgCallsError::NotJoined),
        };
        let _ = reply.send(result);
    }
}
