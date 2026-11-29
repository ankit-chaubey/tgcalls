use crate::error::TgCallsError;
use ferogram::{tl, Client};
use std::time::{SystemTime, UNIX_EPOCH};

use super::extract::*;

/// Starts a brand new E2E conference call. Returns the call handle, the
/// join transport JSON, and the conference's invite link
/// (`t.me/call/<slug>`) if the server sent one back - `groupCall.invite_link`
/// comes for free with creation, no separate `exportGroupCallInvite` call
/// needed for conferences (unlike classic video chats/livestreams, where
/// that's the only way to get a link).
pub async fn create_conference_call(
    client: &Client,
    payload: &str,
    video_stopped: bool,
    block: Vec<u8>,
    public_key: [u8; 32],
) -> Result<(tl::enums::InputGroupCall, String, Option<String>), TgCallsError> {
    let random_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as i32)
        .unwrap_or(0);

    let updates = client
        .invoke(&tl::functions::phone::CreateConferenceCall {
            muted: false,
            video_stopped,
            join: true,
            random_id,
            public_key: Some(public_key),
            block: Some(block),
            params: Some(tl::enums::DataJson::DataJson(tl::types::DataJson {
                data: payload.to_string(),
            })),
        })
        .await?;

    let (call, invite_link) = extract_created_call(updates.clone()).ok_or_else(|| {
        TgCallsError::TransportParse("no GroupCall in createConferenceCall response".into())
    })?;
    let transport = extract_transport_json(updates, false).ok_or_else(|| {
        TgCallsError::TransportParse(
            "no GroupCallConnection in createConferenceCall response".into(),
        )
    })?;
    Ok((call, transport, invite_link))
}

/// Rings `user_id` into an already-created conference (the "invite" step -
/// without this the conference exists but nobody else is being called).
pub async fn invite_conference_call_participant(
    client: &Client,
    call: tl::enums::InputGroupCall,
    user_id: i64,
    access_hash: i64,
    video: bool,
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::InviteConferenceCallParticipant {
            video,
            call,
            user_id: tl::enums::InputUser::InputUser(tl::types::InputUser {
                user_id,
                access_hash,
            }),
        })
        .await?;
    Ok(())
}

/// Joins (or rejoins - e.g. after a P2P->conference migration) an existing
/// conference given the block/public_key from `init_conference`. Returns
/// the transport JSON plus any chain blocks Telegram piggy-backed on the
/// join response itself (common when you're behind on the chain).
pub async fn join_conference_call(
    client: &Client,
    call: tl::enums::InputGroupCall,
    payload: &str,
    video_stopped: bool,
    block: Vec<u8>,
    public_key: [u8; 32],
) -> Result<(String, Option<tl::types::UpdateGroupCallChainBlocks>), TgCallsError> {
    let updates = client
        .invoke(&tl::functions::phone::JoinGroupCall {
            muted: false,
            video_stopped,
            call,
            join_as: tl::enums::InputPeer::PeerSelf,
            invite_hash: None,
            public_key: Some(public_key),
            block: Some(block),
            params: tl::enums::DataJson::DataJson(tl::types::DataJson {
                data: payload.to_string(),
            }),
        })
        .await?;

    let chain_blocks = extract_chain_blocks(&updates);
    let transport = extract_transport_json(updates, false).ok_or_else(|| {
        TgCallsError::TransportParse(
            "no GroupCallConnection in joinGroupCall(conference) response".into(),
        )
    })?;
    Ok((transport, chain_blocks))
}

/// Relays a block you produced (`NTgCalls::on_outbound_block`) to every
/// other participant via the server.
pub async fn send_conference_call_broadcast(
    client: &Client,
    call: tl::enums::InputGroupCall,
    block: Vec<u8>,
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::SendConferenceCallBroadcast { call, block })
        .await?;
    Ok(())
}

/// Fetches a range of blocks for one subchain - used both to answer
/// `NTgCalls::on_subchain_request` (catching up after a short poll) and to
/// fetch just the last block for a P2P->conference migration
/// (`sub_chain_id: 0, offset: -1, limit: 1`).
pub async fn get_conference_chain_blocks(
    client: &Client,
    call: tl::enums::InputGroupCall,
    sub_chain_id: i32,
    offset: i32,
    limit: i32,
) -> Result<Option<tl::types::UpdateGroupCallChainBlocks>, TgCallsError> {
    let updates = client
        .invoke(&tl::functions::phone::GetGroupCallChainBlocks {
            call,
            sub_chain_id,
            offset,
            limit,
        })
        .await?;
    Ok(extract_chain_blocks(&updates))
}

/// Removes `user_ids` from a conference with a `block` made by
/// `NTgCalls::create_remove_block`. `only_left` limits it to participants
/// that already left; otherwise it kicks them.
pub async fn delete_conference_participants(
    client: &Client,
    call: tl::enums::InputGroupCall,
    user_ids: Vec<i64>,
    block: Vec<u8>,
    only_left: bool,
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::DeleteConferenceCallParticipants {
            only_left,
            kick: !only_left,
            call,
            ids: user_ids,
            block,
        })
        .await?;
    Ok(())
}
