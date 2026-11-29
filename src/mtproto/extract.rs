use crate::error::TgCallsError;
use ferogram::tl;

pub(super) fn extract_chain_blocks(
    updates: &tl::enums::Updates,
) -> Option<tl::types::UpdateGroupCallChainBlocks> {
    let list: &[tl::enums::Update] = match updates {
        tl::enums::Updates::Updates(u) => &u.updates,
        tl::enums::Updates::Combined(u) => &u.updates,
        _ => return None,
    };
    for upd in list {
        if let tl::enums::Update::GroupCallChainBlocks(cb) = upd {
            return Some(cb.clone());
        }
    }
    None
}

pub(super) fn extract_access_hash(chats: Vec<tl::enums::Chat>) -> Result<i64, TgCallsError> {
    for chat in chats {
        if let tl::enums::Chat::Channel(ch) = chat {
            return Ok(ch.access_hash.unwrap_or(0));
        }
    }
    Err(TgCallsError::NoActiveGroupCall)
}

pub(super) fn extract_transport_json(
    updates: tl::enums::Updates,
    presentation: bool,
) -> Option<String> {
    let list = match updates {
        tl::enums::Updates::Updates(u) => u.updates,
        tl::enums::Updates::Combined(u) => u.updates,
        _ => return None,
    };
    for upd in list {
        if let tl::enums::Update::GroupCallConnection(gc) = upd {
            if gc.presentation == presentation {
                let tl::enums::DataJson::DataJson(d) = gc.params;
                return Some(d.data);
            }
        }
    }
    None
}

pub(super) fn extract_created_call(
    updates: tl::enums::Updates,
) -> Option<(tl::enums::InputGroupCall, Option<String>)> {
    let list = match updates {
        tl::enums::Updates::Updates(u) => u.updates,
        tl::enums::Updates::Combined(u) => u.updates,
        _ => return None,
    };
    for upd in list {
        if let tl::enums::Update::GroupCall(u) = upd {
            if let tl::enums::GroupCall::GroupCall(gc) = u.call {
                let call = tl::enums::InputGroupCall::InputGroupCall(tl::types::InputGroupCall {
                    id: gc.id,
                    access_hash: gc.access_hash,
                });
                return Some((call, gc.invite_link));
            }
        }
    }
    None
}
