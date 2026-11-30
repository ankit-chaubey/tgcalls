use super::*;
use crate::group::no_media;
use crate::mtproto::{self, ChainBlocks, EncryptedMessage};
use ferogram::tl;
use ntgcalls::StreamMode;

impl ConferenceCall {
    /// Spawns the worker thread, registers every conference-related ntgcalls callback, and wires them straight back into this actor.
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
                let mut actor =
                    Actor::new(client, chat_id, Box::new(handler), media_mirror, &actor_tx);
                while let Some(cmd) = rx.recv().await {
                    actor.handle(cmd).await;
                }
                actor.shutdown().await;
            });
        });

        Self {
            tx,
            chat_id,
            media: media_view,
        }
    }

    /// Starts or joins the conference.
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

    /// The safety-number-style verification emoji.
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

    /// The conference's invite link (`t.me/call/<slug>`), share this to let anyone join, no per-user invite needed.
    pub async fn invite_link(&self) -> Option<String> {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(Command::InviteLink(reply)).is_err() {
            return None;
        }
        rx.await.ok().flatten()
    }

    /// Rings another user into an already-running conference, the mid-call equivalent of [`ConferenceTarget::Create`]'s `invite` list.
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

    /// Replaces everything being captured or played back in one call.
    pub async fn set_sources(
        &self,
        mode: StreamMode,
        media: &MediaDescription,
    ) -> Result<(), TgCallsError> {
        let media = media.clone();
        self.ask(|reply| Command::SetSources { mode, media, reply })
            .await
    }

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

    pub(super) async fn control(&self, control: Control) -> Result<(), TgCallsError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Command::Control(control, reply))
            .map_err(|_| TgCallsError::WorkerGone)?;
        rx.await.map_err(|_| TgCallsError::WorkerGone)?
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

    /// Feed in an `UpdateGroupCallChainBlocks` received on the normal update stream.
    pub fn apply_chain_blocks(&self, u: &tl::types::UpdateGroupCallChainBlocks) {
        if let Some(blocks) = mtproto::chain_blocks(u) {
            self.push_blocks(blocks);
        }
    }

    pub(super) fn push_blocks(&self, blocks: ChainBlocks) {
        let _ = self.tx.send(Command::ApplyBlocks(blocks));
    }

    /// Sends an end-to-end encrypted text message to everyone in the conference.
    pub async fn send_message(&self, text: impl Into<String>) -> Result<(), TgCallsError> {
        self.send_message_bytes(text.into().into_bytes()).await
    }

    /// Same as [`crate::ConferenceCall::send_message`] for an arbitrary payload.
    pub async fn send_message_bytes(&self, data: Vec<u8>) -> Result<(), TgCallsError> {
        self.ask(|reply| Command::SendMessage { data, reply }).await
    }

    /// Hands an `UpdateGroupCallEncryptedMessage` from the raw update stream to the conference, which decrypts it and fires [`ConferenceEvent::Message`] if it belongs to this call.
    pub fn apply_encrypted_message(&self, u: &tl::types::UpdateGroupCallEncryptedMessage) {
        if let Some(message) = mtproto::encrypted_message(u) {
            self.push_message(message);
        }
    }

    pub(super) fn push_message(&self, message: EncryptedMessage) {
        let _ = self.tx.send(Command::IncomingMessage(message));
    }

    /// Joins the conference again and restores your sources.
    pub async fn rejoin(&self) -> Result<(), TgCallsError> {
        self.ask(Command::Rejoin).await
    }

    /// Removes participants from the conference.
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
