use super::*;
use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, FrameData, MediaState, SsrcGroup, StreamDevice,
    StreamMode, VideoDescription,
};

impl ConferenceCall {
    /// Silences your mic without leaving or changing the source.
    pub async fn mute(&self) -> Result<(), TgCallsError> {
        self.control(Control::Mute).await
    }

    pub async fn unmute(&self) -> Result<(), TgCallsError> {
        self.control(Control::Unmute).await
    }

    /// Pauses your outgoing stream (audio and video).
    pub async fn pause(&self) -> Result<(), TgCallsError> {
        self.control(Control::Pause).await
    }

    pub async fn resume(&self) -> Result<(), TgCallsError> {
        self.control(Control::Resume).await
    }

    /// Turns the camera on (`Some`), swaps it, or turns it off (`None`) without touching the mic or screen.
    pub async fn set_video(&self, camera: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.control(Control::Video(camera)).await
    }

    /// Sets, swaps or removes the outgoing audio source.
    pub async fn set_audio(
        &self,
        microphone: Option<AudioDescription>,
    ) -> Result<(), TgCallsError> {
        self.control(Control::Audio(microphone)).await
    }

    /// Starts (`Some`), swaps or stops (`None`) screen sharing.
    pub async fn set_screen(&self, screen: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.control(Control::Screen(screen)).await
    }

    pub async fn media_state(&self) -> Result<MediaState, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::MediaState(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// What is currently being captured (mic, camera, screen).
    pub fn current_media(&self) -> MediaDescription {
        self.media.lock().unwrap().clone()
    }

    /// Pushes one raw frame into a source configured with `MediaSource::External` (see [`crate::Media::external`]).
    pub async fn send_external_frame(
        &self,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::ExternalFrame {
                device,
                data: frame.to_vec(),
                frame_data: frame_data.clone(),
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Sets how loud `user_id` sounds to *you*. 0 = muted for you, 10000 = 100% (default), up to 20000 = 200%. A per-listener preference, not a broadcast-wide control.
    pub async fn set_volume(&self, user_id: i64, volume: i32) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::SetVolume {
                user_id,
                volume,
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Subscribes to a remote video stream.
    pub async fn add_incoming_video(
        &self,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> Result<u32, TgCallsError> {
        let endpoint = endpoint.to_owned();
        let ssrc_groups = ssrc_groups.to_vec();
        self.ask(|reply| Command::IncomingVideo {
            user_id,
            endpoint,
            ssrc_groups,
            reply,
        })
        .await
    }

    pub async fn remove_incoming_video(&self, endpoint: &str) -> Result<bool, TgCallsError> {
        let endpoint = endpoint.to_owned();
        self.ask(|reply| Command::RemoveIncomingVideo { endpoint, reply })
            .await
    }

    /// Seconds of the given stream played so far.
    pub async fn played_seconds(&self, mode: StreamMode) -> Result<u64, TgCallsError> {
        self.ask(|reply| Command::PlayedSeconds { mode, reply })
            .await
    }

    pub async fn call_type(&self) -> Result<CallType, TgCallsError> {
        self.ask(Command::CallType).await
    }

    pub async fn connection_mode(&self) -> Result<ConnectionMode, TgCallsError> {
        self.ask(Command::ConnectionMode).await
    }

    /// CPU used by the native call stack, as a fraction of one core.
    pub async fn cpu_usage(&self) -> Result<f64, TgCallsError> {
        self.ask(Command::CpuUsage).await
    }
}
