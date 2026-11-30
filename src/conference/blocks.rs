use super::*;
use crate::mtproto::{self, peer_user_id, ChainBlocks};
use ntgcalls::{SsrcMapping, SubchainRequest};
use tracing::warn;

impl Actor {
    pub(super) async fn apply_blocks(&mut self, b: ChainBlocks) {
        if self.call_id() != Some(b.call_id) {
            return;
        }
        if let Err(e) = self
            .ntg
            .apply_blocks(self.ntg_id, b.sub_chain_id, b.next_offset, &b.blocks, false)
            .await
        {
            warn!("tgcalls: apply_blocks (pushed) failed: {}", e);
        }
    }

    pub(super) async fn outbound_block(&mut self, block: Vec<u8>) {
        if let Some(call) = &self.active_call {
            if let Err(e) =
                mtproto::send_conference_call_broadcast(&self.client, call.clone(), block).await
            {
                warn!("tgcalls: failed to broadcast outbound block: {}", e);
            }
        }
    }

    pub(super) async fn subchain_request(&mut self, req: SubchainRequest) {
        if let Some(call) = &self.active_call {
            match mtproto::get_conference_chain_blocks(
                &self.client,
                call.clone(),
                req.subchain,
                req.height,
                req.limit,
            )
            .await
            {
                Ok(Some(cb)) => {
                    if let Err(e) = self
                        .ntg
                        .apply_blocks(
                            self.ntg_id,
                            cb.sub_chain_id,
                            cb.next_offset,
                            &cb.blocks,
                            true,
                        )
                        .await
                    {
                        warn!("tgcalls: apply_blocks (short poll) failed: {}", e);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    warn!("tgcalls: getGroupCallChainBlocks failed: {}", e)
                }
            }
            if let Err(e) = self
                .ntg
                .finish_subchain_request(self.ntg_id, req.subchain)
                .await
            {
                warn!("tgcalls: finish_subchain_request failed: {}", e);
            }
        }
    }

    pub(super) async fn request_participants(&mut self) {
        if let Some(call) = &self.active_call {
            match mtproto::get_participants(&self.client, call.clone()).await {
                Ok(participants) => {
                    let mappings: Vec<SsrcMapping> = participants
                        .iter()
                        .filter_map(|p| {
                            peer_user_id(&p.peer).map(|user_id| SsrcMapping {
                                user_id,
                                ssrc: p.source,
                            })
                        })
                        .collect();
                    if let Err(e) = self
                        .ntg
                        .update_audio_ssrc_mappings(self.ntg_id, &mappings)
                        .await
                    {
                        warn!("tgcalls: update_audio_ssrc_mappings failed: {}", e);
                    }
                    (self.handler)(ConferenceEvent::ParticipantsChanged);
                }
                Err(e) => warn!("tgcalls: getGroupParticipants failed: {}", e),
            }
        }
    }
}
