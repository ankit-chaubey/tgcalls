//! One set of controls for every kind of call.

use std::future::Future;
use std::sync::Arc;

use ntgcalls::{
    AudioDescription, CallType, ConnectionMode, FrameData, MediaDescription, MediaState, SsrcGroup,
    StreamDevice, StreamMode, VideoDescription,
};

use crate::error::TgCallsError;
use crate::{Call, ConferenceCall, P2PCall};

/// Mid-call controls shared by every call type.
pub trait CallControls {
    fn mute(&mut self) -> impl Future<Output = Result<(), TgCallsError>>;

    fn unmute(&mut self) -> impl Future<Output = Result<(), TgCallsError>>;

    fn pause(&mut self) -> impl Future<Output = Result<(), TgCallsError>>;

    fn resume(&mut self) -> impl Future<Output = Result<(), TgCallsError>>;

    fn set_audio(
        &mut self,
        audio: Option<AudioDescription>,
    ) -> impl Future<Output = Result<(), TgCallsError>>;

    fn set_video(
        &mut self,
        video: Option<VideoDescription>,
    ) -> impl Future<Output = Result<(), TgCallsError>>;

    fn set_screen(
        &mut self,
        screen: Option<VideoDescription>,
    ) -> impl Future<Output = Result<(), TgCallsError>>;

    fn set_sources(
        &mut self,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> impl Future<Output = Result<(), TgCallsError>>;

    fn media_state(&mut self) -> impl Future<Output = Result<MediaState, TgCallsError>>;

    fn current_media(&self) -> MediaDescription;

    fn send_external_frame(
        &mut self,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> impl Future<Output = Result<(), TgCallsError>>;

    fn add_incoming_video(
        &mut self,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> impl Future<Output = Result<u32, TgCallsError>>;

    fn remove_incoming_video(
        &mut self,
        endpoint: &str,
    ) -> impl Future<Output = Result<bool, TgCallsError>>;

    fn played_seconds(
        &mut self,
        mode: StreamMode,
    ) -> impl Future<Output = Result<u64, TgCallsError>>;

    fn call_type(&mut self) -> impl Future<Output = Result<CallType, TgCallsError>>;

    fn connection_mode(&mut self) -> impl Future<Output = Result<ConnectionMode, TgCallsError>>;

    fn cpu_usage(&mut self) -> impl Future<Output = Result<f64, TgCallsError>>;
}

impl CallControls for Call {
    fn mute(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::mute(self)
    }
    fn unmute(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::unmute(self)
    }
    fn pause(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::pause(self)
    }
    fn resume(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::resume(self)
    }
    fn set_audio(
        &mut self,
        audio: Option<AudioDescription>,
    ) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::set_audio(self, audio)
    }
    fn set_video(
        &mut self,
        video: Option<VideoDescription>,
    ) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::set_video(self, video)
    }
    fn set_screen(
        &mut self,
        screen: Option<VideoDescription>,
    ) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::set_screen(self, screen)
    }
    fn set_sources(
        &mut self,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::set_sources(self, mode, media)
    }
    fn media_state(&mut self) -> impl Future<Output = Result<MediaState, TgCallsError>> {
        Call::media_state(self)
    }
    fn current_media(&self) -> MediaDescription {
        Call::current_media(self).clone()
    }
    fn send_external_frame(
        &mut self,
        device: StreamDevice,
        frame: &[u8],
        frame_data: &FrameData,
    ) -> impl Future<Output = Result<(), TgCallsError>> {
        Call::send_external_frame(self, device, frame, frame_data)
    }
    fn add_incoming_video(
        &mut self,
        user_id: i64,
        endpoint: &str,
        ssrc_groups: &[SsrcGroup],
    ) -> impl Future<Output = Result<u32, TgCallsError>> {
        Call::add_incoming_video(self, user_id, endpoint, ssrc_groups)
    }
    fn remove_incoming_video(
        &mut self,
        endpoint: &str,
    ) -> impl Future<Output = Result<bool, TgCallsError>> {
        Call::remove_incoming_video(self, endpoint)
    }
    fn played_seconds(
        &mut self,
        mode: StreamMode,
    ) -> impl Future<Output = Result<u64, TgCallsError>> {
        Call::played_seconds(self, mode)
    }
    fn call_type(&mut self) -> impl Future<Output = Result<CallType, TgCallsError>> {
        Call::call_type(self)
    }
    fn connection_mode(&mut self) -> impl Future<Output = Result<ConnectionMode, TgCallsError>> {
        Call::connection_mode(self)
    }
    fn cpu_usage(&mut self) -> impl Future<Output = Result<f64, TgCallsError>> {
        Call::cpu_usage(self)
    }
}

macro_rules! shared_ref_controls {
    ($ty:ty, $inner:ty, $get:ident) => {
        impl CallControls for $ty {
            fn mute(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::mute($get(&*self))
            }
            fn unmute(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::unmute($get(&*self))
            }
            fn pause(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::pause($get(&*self))
            }
            fn resume(&mut self) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::resume($get(&*self))
            }
            fn set_audio(
                &mut self,
                audio: Option<AudioDescription>,
            ) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::set_audio($get(&*self), audio)
            }
            fn set_video(
                &mut self,
                video: Option<VideoDescription>,
            ) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::set_video($get(&*self), video)
            }
            fn set_screen(
                &mut self,
                screen: Option<VideoDescription>,
            ) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::set_screen($get(&*self), screen)
            }
            fn set_sources(
                &mut self,
                mode: StreamMode,
                media: &MediaDescription,
            ) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::set_sources($get(&*self), mode, media)
            }
            fn media_state(&mut self) -> impl Future<Output = Result<MediaState, TgCallsError>> {
                <$inner>::media_state($get(&*self))
            }
            fn current_media(&self) -> MediaDescription {
                <$inner>::current_media($get(self))
            }
            fn send_external_frame(
                &mut self,
                device: StreamDevice,
                frame: &[u8],
                frame_data: &FrameData,
            ) -> impl Future<Output = Result<(), TgCallsError>> {
                <$inner>::send_external_frame($get(&*self), device, frame, frame_data)
            }
            fn add_incoming_video(
                &mut self,
                user_id: i64,
                endpoint: &str,
                ssrc_groups: &[SsrcGroup],
            ) -> impl Future<Output = Result<u32, TgCallsError>> {
                <$inner>::add_incoming_video($get(&*self), user_id, endpoint, ssrc_groups)
            }
            fn remove_incoming_video(
                &mut self,
                endpoint: &str,
            ) -> impl Future<Output = Result<bool, TgCallsError>> {
                <$inner>::remove_incoming_video($get(&*self), endpoint)
            }
            fn played_seconds(
                &mut self,
                mode: StreamMode,
            ) -> impl Future<Output = Result<u64, TgCallsError>> {
                <$inner>::played_seconds($get(&*self), mode)
            }
            fn call_type(&mut self) -> impl Future<Output = Result<CallType, TgCallsError>> {
                <$inner>::call_type($get(&*self))
            }
            fn connection_mode(
                &mut self,
            ) -> impl Future<Output = Result<ConnectionMode, TgCallsError>> {
                <$inner>::connection_mode($get(&*self))
            }
            fn cpu_usage(&mut self) -> impl Future<Output = Result<f64, TgCallsError>> {
                <$inner>::cpu_usage($get(&*self))
            }
        }
    };
}

fn same<T>(t: &T) -> &T {
    t
}

fn inside_arc<T>(t: &Arc<T>) -> &T {
    t
}

shared_ref_controls!(ConferenceCall, ConferenceCall, same);
shared_ref_controls!(P2PCall, P2PCall, same);
shared_ref_controls!(Arc<ConferenceCall>, ConferenceCall, inside_arc);
shared_ref_controls!(Arc<P2PCall>, P2PCall, inside_arc);
