use super::*;
use crate::{error::TgCallsError, mtproto};
use ferogram::tl;
use ferogram::Update;
use ntgcalls::MediaDescription;

/// What to do when starting a [`crate::ConferenceCall`].
pub enum ConferenceTarget {
    /// Start a brand new conference in this chat and ring everyone in `invite`.
    Create { invite: Vec<i64> },
    /// Join the chat's conference, or rejoin it with the last block you saw.
    Join { last_block: Option<Vec<u8>> },
    /// Join using a conference deep link (`t.me/call/<slug>` / `tg://call?slug=<slug>`), parse one with [`crate::parse_conference_link`].
    JoinBySlug {
        slug: String,
        last_block: Option<Vec<u8>>,
    },
    /// Join using the message ID of a `messageActionConferenceCall` you were invited with, see [`ConferenceInvite`] / [`incoming_conference_call`].
    JoinByInviteMessage {
        msg_id: i32,
        last_block: Option<Vec<u8>>,
    },
}

/// Joins the conference a P2P call was upgraded to. Returns `Ok(false)` for any other
/// discard reason, so it is safe to call from every [`crate::P2PEvent::Discarded`] handler.
///
/// ```rust,no_run
/// # use tgcalls::{ConferenceCalls, P2PEvent};
/// # async fn example(
/// #     client: ferogram::Client, conferences: ConferenceCalls, chat_id: i64,
/// #     event: P2PEvent,
/// # ) -> Result<(), tgcalls::TgCallsError> {
/// let P2PEvent::Discarded(reason) = event;
/// if tgcalls::migrate_from_p2p(&client, &conferences, chat_id, &reason, None).await? {
///     println!("call upgraded to a conference, rejoined as one");
/// }
/// # Ok(())
/// # }
/// ```
pub async fn migrate_from_p2p(
    client: &ferogram::Client,
    conferences: &ConferenceCalls,
    chat_id: i64,
    reason: &Option<tl::enums::PhoneCallDiscardReason>,
    media: Option<MediaDescription>,
) -> Result<bool, TgCallsError> {
    if !mtproto::is_conference_migration(reason) {
        return Ok(false);
    }

    let call = mtproto::resolve_call(client, chat_id).await?;
    let last_block = mtproto::get_conference_chain_blocks(client, call, 0, -1, 1)
        .await?
        .and_then(|cb| cb.blocks.into_iter().next_back());

    conferences.join(chat_id, last_block, media).await?;
    Ok(true)
}

/// A conference call announced in a chat's message history.
#[derive(Debug, Clone)]
pub struct ConferenceInvite {
    pub chat_id: i64,
    pub call_id: i64,
    /// The invite message's own ID, this is what actually identifies the conference for joining purposes (`InputGroupCallInviteMessage`), not `chat_id`.
    pub msg_id: i32,
    pub video: bool,
    /// `true` if this message is reporting a call that was already missed, nothing left to join.
    pub missed: bool,
    /// `true` if the conference was still ongoing as of this message.
    pub active: bool,
}

impl ConferenceInvite {
    /// Shorthand for "there's actually something to join right now", `active && !missed`.
    pub fn should_join(&self) -> bool {
        self.active && !self.missed
    }

    /// The correct [`ConferenceTarget`] to join this specific invite with, by invite message id, not `chat_id`, per <https://core.telegram.org/api/end-to-end/group-calls>.
    pub fn target(&self, last_block: Option<Vec<u8>>) -> ConferenceTarget {
        ConferenceTarget::JoinByInviteMessage {
            msg_id: self.msg_id,
            last_block,
        }
    }
}

/// Extracts a [`ConferenceInvite`] from an update, if it's a
/// `MessageActionConferenceCall` system message. Returns `None` for every
/// other update, so it's safe to call unconditionally on your update
/// stream alongside your other per-update checks. Nothing here decides
/// whether to join, that's up to your app.
///
/// ```rust,no_run
/// # use tgcalls::{incoming_conference_call, ConferenceCalls};
/// # async fn example(update: ferogram::Update, conferences: ConferenceCalls) {
/// if let Some(invite) = incoming_conference_call(&update) {
///     if invite.should_join() {
///         let _ = conferences.start(invite.chat_id, invite.target(None), None).await;
///     }
/// }
/// # }
/// ```
pub fn incoming_conference_call(update: &Update) -> Option<ConferenceInvite> {
    let m = mtproto::conference_message(update)?;
    Some(ConferenceInvite {
        chat_id: m.chat_id,
        call_id: m.call_id,
        msg_id: m.msg_id,
        video: m.video,
        missed: m.missed,
        active: m.active,
    })
}
