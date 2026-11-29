use ntgcalls::RTCServer;

pub(super) fn connections_to_rtc(
    connections: &[ferogram::tl::enums::PhoneConnection],
) -> Vec<RTCServer> {
    connections
        .iter()
        .map(|c| match c {
            ferogram::tl::enums::PhoneConnection::Webrtc(w) => {
                let ipv6 = if w.ipv6.is_empty() {
                    w.ip.clone()
                } else {
                    w.ipv6.clone()
                };
                RTCServer {
                    id: w.id as u64,
                    ipv4: w.ip.clone(),
                    ipv6,
                    username: w.username.clone(),
                    password: w.password.clone(),
                    port: w.port as u16,
                    turn: w.turn,
                    stun: w.stun,
                    tcp: false,
                    peer_tag: vec![],
                }
            }
            ferogram::tl::enums::PhoneConnection::PhoneConnection(c) => {
                let ipv6 = if c.ipv6.is_empty() {
                    c.ip.clone()
                } else {
                    c.ipv6.clone()
                };
                RTCServer {
                    id: c.id as u64,
                    ipv4: c.ip.clone(),
                    ipv6,
                    username: String::new(),
                    password: String::new(),
                    port: c.port as u16,
                    turn: false,
                    stun: false,
                    tcp: c.tcp,
                    peer_tag: c.peer_tag.clone(),
                }
            }
        })
        .collect()
}

pub(super) fn extract_versions(protocol: &ferogram::tl::enums::PhoneCallProtocol) -> Vec<String> {
    match protocol {
        ferogram::tl::enums::PhoneCallProtocol::PhoneCallProtocol(p) => p.library_versions.clone(),
    }
}

pub(super) fn rand_i32() -> i32 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::time::SystemTime;
    let mut h = DefaultHasher::new();
    SystemTime::now().hash(&mut h);
    h.finish() as i32
}
