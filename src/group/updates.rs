use super::*;

impl Call {
    /// The voice chat was discarded for everyone, `discarded_id` is the group call's raw ID from the `GroupCallDiscarded` update.
    pub fn handle_call_ended(&mut self, discarded_id: i64) {
        if self.group_call_id() != Some(discarded_id) {
            return;
        }
        self.emit(GroupEvent::Ended);
        self.state = CallState::Idle;
        self.active_call = None;
    }

    /// Auto subscribes/unsubscribes incoming video as participants' camera or screen-share sources change.
    pub async fn handle_participants_update(
        &mut self,
        participants: &[tl::enums::GroupCallParticipant],
    ) -> Result<(), TgCallsError> {
        if self.state != CallState::Joined {
            return Ok(());
        }

        for p in participants {
            let tl::enums::GroupCallParticipant::GroupCallParticipant(p) = p;
            let Some(user_id) = peer_user_id(&p.peer) else {
                continue;
            };

            self.emit(GroupEvent::ParticipantUpdate {
                user_id,
                action: participant_action(p),
                is_self: p.is_self,
            });

            if p.is_self {
                if p.left {
                    self.emit(GroupEvent::Left);
                    self.state = CallState::Idle;
                    self.active_call = None;
                    return Ok(());
                }
                continue;
            }

            let camera = if p.left {
                None
            } else {
                extract_video(&p.video)
            };
            let presentation = if p.left {
                None
            } else {
                extract_video(&p.presentation)
            };

            self.sync_video_source(user_id, VideoKind::Camera, camera)
                .await;
            self.sync_video_source(user_id, VideoKind::Presentation, presentation)
                .await;
        }
        Ok(())
    }

    pub(super) async fn sync_video_source(
        &mut self,
        user_id: i64,
        kind: VideoKind,
        wanted: Option<(String, Vec<SsrcGroup>)>,
    ) {
        let current = {
            let subs = self.video_subs.lock().unwrap();
            subs.get(&user_id).and_then(|e| match kind {
                VideoKind::Camera => e.camera_endpoint.clone(),
                VideoKind::Presentation => e.presentation_endpoint.clone(),
            })
        };
        let wanted_endpoint = wanted.as_ref().map(|(e, _)| e.clone());
        if current == wanted_endpoint {
            return;
        }

        if let Some(old) = current {
            let _ = self.remove_incoming_video(&old).await;
        }

        match wanted {
            Some((endpoint, groups)) => {
                if self
                    .add_incoming_video(user_id, &endpoint, &groups)
                    .await
                    .is_err()
                {
                    return;
                }
                let mut subs = self.video_subs.lock().unwrap();
                let entry = subs.entry(user_id).or_default();
                match kind {
                    VideoKind::Camera => entry.camera_endpoint = Some(endpoint),
                    VideoKind::Presentation => entry.presentation_endpoint = Some(endpoint),
                }
            }
            None => {
                let mut subs = self.video_subs.lock().unwrap();
                if let Some(entry) = subs.get_mut(&user_id) {
                    match kind {
                        VideoKind::Camera => entry.camera_endpoint = None,
                        VideoKind::Presentation => entry.presentation_endpoint = None,
                    }
                    if entry.camera_endpoint.is_none() && entry.presentation_endpoint.is_none() {
                        subs.remove(&user_id);
                    }
                }
            }
        }
    }

    /// Posts a text message in this call's live chat.
    pub async fn send_message(&mut self, text: impl Into<String>) -> Result<(), TgCallsError> {
        self.require_joined()?;
        let call = self.active_call.clone().ok_or(TgCallsError::NotJoined)?;
        mtproto::send_group_call_message(&self.client, call, text.into()).await
    }

    pub fn handle_call_message(&mut self, u: &tl::types::UpdateGroupCallMessage) {
        if let Some(m) = mtproto::call_message(u) {
            self.on_call_message(m);
        }
    }

    pub(crate) fn on_call_message(&mut self, m: CallMessage) {
        if self.group_call_id() != Some(m.call_id) {
            return;
        }
        self.emit(GroupEvent::Message {
            id: m.id,
            from_user_id: m.from_user_id,
            date: m.date,
            text: m.text,
            from_admin: m.from_admin,
        });
    }
}
