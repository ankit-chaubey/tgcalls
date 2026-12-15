use ferogram::{tl, Update};
use ntgcalls::RTCServer;

#[derive(Clone)]
pub(crate) struct ParticipantsUpdate {
    pub call_id: i64,
    pub participants: Vec<tl::enums::GroupCallParticipant>,
}

#[derive(Clone)]
pub(crate) struct CallMessage {
    pub call_id: i64,
    pub id: i32,
    pub from_user_id: Option<i64>,
    pub date: i32,
    pub text: String,
    pub from_admin: bool,
}

#[derive(Clone)]
pub(crate) struct ChainBlocks {
    pub call_id: i64,
    pub sub_chain_id: i32,
    pub blocks: Vec<Vec<u8>>,
    pub next_offset: i32,
}

#[derive(Clone)]
pub(crate) struct EncryptedMessage {
    pub call_id: i64,
    pub from_user_id: i64,
    pub encrypted: Vec<u8>,
}

#[derive(Clone)]
pub(crate) enum GroupCallUpdate {
    Participants(ParticipantsUpdate),
    Message(CallMessage),
    Ended(i64),
    ChainBlocks(ChainBlocks),
    Encrypted(EncryptedMessage),
}

pub(crate) fn call_id(call: &tl::enums::InputGroupCall) -> Option<i64> {
    match call {
        tl::enums::InputGroupCall::InputGroupCall(c) => Some(c.id),
        _ => None,
    }
}

pub(crate) fn peer_user_id(peer: &tl::enums::Peer) -> Option<i64> {
    match peer {
        tl::enums::Peer::User(u) => Some(u.user_id),
        _ => None,
    }
}

pub(crate) fn participants_update(
    u: &tl::types::UpdateGroupCallParticipants,
) -> Option<ParticipantsUpdate> {
    Some(ParticipantsUpdate {
        call_id: call_id(&u.call)?,
        participants: u.participants.clone(),
    })
}

pub(crate) fn call_message(u: &tl::types::UpdateGroupCallMessage) -> Option<CallMessage> {
    let tl::enums::GroupCallMessage::GroupCallMessage(m) = &u.message;
    let tl::enums::TextWithEntities::TextWithEntities(t) = &m.message;
    Some(CallMessage {
        call_id: call_id(&u.call)?,
        id: m.id,
        from_user_id: peer_user_id(&m.from_id),
        date: m.date,
        text: t.text.clone(),
        from_admin: m.from_admin,
    })
}

pub(crate) fn chain_blocks(u: &tl::types::UpdateGroupCallChainBlocks) -> Option<ChainBlocks> {
    Some(ChainBlocks {
        call_id: call_id(&u.call)?,
        sub_chain_id: u.sub_chain_id,
        blocks: u.blocks.clone(),
        next_offset: u.next_offset,
    })
}

pub(crate) fn encrypted_message(
    u: &tl::types::UpdateGroupCallEncryptedMessage,
) -> Option<EncryptedMessage> {
    Some(EncryptedMessage {
        call_id: call_id(&u.call)?,
        from_user_id: peer_user_id(&u.from_id)?,
        encrypted: u.encrypted_message.clone(),
    })
}

pub(crate) fn group_call_update(update: &Update) -> Option<GroupCallUpdate> {
    let Update::Raw(raw) = update else {
        return None;
    };
    match &raw.inner {
        tl::enums::Update::GroupCallParticipants(u) => {
            participants_update(u).map(GroupCallUpdate::Participants)
        }
        tl::enums::Update::GroupCallMessage(u) => call_message(u).map(GroupCallUpdate::Message),
        tl::enums::Update::GroupCall(u) => match &u.call {
            tl::enums::GroupCall::Discarded(d) => Some(GroupCallUpdate::Ended(d.id)),
            _ => None,
        },
        tl::enums::Update::GroupCallChainBlocks(u) => {
            chain_blocks(u).map(GroupCallUpdate::ChainBlocks)
        }
        tl::enums::Update::GroupCallEncryptedMessage(u) => {
            encrypted_message(u).map(GroupCallUpdate::Encrypted)
        }
        _ => None,
    }
}

#[derive(Debug)]
pub(crate) enum PhoneCallState {
    Waiting {
        id: i64,
        access_hash: i64,
    },
    Requested {
        id: i64,
        access_hash: i64,
    },
    Accepted {
        id: i64,
        g_b: Vec<u8>,
        versions: Vec<String>,
    },
    Ready {
        id: i64,
        g_a_or_b: Vec<u8>,
        key_fingerprint: i64,
        servers: Vec<RTCServer>,
        versions: Vec<String>,
    },
    Discarded {
        id: i64,
        reason: Option<tl::enums::PhoneCallDiscardReason>,
    },
    #[allow(dead_code)]
    Other(String),
}

pub(crate) enum PhoneUpdate {
    Signaling { call_id: i64, data: Vec<u8> },
    State(PhoneCallState),
}

fn versions(protocol: &tl::enums::PhoneCallProtocol) -> Vec<String> {
    match protocol {
        tl::enums::PhoneCallProtocol::PhoneCallProtocol(p) => p.library_versions.clone(),
    }
}

fn rtc_servers(connections: &[tl::enums::PhoneConnection]) -> Vec<RTCServer> {
    connections
        .iter()
        .map(|c| match c {
            tl::enums::PhoneConnection::Webrtc(w) => RTCServer {
                id: w.id as u64,
                ipv4: w.ip.clone(),
                ipv6: if w.ipv6.is_empty() {
                    w.ip.clone()
                } else {
                    w.ipv6.clone()
                },
                username: Some(w.username.clone()),
                password: Some(w.password.clone()),
                port: w.port as u16,
                turn: w.turn,
                stun: w.stun,
                tcp: false,
                peer_tag: None,
            },
            tl::enums::PhoneConnection::PhoneConnection(c) => RTCServer {
                id: c.id as u64,
                ipv4: c.ip.clone(),
                ipv6: if c.ipv6.is_empty() {
                    c.ip.clone()
                } else {
                    c.ipv6.clone()
                },
                username: None,
                password: None,
                port: c.port as u16,
                turn: false,
                stun: false,
                tcp: c.tcp,
                peer_tag: Some(c.peer_tag.clone()),
            },
        })
        .collect()
}

pub(crate) fn phone_call_state(call: tl::enums::PhoneCall) -> PhoneCallState {
    match call {
        tl::enums::PhoneCall::Waiting(w) => PhoneCallState::Waiting {
            id: w.id,
            access_hash: w.access_hash,
        },
        tl::enums::PhoneCall::Requested(r) => PhoneCallState::Requested {
            id: r.id,
            access_hash: r.access_hash,
        },
        tl::enums::PhoneCall::Accepted(a) => PhoneCallState::Accepted {
            id: a.id,
            versions: versions(&a.protocol),
            g_b: a.g_b,
        },
        tl::enums::PhoneCall::PhoneCall(c) => PhoneCallState::Ready {
            id: c.id,
            servers: rtc_servers(&c.connections),
            versions: versions(&c.protocol),
            g_a_or_b: c.g_a_or_b,
            key_fingerprint: c.key_fingerprint,
        },
        tl::enums::PhoneCall::Discarded(d) => PhoneCallState::Discarded {
            id: d.id,
            reason: d.reason,
        },
        other => PhoneCallState::Other(format!("{:?}", other)),
    }
}

pub(crate) fn phone_call_reply(reply: tl::enums::phone::PhoneCall) -> PhoneCallState {
    let tl::enums::phone::PhoneCall::PhoneCall(pc) = reply;
    phone_call_state(pc.phone_call)
}

pub(crate) fn phone_update(update: tl::enums::Update) -> Option<PhoneUpdate> {
    match update {
        tl::enums::Update::PhoneCallSignalingData(sd) => Some(PhoneUpdate::Signaling {
            call_id: sd.phone_call_id,
            data: sd.data,
        }),
        tl::enums::Update::PhoneCall(pc) => {
            Some(PhoneUpdate::State(phone_call_state(pc.phone_call)))
        }
        _ => None,
    }
}

pub(crate) fn is_conference_migration(reason: &Option<tl::enums::PhoneCallDiscardReason>) -> bool {
    matches!(
        reason,
        Some(tl::enums::PhoneCallDiscardReason::MigrateConferenceCall(_))
    )
}

pub(crate) struct ConferenceMessage {
    pub chat_id: i64,
    pub call_id: i64,
    pub msg_id: i32,
    pub video: bool,
    pub missed: bool,
    pub active: bool,
}

pub(crate) fn conference_message(update: &Update) -> Option<ConferenceMessage> {
    let Update::NewMessage(msg) = update else {
        return None;
    };
    let tl::enums::Message::Service(svc) = &msg.raw else {
        return None;
    };
    let tl::enums::MessageAction::ConferenceCall(action) = &svc.action else {
        return None;
    };
    Some(ConferenceMessage {
        chat_id: msg.chat_id(),
        call_id: action.call_id,
        msg_id: svc.id,
        video: action.video,
        missed: action.missed,
        active: action.active,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_id_reads_only_real_calls() {
        let call = tl::enums::InputGroupCall::InputGroupCall(tl::types::InputGroupCall {
            id: 7,
            access_hash: 1,
        });
        assert_eq!(call_id(&call), Some(7));
    }

    #[test]
    fn peer_user_id_ignores_chats() {
        let user = tl::enums::Peer::User(tl::types::PeerUser { user_id: 5 });
        let chat = tl::enums::Peer::Chat(tl::types::PeerChat { chat_id: 5 });
        assert_eq!(peer_user_id(&user), Some(5));
        assert_eq!(peer_user_id(&chat), None);
    }

    #[test]
    fn only_a_migration_reason_counts() {
        assert!(!is_conference_migration(&None));
        let busy = Some(tl::enums::PhoneCallDiscardReason::Busy);
        assert!(!is_conference_migration(&busy));
    }

    #[test]
    fn empty_ipv6_falls_back_to_ipv4() {
        let conn = tl::enums::PhoneConnection::PhoneConnection(tl::types::PhoneConnection {
            tcp: false,
            id: 1,
            ip: "1.2.3.4".into(),
            ipv6: String::new(),
            port: 443,
            peer_tag: vec![1],
        });
        let servers = rtc_servers(&[conn]);
        assert_eq!(servers[0].ipv6, "1.2.3.4");
        assert_eq!(servers[0].port, 443);
    }

    #[test]
    fn reflectors_carry_a_peer_tag_and_webrtc_servers_credentials() {
        let reflector = tl::enums::PhoneConnection::PhoneConnection(tl::types::PhoneConnection {
            tcp: true,
            id: 1,
            ip: "1.2.3.4".into(),
            ipv6: String::new(),
            port: 443,
            peer_tag: vec![1],
        });
        let webrtc = tl::enums::PhoneConnection::Webrtc(tl::types::PhoneConnectionWebrtc {
            turn: true,
            stun: false,
            id: 2,
            ip: "5.6.7.8".into(),
            ipv6: String::new(),
            port: 3478,
            username: "user".into(),
            password: "pass".into(),
        });
        let servers = rtc_servers(&[reflector, webrtc]);
        assert_eq!(servers[0].peer_tag, Some(vec![1]));
        assert_eq!(
            (
                servers[0].username.as_deref(),
                servers[0].password.as_deref()
            ),
            (None, None)
        );
        assert_eq!(servers[1].peer_tag, None);
        assert_eq!(servers[1].username.as_deref(), Some("user"));
        assert_eq!(servers[1].password.as_deref(), Some("pass"));
    }
}
