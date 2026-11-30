use super::*;
use crate::{error::TgCallsError, mtproto};
use ferogram::tl;
use ntgcalls::{MediaDescription, NTgCalls, StreamMode};
use tokio::sync::oneshot;
use tracing::{debug, info, warn};

pub(super) fn public_key_array(bytes: &[u8]) -> Result<[u8; 32], TgCallsError> {
    bytes.try_into().map_err(|_| {
        TgCallsError::TransportParse(format!(
            "conference public key was {} bytes, expected 32",
            bytes.len()
        ))
    })
}

pub(super) async fn invite_participant(
    client: &ferogram::Client,
    call: &tl::enums::InputGroupCall,
    user_id: i64,
    video: bool,
) -> Result<(), TgCallsError> {
    debug!("tgcalls: resolving access hash for {}", user_id);
    let access_hash = mtproto::get_user_access_hash(client, user_id).await?;
    debug!(
        "tgcalls: inviting {} (access_hash={}) into conference",
        user_id, access_hash
    );
    mtproto::invite_conference_call_participant(client, call.clone(), user_id, access_hash, video)
        .await?;
    info!("tgcalls: invited {} into conference", user_id);
    Ok(())
}

pub(super) struct StartCtx<'a> {
    pub(super) client: &'a ferogram::Client,
    pub(super) ntg_id: i64,
    pub(super) chat_id: i64,
    pub(super) connect_slot: &'a ConnectSlot,
}

pub(super) async fn start_conference(
    ctx: &StartCtx<'_>,
    ntg: &mut NTgCalls,
    target: ConferenceTarget,
    media: Option<MediaDescription>,
    video_stopped: bool,
) -> Result<(tl::enums::InputGroupCall, Option<String>), TgCallsError> {
    let client = ctx.client;
    let ntg_id = ctx.ntg_id;
    let chat_id = ctx.chat_id;
    let connect_slot = ctx.connect_slot;

    let last_block = match &target {
        ConferenceTarget::Join { last_block }
        | ConferenceTarget::JoinBySlug { last_block, .. }
        | ConferenceTarget::JoinByInviteMessage { last_block, .. } => last_block.clone(),
        ConferenceTarget::Create { .. } => None,
    };

    // init_conference throws ConnectionNotFound without a slot, so reserve one the p2p way first.
    ntg.create_p2p_call(ntg_id).await?;
    let my_id = mtproto::get_self_user_id(client).await?;
    let params = ntg
        .init_conference(ntg_id, my_id, last_block.as_deref())
        .await?;
    let public_key = public_key_array(&params.public_key)?;

    let (tx, rx) = oneshot::channel();
    *connect_slot.lock().unwrap() = Some(tx);

    let (call, transport_json, invite_link) = match target {
        ConferenceTarget::Create { invite } => {
            let (call, transport, invite_link) = mtproto::create_conference_call(
                client,
                &params.payload,
                video_stopped,
                params.block.clone(),
                public_key,
            )
            .await?;
            for user_id in invite {
                if let Err(e) = invite_participant(client, &call, user_id, !video_stopped).await {
                    warn!(
                        "tgcalls: failed to invite {} into conference: {}",
                        user_id, e
                    );
                }
            }
            (call, transport, invite_link)
        }
        ConferenceTarget::Join { .. } => {
            let call = mtproto::resolve_call(client, chat_id).await?;
            join_conference(
                client,
                ntg,
                ntg_id,
                call,
                &params,
                video_stopped,
                public_key,
            )
            .await?
        }
        ConferenceTarget::JoinBySlug { slug, .. } => {
            let call = tl::enums::InputGroupCall::Slug(tl::types::InputGroupCallSlug { slug });
            join_conference(
                client,
                ntg,
                ntg_id,
                call,
                &params,
                video_stopped,
                public_key,
            )
            .await?
        }
        ConferenceTarget::JoinByInviteMessage { msg_id, .. } => {
            let call =
                tl::enums::InputGroupCall::InviteMessage(tl::types::InputGroupCallInviteMessage {
                    msg_id,
                });
            join_conference(
                client,
                ntg,
                ntg_id,
                call,
                &params,
                video_stopped,
                public_key,
            )
            .await?
        }
    };

    ntg.connect(ntg_id, &transport_json, false).await?;
    rx.await.expect("connection callback never fired")?;

    if let Some(media) = &media {
        ntg.set_stream_sources(ntg_id, StreamMode::Capture, media)
            .await?;
    }

    Ok((call, invite_link))
}

pub(super) async fn join_conference(
    client: &ferogram::Client,
    ntg: &mut NTgCalls,
    ntg_id: i64,
    call: tl::enums::InputGroupCall,
    params: &ntgcalls::ConferenceJoinParams,
    video_stopped: bool,
    public_key: [u8; 32],
) -> Result<(tl::enums::InputGroupCall, String, Option<String>), TgCallsError> {
    let (transport, chain_blocks) = mtproto::join_conference_call(
        client,
        call.clone(),
        &params.payload,
        video_stopped,
        params.block.clone(),
        public_key,
    )
    .await?;
    if let Some(cb) = chain_blocks {
        let _ = ntg
            .apply_blocks(ntg_id, cb.sub_chain_id, cb.next_offset, &cb.blocks, false)
            .await;
    }
    Ok((call, transport, None))
}

pub(super) async fn rejoin_conference(
    ctx: &StartCtx<'_>,
    ntg: &mut NTgCalls,
    call: tl::enums::InputGroupCall,
    media: &MediaDescription,
    video_stopped: bool,
) -> Result<(), TgCallsError> {
    let last_block = mtproto::get_conference_chain_blocks(ctx.client, call.clone(), 0, -1, 1)
        .await?
        .and_then(|cb| cb.blocks.into_iter().next_back());
    let params = ntg
        .rejoin_conference(ctx.ntg_id, last_block.as_deref())
        .await?;
    let public_key = public_key_array(&params.public_key)?;

    let (tx, rx) = oneshot::channel();
    *ctx.connect_slot.lock().unwrap() = Some(tx);
    let (_, transport, _) = join_conference(
        ctx.client,
        ntg,
        ctx.ntg_id,
        call,
        &params,
        video_stopped,
        public_key,
    )
    .await?;
    ntg.connect(ctx.ntg_id, &transport, false).await?;
    rx.await.expect("connection callback never fired")?;
    // sources set before the transport is up are silently dropped, so this comes after connect.
    ntg.set_stream_sources(ctx.ntg_id, StreamMode::Capture, media)
        .await?;
    Ok(())
}
