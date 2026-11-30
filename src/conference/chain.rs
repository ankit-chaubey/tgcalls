use crate::mtproto::peer_user_id;
use crate::{error::TgCallsError, mtproto};
use ferogram::tl;
use ntgcalls::NTgCalls;
use std::collections::HashSet;

pub(super) async fn remove_participants(
    client: &ferogram::Client,
    ntg: &mut NTgCalls,
    ntg_id: i64,
    call: &tl::enums::InputGroupCall,
    user_ids: Vec<i64>,
    only_left: bool,
) -> Result<(), TgCallsError> {
    let block = ntg.create_remove_block(ntg_id, &user_ids).await?;
    mtproto::delete_conference_participants(client, call.clone(), user_ids, block, only_left).await
}

pub(super) async fn remove_stale(
    client: &ferogram::Client,
    ntg: &mut NTgCalls,
    ntg_id: i64,
    call: &tl::enums::InputGroupCall,
    holders: &[i64],
) -> Result<Vec<i64>, TgCallsError> {
    if holders.is_empty() {
        return Ok(Vec::new());
    }
    let me = mtproto::get_self_user_id(client).await?;
    let present: HashSet<i64> = mtproto::get_participants(client, call.clone())
        .await?
        .iter()
        .filter_map(|p| peer_user_id(&p.peer))
        .chain([me])
        .collect();
    let stale: Vec<i64> = holders
        .iter()
        .copied()
        .filter(|id| !present.contains(id))
        .collect();
    if !stale.is_empty() {
        remove_participants(client, ntg, ntg_id, call, stale.clone(), true).await?;
    }
    Ok(stale)
}
