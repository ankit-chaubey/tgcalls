use crate::error::TgCallsError;
use ferogram::{tl, Client};
use std::time::{SystemTime, UNIX_EPOCH};

pub async fn send_group_call_message(
    client: &Client,
    call: tl::enums::InputGroupCall,
    text: String,
) -> Result<(), TgCallsError> {
    let random_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0);
    client
        .invoke(&tl::functions::phone::SendGroupCallMessage {
            call,
            random_id,
            message: tl::enums::TextWithEntities::TextWithEntities(tl::types::TextWithEntities {
                text,
                entities: Vec::new(),
            }),
            allow_paid_stars: None,
            send_as: None,
        })
        .await?;
    Ok(())
}

pub async fn send_encrypted_message(
    client: &Client,
    call: tl::enums::InputGroupCall,
    encrypted_message: Vec<u8>,
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::SendGroupCallEncryptedMessage {
            call,
            encrypted_message,
        })
        .await?;
    Ok(())
}
