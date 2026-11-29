#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum P2PCallState {
    Idle,
    Requesting,
    Exchanging,
    Connecting,
    Connected,
    Ended,
}

/// The call ended after `connect()` had already succeeded - the other side
/// hung up, missed it, or declined. `request()`/`accept()` handle discards
/// *during* setup themselves (as an `Err`); this is only for a live call.
#[derive(Debug, Clone)]
pub enum P2PEvent {
    Discarded(Option<ferogram::tl::enums::PhoneCallDiscardReason>),
}
