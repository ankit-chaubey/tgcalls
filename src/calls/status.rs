use ntgcalls::{CallType, ConnectionMode};
use std::time::Duration;

/// How far into the current stream you are. `total`/`remaining` are `None`
/// for sources with no fixed length (a live stream, a device, a recording
/// target) - `ffprobe` genuinely can't tell you that.
#[derive(Debug, Clone, Copy, Default)]
pub struct Progress {
    pub elapsed: Duration,
    pub total: Option<Duration>,
}

impl Progress {
    pub fn remaining(&self) -> Option<Duration> {
        self.total.map(|t| t.saturating_sub(self.elapsed))
    }

    pub fn percent(&self) -> Option<f64> {
        self.total
            .filter(|t| !t.is_zero())
            .map(|t| self.elapsed.as_secs_f64() / t.as_secs_f64() * 100.0)
    }
}

/// A one-call snapshot of everything about a chat's call worth checking at
/// once, instead of five separate round trips.
#[derive(Debug, Clone)]
pub struct CallStatus {
    pub joined: bool,
    pub call_type: Option<CallType>,
    pub connection_mode: Option<ConnectionMode>,
    pub muted: bool,
    pub video_paused: bool,
    /// No camera source is being sent.
    pub video_stopped: bool,
    /// A screen share is running.
    pub presentation_active: bool,
    pub progress: Progress,
}
