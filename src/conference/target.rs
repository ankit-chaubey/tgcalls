use super::*;
use crate::{error::TgCallsError, mtproto};
use ferogram::tl;
use ferogram::Update;
use ntgcalls::MediaDescription;

/// What to do when starting a [`crate::ConferenceCall`].
pub enum ConferenceTarget {
    /// Start a brand new conference in this chat and ring everyone in
    /// `invite`. A failed invite (bad access hash, blocked you, whatever)
    /// is logged and skipped rather than failing the whole `start()` - the
    /// conference is still created and joinable even if nobody else picks
    /// up yet. Ring more people later with [`crate::ConferenceCall::invite`].
    Create { invite: Vec<i64> },
    /// Join (or rejoin - e.g. after a P2P->conference migration) an
    /// existing conference already linked to this chat. `None` for a fresh
    /// join with no chain history yet; `Some(last_block)` to resume from
    /// where you left off (get one via
    /// `mtproto::get_conference_chain_blocks` with
    /// `sub_chain_id: 0, offset: -1, limit: 1`).
    ///
    /// This resolves the conference via `chat_id` - correct when you're
    /// already in the chat the conference is linked to. If you only have a
    /// shared link or were invited by message, use [`Self::JoinBySlug`] /
    /// [`Self::JoinByInviteMessage`] instead; per Telegram's own docs those
    /// are the correct paths for those two cases, not chat_id resolution.
    Join { last_block: Option<Vec<u8>> },
    /// Join using a conference deep link (`t.me/call/<slug>` /
    /// `tg://call?slug=<slug>`) - parse one with
    /// [`crate::parse_conference_link`]. Doesn't require being
    /// a member of any particular chat; the slug alone identifies the
    /// conference.
    JoinBySlug {
        slug: String,
        last_block: Option<Vec<u8>>,
    },
    /// Join using the message ID of a `messageActionConferenceCall` you
    /// were invited with - see [`ConferenceInvite`] /
    /// [`incoming_conference_call`]. This is the correct way to join an
    /// explicit invite (`phone.inviteConferenceCallParticipant`), per
    /// Telegram's docs - not chat_id resolution.
    JoinByInviteMessage {
        msg_id: i32,
        last_block: Option<Vec<u8>>,
    },
}

/// Reacts to a P2P call being upgraded to a conference mid-call
/// (`PhoneCallDiscardReasonMigrateConferenceCall`) by resolving the new
/// conference and joining it with whatever chain history is already
/// available. Returns `Ok(false)` for every other discard reason (or
/// `None`), so it's safe to call unconditionally from wherever you already
/// handle [`crate::P2PEvent::Discarded`] - no need to pattern-match the
/// reason yourself first:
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
///
/// `chat_id` is the private chat the P2P call was running in - per
/// ferogram's convention that's the same as the other user's id.
///
/// Resolving the conference (`mtproto::resolve_call`) relies on
/// Telegram having already linked the new group call to the chat by the
/// time this runs - it's not special-cased through the migration slug,
/// just the normal chat-linked-call lookup every other conference join
/// uses.
pub async fn migrate_from_p2p(
    client: &ferogram::Client,
    conferences: &ConferenceCalls,
    chat_id: i64,
    reason: &Option<tl::enums::PhoneCallDiscardReason>,
    media: Option<MediaDescription>,
) -> Result<bool, TgCallsError> {
    let Some(tl::enums::PhoneCallDiscardReason::MigrateConferenceCall(_)) = reason else {
        return Ok(false);
    };

    let call = mtproto::resolve_call(client, chat_id).await?;
    let last_block = mtproto::get_conference_chain_blocks(client, call, 0, -1, 1)
        .await?
        .and_then(|cb| cb.blocks.into_iter().next_back());

    conferences.join(chat_id, last_block, media).await?;
    Ok(true)
}

/// A conference call announced in a chat's message history. Telegram
/// signals a conference starting the same way it signals a classic call
/// starting - a `MessageActionConferenceCall` system message, not a
/// call-specific update - so this has nothing to do with `ConferenceCall`
/// or `ConferenceCalls` directly; it's just message parsing.
#[derive(Debug, Clone)]
pub struct ConferenceInvite {
    pub chat_id: i64,
    pub call_id: i64,
    /// The invite message's own ID - this is what actually identifies the
    /// conference for joining purposes (`InputGroupCallInviteMessage`),
    /// not `chat_id`. See [`Self::target`].
    pub msg_id: i32,
    pub video: bool,
    /// `true` if this message is reporting a call that was already missed -
    /// nothing left to join.
    pub missed: bool,
    /// `true` if the conference was still ongoing as of this message. Note
    /// this only reflects the moment the message was sent - it can still
    /// have ended by the time you act on it; a failed `join()` afterward is
    /// the real answer to "is it still going".
    pub active: bool,
}

impl ConferenceInvite {
    /// Shorthand for "there's actually something to join right now" -
    /// `active && !missed`.
    pub fn should_join(&self) -> bool {
        self.active && !self.missed
    }

    /// The correct [`ConferenceTarget`] to join this specific invite with -
    /// by invite message id, not `chat_id`, per
    /// <https://core.telegram.org/api/end-to-end/group-calls>.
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
/// whether to join - that's up to your app.
///
/// ```rust,no_run
/// # use tgcalls::{incoming_conference_call, ConferenceCalls};
/// # async fn example(update: ferogram::Update, conferences: ConferenceCalls) {
/// if let Some(invite) = incoming_conference_call(&update) {
///     if invite.should_join() {
///         // Join by invite message id, not chat_id - see `ConferenceInvite::target`.
///         let _ = conferences.start(invite.chat_id, invite.target(None), None).await;
///     }
/// }
/// # }
/// ```
pub fn incoming_conference_call(update: &Update) -> Option<ConferenceInvite> {
    let Update::NewMessage(msg) = update else {
        return None;
    };
    let tl::enums::Message::Service(svc) = &msg.raw else {
        return None;
    };
    let tl::enums::MessageAction::ConferenceCall(action) = &svc.action else {
        return None;
    };
    Some(ConferenceInvite {
        chat_id: msg.chat_id(),
        call_id: action.call_id,
        msg_id: svc.id,
        video: action.video,
        missed: action.missed,
        active: action.active,
    })
}
