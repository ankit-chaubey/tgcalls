use super::*;
use crate::group::{no_media, ntg_chat_id, peer_user_id};
use crate::{error::TgCallsError, mtproto, mtproto::MediaStateSync};
use ferogram::tl;
use ntgcalls::{
    AudioDescription, CallType, ConnectionInfo, ConnectionMode, ConnectionState, Frame, FrameData,
    MediaDescription, MediaState, NTgCalls, RemoteSource, SsrcGroup, SsrcMapping, StreamDevice,
    StreamMode, StreamType, SubchainRequest, VideoDescription,
};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use tracing::warn;

/// Whether `media` actually carries a camera/screen source - this is what
/// `video`/`video_stopped` mean everywhere in this module, derived instead
/// of taken as a separate parameter. A hand-passed `video: bool` next to a
/// `media` argument can trivially disagree with what's actually being
/// streamed (pass audio-only media but say `video: true`, or vice versa) -
/// there's exactly one source of truth for whether video is present, which
/// is the `MediaDescription` itself.
pub(super) fn media_has_video(media: &Option<MediaDescription>) -> bool {
    media
        .as_ref()
        .is_some_and(|m| m.camera.is_some() || m.screen.is_some())
}

/// Tells Telegram the media state ntgcalls has right now. Every control
/// calls this directly, because ntgcalls' own state callback does not fire
/// for every change. Failures are logged, not returned: the local change
/// already happened, and other participants also hear about it from
/// ntgcalls itself.
pub(super) async fn push_media_state(
    sync: &MediaStateSync,
    client: &ferogram::Client,
    ntg: &NTgCalls,
    ntg_id: i64,
    call: &Option<tl::enums::InputGroupCall>,
) {
    let Some(call) = call else { return };
    if let Err(e) = sync.refresh(client, call.clone(), ntg, ntg_id).await {
        warn!("tgcalls: media state sync failed: {}", e);
    }
}

/// One mid-call change to your own media, run on the actor thread.
pub(super) enum Control {
    Mute,
    Unmute,
    Pause,
    Resume,
    Video(Option<VideoDescription>),
    Audio(Option<AudioDescription>),
    Screen(Option<VideoDescription>),
}

pub(super) enum Command {
    Control(Control, Reply<()>),
    ExternalFrame {
        device: StreamDevice,
        data: Vec<u8>,
        frame_data: FrameData,
        reply: Reply<()>,
    },
    SetVolume {
        user_id: i64,
        volume: i32,
        reply: Reply<()>,
    },
    SendMessage {
        data: Vec<u8>,
        reply: Reply<()>,
    },
    IncomingMessage {
        call: tl::enums::InputGroupCall,
        from_user_id: i64,
        encrypted: Vec<u8>,
    },
    Participants(Reply<Vec<tl::types::GroupCallParticipant>>),
    MediaState(Reply<MediaState>),
    StateChanged(MediaState),
    Start {
        target: ConferenceTarget,
        media: Option<MediaDescription>,
        reply: Reply<()>,
    },
    Leave(Reply<()>),
    FingerprintEmojis(Reply<String>),
    IsJoined(oneshot::Sender<bool>),
    /// The conference's invite link (`t.me/call/<slug>`), if the server
    /// sent one back when it was created. `None` if you joined an existing
    /// conference rather than creating it - joining doesn't hand back a
    /// link the way creating does.
    InviteLink(oneshot::Sender<Option<String>>),
    /// Ring another user into an already-running conference. See
    /// [`ConferenceTarget::Create`] for ringing people at creation time -
    /// this is for adding someone mid-call. `video: None` signals the
    /// invitee based on whatever's currently playing (`media_has_video`);
    /// `Some(v)` overrides that - e.g. to ring someone as a video call
    /// while you're only actually streaming audio, or the reverse.
    Invite {
        user_id: i64,
        video: Option<bool>,
        reply: Reply<()>,
    },
    /// Replace what you're capturing or playing back in an already-running
    /// conference. Lets you join with `media: None` and start sending
    /// later - e.g. once [`ConferenceEvent::ParticipantsChanged`] fires,
    /// so you're not sending to an empty room.
    SetSources {
        mode: StreamMode,
        media: MediaDescription,
        reply: Reply<()>,
    },
    IncomingVideo {
        user_id: i64,
        endpoint: String,
        ssrc_groups: Vec<SsrcGroup>,
        reply: Reply<u32>,
    },
    RemoveIncomingVideo {
        endpoint: String,
        reply: Reply<bool>,
    },
    PlayedSeconds {
        mode: StreamMode,
        reply: Reply<u64>,
    },
    CallType(Reply<CallType>),
    ConnectionMode(Reply<ConnectionMode>),
    CpuUsage(Reply<f64>),
    /// Feed in an `UpdateGroupCallChainBlocks` you received on the normal
    /// update stream (someone else's new block) - wire this the same way
    /// `Calls` wires `route_update` for classic group calls.
    ApplyBlocks {
        call: tl::enums::InputGroupCall,
        sub_chain_id: i32,
        blocks: Vec<Vec<u8>>,
        next_offset: i32,
    },
    // Fed in from the raw ntgcalls callbacks - see the module docs. Each
    // of these is handled inline in the loop below, which is the only
    // place that ever touches `ntg`.
    OutboundBlock(Vec<u8>),
    SubchainRequest(SubchainRequest),
    RequestParticipants,
    E2eFailure,
    E2eParticipants(Vec<i64>),
    Rejoin(Reply<()>),
    Remove {
        user_ids: Vec<i64>,
        only_left: bool,
        reply: Reply<()>,
    },
    EmojisUpdated(String),
    StreamEnded(StreamType, StreamDevice),
    Frames {
        mode: StreamMode,
        device: StreamDevice,
        frames: Vec<Frame>,
    },
    RemoteSourceChanged(RemoteSource),
}

impl ConferenceCall {
    /// Spawns the worker thread, registers every conference-related
    /// ntgcalls callback, and wires them straight back into this actor.
    /// `handler` receives [`ConferenceEvent`]s and is called from inside
    /// the actor's own Tokio context, so it's free to `tokio::spawn` or
    /// `.await` things itself.
    pub fn new(
        client: ferogram::Client,
        chat_id: i64,
        handler: impl Fn(ConferenceEvent) + Send + Sync + 'static,
    ) -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<Command>();
        let actor_tx = tx.clone();
        let media_view = Arc::new(Mutex::new(no_media()));
        let media_mirror = media_view.clone();

        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tgcalls conference worker: failed to start runtime");

            rt.block_on(async move {
                let mut ntg = NTgCalls::new();
                let connect_slot: ConnectSlot = Arc::new(Mutex::new(None));
                let mut state = ConferenceState::Idle;
                let mut active_call: Option<tl::enums::InputGroupCall> = None;
                let mut has_video = false;
                let mut current = no_media();
                let mut sync = MediaStateSync::default();
                let mut invite_link: Option<String> = None;
                let ntg_id = ntg_chat_id(chat_id);

                {
                    let connect_slot = connect_slot.clone();
                    ntg.on_connection_change(move |_chat_id, info: ConnectionInfo| {
                        let mut slot = connect_slot.lock().unwrap();
                        match info.state {
                            ConnectionState::Connected => {
                                if let Some(tx) = slot.take() {
                                    let _ = tx.send(Ok(()));
                                }
                            }
                            ConnectionState::Failed
                            | ConnectionState::Timeout
                            | ConnectionState::Closed => {
                                if let Some(tx) = slot.take() {
                                    let _ = tx.send(Err(ntgcalls::Error {
                                        kind: ntgcalls::ErrorKind::Connection,
                                        message: format!("connection ended: {:?}", info.state),
                                    }));
                                }
                            }
                            ConnectionState::Connecting => {}
                        }
                    });
                }

                // Every callback here does exactly one thing: push a
                // `Command`. Nothing async, nothing touching `ntg` - safe
                // to fire from ntgcalls' native WebRTC thread.
                {
                    let tx = actor_tx.clone();
                    ntg.on_stream_end(move |_chat_id, stream_type, device| {
                        let _ = tx.send(Command::StreamEnded(stream_type, device));
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_frames(move |_chat_id, mode, device, frames| {
                        let _ = tx.send(Command::Frames {
                            mode,
                            device,
                            frames,
                        });
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_remote_source_change(move |_chat_id, source| {
                        let _ = tx.send(Command::RemoteSourceChanged(source));
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_upgrade(move |_chat_id, state| {
                        let _ = tx.send(Command::StateChanged(state));
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_outbound_block(move |_chat_id, block| {
                        let _ = tx.send(Command::OutboundBlock(block));
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_subchain_request(move |_chat_id, req| {
                        let _ = tx.send(Command::SubchainRequest(req));
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_request_participants(move |_chat_id, _req| {
                        let _ = tx.send(Command::RequestParticipants);
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_e2e_failure(move |_chat_id| {
                        let _ = tx.send(Command::E2eFailure);
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_e2e_participants(move |_chat_id, participants| {
                        let _ = tx.send(Command::E2eParticipants(participants));
                    });
                }
                {
                    let tx = actor_tx.clone();
                    ntg.on_update_emojis(move |_chat_id, emoji| {
                        let _ = tx.send(Command::EmojisUpdated(emoji));
                    });
                }

                while let Some(cmd) = rx.recv().await {
                    match cmd {
                        Command::Start {
                            target,
                            media,
                            reply,
                        } => {
                            has_video = media_has_video(&media);
                            current = media.clone().unwrap_or_else(no_media);
                            *media_mirror.lock().unwrap() = current.clone();
                            sync = MediaStateSync::default();
                            let ctx = StartCtx {
                                client: &client,
                                ntg_id,
                                chat_id,
                                connect_slot: &connect_slot,
                            };
                            let result =
                                start_conference(&ctx, &mut ntg, target, media, !has_video).await;
                            match result {
                                Ok((call, link)) => {
                                    // join announces "unmuted, video on" regardless
                                    // of media; send the real state.
                                    active_call = Some(call);
                                    push_media_state(&sync, &client, &ntg, ntg_id, &active_call)
                                        .await;
                                    invite_link = link;
                                    state = ConferenceState::Joined;
                                    let _ = reply.send(Ok(()));
                                }
                                Err(e) => {
                                    state = ConferenceState::Idle;
                                    let _ = reply.send(Err(e));
                                }
                            }
                        }
                        Command::Leave(reply) => {
                            let result = ntg.stop(ntg_id).await.map_err(TgCallsError::from);
                            current = no_media();
                            *media_mirror.lock().unwrap() = current.clone();
                            active_call = None;
                            invite_link = None;
                            state = ConferenceState::Idle;
                            let _ = reply.send(result);
                        }
                        Command::FingerprintEmojis(reply) => {
                            let result = ntg
                                .get_emojis_fingerprint(ntg_id)
                                .await
                                .map_err(TgCallsError::from);
                            let _ = reply.send(result);
                        }
                        Command::IsJoined(reply) => {
                            let _ = reply.send(state == ConferenceState::Joined);
                        }
                        Command::InviteLink(reply) => {
                            let _ = reply.send(invite_link.clone());
                        }
                        Command::Invite {
                            user_id,
                            video,
                            reply,
                        } => {
                            let video = video.unwrap_or(has_video);
                            let result = match &active_call {
                                Some(call) => {
                                    invite_participant(&client, call, user_id, video).await
                                }
                                None => Err(TgCallsError::NotJoined),
                            };
                            let _ = reply.send(result);
                        }
                        Command::SetSources { mode, media, reply } => {
                            let result = if state != ConferenceState::Joined {
                                Err(TgCallsError::NotJoined)
                            } else {
                                let result = ntg
                                    .set_stream_sources(ntg_id, mode, &media)
                                    .await
                                    .map_err(TgCallsError::from);
                                // Only what you send changes the media state
                                // Telegram shows; playback targets don't.
                                if result.is_ok() && mode == StreamMode::Capture {
                                    has_video = media.camera.is_some() || media.screen.is_some();
                                    current = media;
                                    *media_mirror.lock().unwrap() = current.clone();
                                    push_media_state(&sync, &client, &ntg, ntg_id, &active_call)
                                        .await;
                                }
                                result
                            };
                            let _ = reply.send(result);
                        }
                        Command::IncomingVideo {
                            user_id,
                            endpoint,
                            ssrc_groups,
                            reply,
                        } => {
                            let result = if state != ConferenceState::Joined {
                                Err(TgCallsError::NotJoined)
                            } else {
                                ntg.add_incoming_video(ntg_id, user_id, &endpoint, &ssrc_groups)
                                    .await
                                    .map_err(TgCallsError::from)
                            };
                            let _ = reply.send(result);
                        }
                        Command::RemoveIncomingVideo { endpoint, reply } => {
                            let result = if state != ConferenceState::Joined {
                                Err(TgCallsError::NotJoined)
                            } else {
                                ntg.remove_incoming_video(ntg_id, &endpoint)
                                    .await
                                    .map_err(TgCallsError::from)
                            };
                            let _ = reply.send(result);
                        }
                        Command::PlayedSeconds { mode, reply } => {
                            let result = if state != ConferenceState::Joined {
                                Err(TgCallsError::NotJoined)
                            } else {
                                ntg.time(ntg_id, mode).await.map_err(TgCallsError::from)
                            };
                            let _ = reply.send(result);
                        }
                        Command::CallType(reply) => {
                            let result = if state != ConferenceState::Joined {
                                Err(TgCallsError::NotJoined)
                            } else {
                                ntg.get_call_type(ntg_id).await.map_err(TgCallsError::from)
                            };
                            let _ = reply.send(result);
                        }
                        Command::ConnectionMode(reply) => {
                            let result = if state != ConferenceState::Joined {
                                Err(TgCallsError::NotJoined)
                            } else {
                                ntg.get_connection_mode(ntg_id)
                                    .await
                                    .map_err(TgCallsError::from)
                            };
                            let _ = reply.send(result);
                        }
                        Command::SendMessage { data, reply } => {
                            let result = match (&active_call, state == ConferenceState::Joined) {
                                (Some(call), true) => {
                                    async {
                                        let encrypted = ntg.encrypt_message(ntg_id, &data).await?;
                                        mtproto::send_encrypted_message(
                                            &client,
                                            call.clone(),
                                            encrypted,
                                        )
                                        .await
                                    }
                                    .await
                                }
                                _ => Err(TgCallsError::NotJoined),
                            };
                            let _ = reply.send(result);
                        }
                        Command::IncomingMessage {
                            call,
                            from_user_id,
                            encrypted,
                        } => {
                            let matches = match (&active_call, &call) {
                                (
                                    Some(tl::enums::InputGroupCall::InputGroupCall(a)),
                                    tl::enums::InputGroupCall::InputGroupCall(b),
                                ) => a.id == b.id,
                                _ => false,
                            };
                            if matches {
                                match ntg.decrypt_message(ntg_id, from_user_id, &encrypted).await {
                                    Ok(data) => {
                                        handler(ConferenceEvent::Message { from_user_id, data })
                                    }
                                    Err(e) => warn!("tgcalls: decrypt_message failed: {}", e),
                                }
                            }
                        }
                        Command::CpuUsage(reply) => {
                            let _ = reply.send(ntg.cpu_usage().await.map_err(TgCallsError::from));
                        }
                        Command::Control(control, reply) => {
                            let result: Result<(), TgCallsError> = async {
                                if state != ConferenceState::Joined {
                                    return Err(TgCallsError::NotJoined);
                                }
                                match control {
                                    Control::Mute => {
                                        ntg.mute(ntg_id).await?;
                                    }
                                    Control::Unmute => {
                                        ntg.unmute(ntg_id).await?;
                                    }
                                    Control::Pause => {
                                        ntg.pause(ntg_id).await?;
                                    }
                                    Control::Resume => {
                                        ntg.resume(ntg_id).await?;
                                    }
                                    source => {
                                        let mut next = current.clone();
                                        match source {
                                            Control::Video(c) => next.camera = c,
                                            Control::Audio(m) => next.microphone = m,
                                            Control::Screen(sc) => next.screen = sc,
                                            _ => unreachable!("handled above"),
                                        }
                                        ntg.set_stream_sources(ntg_id, StreamMode::Capture, &next)
                                            .await?;
                                        has_video = next.camera.is_some() || next.screen.is_some();
                                        current = next;
                                        *media_mirror.lock().unwrap() = current.clone();
                                    }
                                }
                                push_media_state(&sync, &client, &ntg, ntg_id, &active_call).await;
                                Ok(())
                            }
                            .await;
                            let _ = reply.send(result);
                        }
                        Command::ExternalFrame {
                            device,
                            data,
                            frame_data,
                            reply,
                        } => {
                            let result = if state == ConferenceState::Joined {
                                ntg.send_external_frame(ntg_id, device, &data, &frame_data)
                                    .await
                                    .map_err(TgCallsError::from)
                            } else {
                                Err(TgCallsError::NotJoined)
                            };
                            let _ = reply.send(result);
                        }
                        Command::SetVolume {
                            user_id,
                            volume,
                            reply,
                        } => {
                            let result = match (&active_call, state == ConferenceState::Joined) {
                                (Some(call), true) => {
                                    async {
                                        let access_hash =
                                            mtproto::get_user_access_hash(&client, user_id).await?;
                                        mtproto::set_volume(
                                            &client,
                                            call.clone(),
                                            user_id,
                                            access_hash,
                                            volume,
                                        )
                                        .await
                                    }
                                    .await
                                }
                                _ => Err(TgCallsError::NotJoined),
                            };
                            let _ = reply.send(result);
                        }
                        Command::Participants(reply) => {
                            let result = match (&active_call, state == ConferenceState::Joined) {
                                (Some(call), true) => {
                                    mtproto::get_participants(&client, call.clone()).await
                                }
                                _ => Err(TgCallsError::NotJoined),
                            };
                            let _ = reply.send(result);
                        }
                        Command::MediaState(reply) => {
                            let result = if state == ConferenceState::Joined {
                                ntg.get_state(ntg_id).await.map_err(TgCallsError::from)
                            } else {
                                Err(TgCallsError::NotJoined)
                            };
                            let _ = reply.send(result);
                        }
                        Command::StateChanged(st) => {
                            handler(ConferenceEvent::MediaStateChanged(st.clone()));
                            if let Some(call) = &active_call {
                                if let Err(e) = sync.push(&client, call.clone(), &st).await {
                                    warn!("tgcalls: media state sync failed: {}", e);
                                }
                            }
                        }
                        Command::ApplyBlocks {
                            call,
                            sub_chain_id,
                            blocks,
                            next_offset,
                        } => {
                            let matches = match (&active_call, &call) {
                                (
                                    Some(tl::enums::InputGroupCall::InputGroupCall(a)),
                                    tl::enums::InputGroupCall::InputGroupCall(b),
                                ) => a.id == b.id,
                                _ => false,
                            };
                            if matches {
                                if let Err(e) = ntg
                                    .apply_blocks(ntg_id, sub_chain_id, next_offset, &blocks, false)
                                    .await
                                {
                                    warn!("tgcalls: apply_blocks (pushed) failed: {}", e);
                                }
                            }
                        }
                        Command::OutboundBlock(block) => {
                            if let Some(call) = &active_call {
                                if let Err(e) = mtproto::send_conference_call_broadcast(
                                    &client,
                                    call.clone(),
                                    block,
                                )
                                .await
                                {
                                    warn!("tgcalls: failed to broadcast outbound block: {}", e);
                                }
                            }
                        }
                        Command::SubchainRequest(req) => {
                            if let Some(call) = &active_call {
                                match mtproto::get_conference_chain_blocks(
                                    &client,
                                    call.clone(),
                                    req.subchain,
                                    req.height,
                                    req.limit,
                                )
                                .await
                                {
                                    Ok(Some(cb)) => {
                                        if let Err(e) = ntg
                                            .apply_blocks(
                                                ntg_id,
                                                cb.sub_chain_id,
                                                cb.next_offset,
                                                &cb.blocks,
                                                true,
                                            )
                                            .await
                                        {
                                            warn!(
                                                "tgcalls: apply_blocks (short poll) failed: {}",
                                                e
                                            );
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(e) => {
                                        warn!("tgcalls: getGroupCallChainBlocks failed: {}", e)
                                    }
                                }
                                if let Err(e) =
                                    ntg.finish_subchain_request(ntg_id, req.subchain).await
                                {
                                    warn!("tgcalls: finish_subchain_request failed: {}", e);
                                }
                            }
                        }
                        Command::RequestParticipants => {
                            if let Some(call) = &active_call {
                                match mtproto::get_participants(&client, call.clone()).await {
                                    Ok(participants) => {
                                        let mappings: Vec<SsrcMapping> = participants
                                            .iter()
                                            .filter_map(|p| {
                                                peer_user_id(&p.peer).map(|user_id| SsrcMapping {
                                                    user_id,
                                                    ssrc: p.source,
                                                })
                                            })
                                            .collect();
                                        if let Err(e) =
                                            ntg.update_audio_ssrc_mappings(ntg_id, &mappings).await
                                        {
                                            warn!(
                                                "tgcalls: update_audio_ssrc_mappings failed: {}",
                                                e
                                            );
                                        }
                                        handler(ConferenceEvent::ParticipantsChanged);
                                    }
                                    Err(e) => warn!("tgcalls: getGroupParticipants failed: {}", e),
                                }
                            }
                        }
                        Command::E2eFailure => {
                            if let Some(call) = active_call.clone() {
                                let ctx = StartCtx {
                                    client: &client,
                                    ntg_id,
                                    chat_id,
                                    connect_slot: &connect_slot,
                                };
                                match rejoin_conference(&ctx, &mut ntg, call, &current, !has_video)
                                    .await
                                {
                                    Ok(()) => handler(ConferenceEvent::Rejoined),
                                    Err(e) => warn!("tgcalls: conference rejoin failed: {}", e),
                                }
                            }
                        }
                        Command::Rejoin(reply) => {
                            let result = match active_call.clone() {
                                Some(call) => {
                                    let ctx = StartCtx {
                                        client: &client,
                                        ntg_id,
                                        chat_id,
                                        connect_slot: &connect_slot,
                                    };
                                    let result = rejoin_conference(
                                        &ctx, &mut ntg, call, &current, !has_video,
                                    )
                                    .await;
                                    if result.is_ok() {
                                        handler(ConferenceEvent::Rejoined);
                                    }
                                    result
                                }
                                None => Err(TgCallsError::NotJoined),
                            };
                            let _ = reply.send(result);
                        }
                        Command::E2eParticipants(holders) => {
                            if let Some(call) = &active_call {
                                match remove_stale(&client, &mut ntg, ntg_id, call, &holders).await
                                {
                                    Ok(stale) if !stale.is_empty() => {
                                        handler(ConferenceEvent::StaleRemoved(stale));
                                    }
                                    Ok(_) => {}
                                    Err(e) => warn!("tgcalls: stale cleanup failed: {}", e),
                                }
                            }
                            handler(ConferenceEvent::KeyHolders(holders));
                        }
                        Command::Remove {
                            user_ids,
                            only_left,
                            reply,
                        } => {
                            let result = match &active_call {
                                Some(call) => {
                                    remove_participants(
                                        &client, &mut ntg, ntg_id, call, user_ids, only_left,
                                    )
                                    .await
                                }
                                None => Err(TgCallsError::NotJoined),
                            };
                            let _ = reply.send(result);
                        }
                        Command::EmojisUpdated(emoji) => {
                            handler(ConferenceEvent::FingerprintUpdated(emoji));
                        }
                        Command::StreamEnded(stream_type, device) => {
                            handler(ConferenceEvent::StreamEnded(stream_type, device));
                        }
                        Command::Frames {
                            mode,
                            device,
                            frames,
                        } => {
                            handler(ConferenceEvent::Frames {
                                mode,
                                device,
                                frames,
                            });
                        }
                        Command::RemoteSourceChanged(source) => {
                            handler(ConferenceEvent::RemoteSourceChanged(source));
                        }
                    }
                }

                let _ = ntg.stop(ntg_id).await;
            });
        });

        Self {
            tx,
            chat_id,
            media: media_view,
        }
    }

    /// Starts or joins the conference. See [`ConferenceTarget`]. Whether
    /// video is signaled is derived from `media` (does it have a
    /// camera/screen source), not a separate flag - see `media_has_video`.
    pub async fn start(
        &self,
        target: ConferenceTarget,
        media: Option<MediaDescription>,
    ) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Start {
                target,
                media,
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    pub async fn leave(&self) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Leave(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// The safety-number-style verification emoji. Compare this with
    /// every other participant out of band (voice, in person, ...) - a
    /// mismatch means someone's being MITM'd.
    pub async fn fingerprint_emojis(&self) -> Result<String, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::FingerprintEmojis(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    pub async fn is_joined(&self) -> bool {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Command::IsJoined(reply)).is_err() {
            return false;
        }
        rx.await.unwrap_or(false)
    }

    /// The conference's invite link (`t.me/call/<slug>`) - share this to
    /// let anyone join, no per-user invite needed. Only set if you created
    /// the conference (`ConferenceTarget::Create`); joining an existing one
    /// doesn't hand back a link.
    pub async fn invite_link(&self) -> Option<String> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Command::InviteLink(reply)).is_err() {
            return None;
        }
        rx.await.ok().flatten()
    }

    /// Rings another user into an already-running conference - the
    /// mid-call equivalent of [`ConferenceTarget::Create`]'s `invite`
    /// list. Call this as many times as you have people to add; there's
    /// no fixed participant limit enforced here (Telegram's own cap on
    /// this call type is 200 participants).
    ///
    /// `video: None` signals the invitee based on whatever's currently
    /// playing (from the last `start()`/`set_sources()` - see `media_has_video`).
    /// Pass `Some(v)` to override that for this specific invite - e.g. you
    /// might ring someone as a video call while only actually streaming
    /// audio to the room, or vice versa; the ring hint and your own stream
    /// don't have to match.
    pub async fn invite(&self, user_id: i64, video: Option<bool>) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Invite {
                user_id,
                video,
                reply,
            })
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Replaces everything being captured (`StreamMode::Capture`: mic,
    /// camera, screen) or played back (`StreamMode::Playback`: where
    /// incoming audio / video goes, e.g. a recording target) in one call.
    /// Anything missing from `media` is removed. Useful if you joined with
    /// `media: None` and want to hold off sending until
    /// [`ConferenceEvent::ParticipantsChanged`] fires, so you're not
    /// sending to an empty room. For changing one source and keeping the
    /// rest, use [`crate::ConferenceCall::set_audio`], [`crate::ConferenceCall::set_video`]
    /// or [`crate::ConferenceCall::set_screen`].
    pub async fn set_sources(
        &self,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        let media = media.clone();
        self.ask(|reply| Command::SetSources { mode, media, reply })
            .await
    }

    /// Sends a command to the actor thread and waits for its reply.
    pub(super) async fn ask<T>(
        &self,
        build: impl FnOnce(Reply<T>) -> Command,
    ) -> Result<T, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(build(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Runs one control change on the actor thread and waits for it.
    pub(super) async fn control(&self, control: Control) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Control(control, reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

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

    /// Turns the camera on (`Some`), swaps it, or turns it off (`None`)
    /// without touching the mic or screen.
    pub async fn set_video(&self, camera: Option<VideoDescription>) -> Result<(), TgCallsError> {
        self.control(Control::Video(camera)).await
    }

    /// Sets, swaps or removes the outgoing audio source. To silence the
    /// mic while keeping the source, use [`crate::ConferenceCall::mute`].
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

    /// Pushes one raw frame into a source configured with
    /// `MediaSource::External` (see `Media::external_video` and
    /// `Media::external_audio`).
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

    /// Sets how loud `user_id` sounds to *you*. 0 = muted for you, 10000 =
    /// 100% (default), up to 20000 = 200%. A per-listener preference, not a
    /// broadcast-wide control.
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

    /// Subscribes to a remote video stream. `user_id` is whose stream it
    /// is; same arguments as [`crate::Call::add_incoming_video`].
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

    /// Fetches every current participant (paginated internally).
    pub async fn get_participants(
        &self,
    ) -> Result<Vec<tl::types::GroupCallParticipant>, TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Participants(reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
    }

    /// Feed in an `UpdateGroupCallChainBlocks` received on the normal
    /// update stream. Register this the same way `Calls` registers
    /// `route_update` for classic group calls - see `examples/conference_calls.rs`.
    /// Safe to call for updates that belong to a different call/chat - it
    /// checks the update's `call` id against this conference's own before
    /// touching `ntg`, same pattern as `Calls`' `RouteUpdate`. That's what
    /// lets [`crate::ConferenceCalls`] broadcast to every tracked chat instead of
    /// needing its own filtering logic.
    pub fn apply_chain_blocks(&self, u: &tl::types::UpdateGroupCallChainBlocks) {
        let _ = self.tx.send(Command::ApplyBlocks {
            call: u.call.clone(),
            sub_chain_id: u.sub_chain_id,
            blocks: u.blocks.clone(),
            next_offset: u.next_offset,
        });
    }

    /// Sends an end-to-end encrypted text message to everyone in the
    /// conference. Needs to be joined.
    pub async fn send_message(&self, text: impl Into<String>) -> Result<(), TgCallsError> {
        self.send_message_bytes(text.into().into_bytes()).await
    }

    /// Same as [`crate::ConferenceCall::send_message`] for an arbitrary payload.
    pub async fn send_message_bytes(&self, data: Vec<u8>) -> Result<(), TgCallsError> {
        self.ask(|reply| Command::SendMessage { data, reply }).await
    }

    /// Hands an `UpdateGroupCallEncryptedMessage` from the raw update
    /// stream to the conference, which decrypts it and fires
    /// [`ConferenceEvent::Message`] if it belongs to this call. Ignored
    /// otherwise. [`crate::ConferenceCalls`] does this for you as middleware.
    pub fn apply_encrypted_message(&self, u: &tl::types::UpdateGroupCallEncryptedMessage) {
        let Some(from_user_id) = peer_user_id(&u.from_id) else {
            return;
        };
        let _ = self.tx.send(Command::IncomingMessage {
            call: u.call.clone(),
            from_user_id,
            encrypted: u.encrypted_message.clone(),
        });
    }

    /// Joins the conference again and restores your sources. This already
    /// happens automatically when the key chain fails
    /// ([`ConferenceEvent::Rejoined`]); call it yourself to recover from
    /// anything else that left the call silent.
    pub async fn rejoin(&self) -> Result<(), TgCallsError> {
        self.ask(Command::Rejoin).await
    }

    /// Removes participants from the conference. `only_left` removes just
    /// those who already left; otherwise they are kicked.
    pub async fn remove(&self, user_ids: Vec<i64>, only_left: bool) -> Result<(), TgCallsError> {
        self.ask(|reply| Command::Remove {
            user_ids,
            only_left,
            reply,
        })
        .await
    }

    pub fn chat_id(&self) -> i64 {
        self.chat_id
    }
}
