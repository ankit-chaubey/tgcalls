use super::*;
use crate::group::no_media;
use crate::{error::TgCallsError, mtproto::MediaStateSync};
use ntgcalls::MediaDescription;
use tokio::sync::oneshot;
use tracing::warn;

impl Actor {
    pub(super) async fn start(
        &mut self,
        target: ConferenceTarget,
        media: Option<MediaDescription>,
        reply: Reply<()>,
    ) {
        self.has_video = media_has_video(&media);
        self.current = media.clone().unwrap_or_else(no_media);
        *self.media_mirror.lock().unwrap() = self.current.clone();
        self.sync = MediaStateSync::default();
        let ctx = StartCtx {
            client: &self.client,
            ntg_id: self.ntg_id,
            chat_id: self.chat_id,
            connect_slot: &self.connect_slot,
        };
        let result = start_conference(&ctx, &mut self.ntg, target, media, !self.has_video).await;
        match result {
            Ok((call, link)) => {
                // join announces "unmuted, video on" regardless
                // of media; send the real self.state.
                self.active_call = Some(call);
                push_media_state(
                    &self.sync,
                    &self.client,
                    &self.ntg,
                    self.ntg_id,
                    &self.active_call,
                )
                .await;
                self.invite_link = link;
                self.state = ConferenceState::Joined;
                let _ = reply.send(Ok(()));
            }
            Err(e) => {
                self.state = ConferenceState::Idle;
                let _ = reply.send(Err(e));
            }
        }
    }

    pub(super) async fn leave(&mut self, reply: Reply<()>) {
        let result = self.ntg.stop(self.ntg_id).await.map_err(TgCallsError::from);
        self.current = no_media();
        *self.media_mirror.lock().unwrap() = self.current.clone();
        self.active_call = None;
        self.invite_link = None;
        self.state = ConferenceState::Idle;
        let _ = reply.send(result);
    }

    pub(super) async fn fingerprint_emojis(&mut self, reply: Reply<String>) {
        let result = self
            .ntg
            .get_emojis_fingerprint(self.ntg_id)
            .await
            .map_err(TgCallsError::from);
        let _ = reply.send(result);
    }

    pub(super) async fn is_joined(&mut self, reply: oneshot::Sender<bool>) {
        let _ = reply.send(self.state == ConferenceState::Joined);
    }

    pub(super) async fn invite_link(&mut self, reply: oneshot::Sender<Option<String>>) {
        let _ = reply.send(self.invite_link.clone());
    }

    pub(super) async fn invite(&mut self, user_id: i64, video: Option<bool>, reply: Reply<()>) {
        let video = video.unwrap_or(self.has_video);
        let result = match &self.active_call {
            Some(call) => invite_participant(&self.client, call, user_id, video).await,
            None => Err(TgCallsError::NotJoined),
        };
        let _ = reply.send(result);
    }

    pub(super) async fn e2e_failure(&mut self) {
        if let Some(call) = self.active_call.clone() {
            let ctx = StartCtx {
                client: &self.client,
                ntg_id: self.ntg_id,
                chat_id: self.chat_id,
                connect_slot: &self.connect_slot,
            };
            match rejoin_conference(&ctx, &mut self.ntg, call, &self.current, !self.has_video).await
            {
                Ok(()) => (self.handler)(ConferenceEvent::Rejoined),
                Err(e) => warn!("tgcalls: conference rejoin failed: {}", e),
            }
        }
    }

    pub(super) async fn rejoin(&mut self, reply: Reply<()>) {
        let result = match self.active_call.clone() {
            Some(call) => {
                let ctx = StartCtx {
                    client: &self.client,
                    ntg_id: self.ntg_id,
                    chat_id: self.chat_id,
                    connect_slot: &self.connect_slot,
                };
                let result =
                    rejoin_conference(&ctx, &mut self.ntg, call, &self.current, !self.has_video)
                        .await;
                if result.is_ok() {
                    (self.handler)(ConferenceEvent::Rejoined);
                }
                result
            }
            None => Err(TgCallsError::NotJoined),
        };
        let _ = reply.send(result);
    }

    pub(super) async fn e2e_participants(&mut self, holders: Vec<i64>) {
        if let Some(call) = &self.active_call {
            match remove_stale(&self.client, &mut self.ntg, self.ntg_id, call, &holders).await {
                Ok(stale) if !stale.is_empty() => {
                    (self.handler)(ConferenceEvent::StaleRemoved(stale));
                }
                Ok(_) => {}
                Err(e) => warn!("tgcalls: stale cleanup failed: {}", e),
            }
        }
        (self.handler)(ConferenceEvent::KeyHolders(holders));
    }

    pub(super) async fn remove(&mut self, user_ids: Vec<i64>, only_left: bool, reply: Reply<()>) {
        let result = match &self.active_call {
            Some(call) => {
                remove_participants(
                    &self.client,
                    &mut self.ntg,
                    self.ntg_id,
                    call,
                    user_ids,
                    only_left,
                )
                .await
            }
            None => Err(TgCallsError::NotJoined),
        };
        let _ = reply.send(result);
    }
}
