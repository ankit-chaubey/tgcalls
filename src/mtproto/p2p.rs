use super::{phone_call_reply, PhoneCallState};
use crate::error::TgCallsError;
use ferogram::{tl, Client};

pub async fn get_dh_config(client: &Client) -> Result<tl::types::messages::DhConfig, TgCallsError> {
    match client
        .invoke(&tl::functions::messages::GetDhConfig {
            version: 0,
            random_length: 256,
        })
        .await?
    {
        tl::enums::messages::DhConfig::DhConfig(c) => Ok(c),
        tl::enums::messages::DhConfig::NotModified(_) => Err(TgCallsError::TransportParse(
            "DhConfig not available".into(),
        )),
    }
}

/// Falls back to hardcoded defaults if get_protocol() errors.
pub fn build_protocol() -> Result<tl::enums::PhoneCallProtocol, TgCallsError> {
    let proto = ntgcalls::NTgCalls::get_protocol().unwrap_or_else(|_| ntgcalls::Protocol {
        min_layer: 92,
        max_layer: 92,
        udp_p2p: true,
        udp_reflector: true,
        library_versions: vec!["8.0.0".into(), "9.0.0".into()],
    });
    Ok(tl::enums::PhoneCallProtocol::PhoneCallProtocol(
        tl::types::PhoneCallProtocol {
            udp_p2p: proto.udp_p2p,
            udp_reflector: proto.udp_reflector,
            min_layer: proto.min_layer,
            max_layer: proto.max_layer,
            library_versions: proto.library_versions,
        },
    ))
}

pub fn input_phone_call(id: i64, access_hash: i64) -> tl::enums::InputPhoneCall {
    tl::enums::InputPhoneCall::InputPhoneCall(tl::types::InputPhoneCall { id, access_hash })
}

pub async fn send_p2p_signaling(
    client: &Client,
    peer: tl::enums::InputPhoneCall,
    data: &[u8],
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::SendSignalingData {
            peer,
            data: data.to_vec(),
        })
        .await?;
    Ok(())
}

pub async fn discard_call(
    client: &Client,
    peer: tl::enums::InputPhoneCall,
    duration: i32,
    video: bool,
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::DiscardCall {
            video,
            peer,
            duration,
            reason: tl::enums::PhoneCallDiscardReason::Hangup,
            connection_id: 0,
        })
        .await?;
    Ok(())
}

pub async fn request_call(
    client: &Client,
    user_id: i64,
    access_hash: i64,
    video: bool,
    random_id: i32,
    g_a_hash: Vec<u8>,
) -> Result<PhoneCallState, TgCallsError> {
    let reply = client
        .invoke(&tl::functions::phone::RequestCall {
            video,
            user_id: tl::enums::InputUser::InputUser(tl::types::InputUser {
                user_id,
                access_hash,
            }),
            random_id,
            g_a_hash,
            protocol: build_protocol()?,
        })
        .await?;
    Ok(phone_call_reply(reply))
}

pub async fn confirm_call(
    client: &Client,
    call_id: i64,
    access_hash: i64,
    g_a: Vec<u8>,
    key_fingerprint: i64,
) -> Result<PhoneCallState, TgCallsError> {
    let reply = client
        .invoke(&tl::functions::phone::ConfirmCall {
            peer: input_phone_call(call_id, access_hash),
            g_a,
            key_fingerprint,
            protocol: build_protocol()?,
        })
        .await?;
    Ok(phone_call_reply(reply))
}

pub async fn received_call(
    client: &Client,
    call_id: i64,
    access_hash: i64,
) -> Result<(), TgCallsError> {
    client
        .invoke(&tl::functions::phone::ReceivedCall {
            peer: input_phone_call(call_id, access_hash),
        })
        .await?;
    Ok(())
}

pub async fn accept_call(
    client: &Client,
    call_id: i64,
    access_hash: i64,
    g_b: Vec<u8>,
) -> Result<PhoneCallState, TgCallsError> {
    let reply = client
        .invoke(&tl::functions::phone::AcceptCall {
            peer: input_phone_call(call_id, access_hash),
            g_b,
            protocol: build_protocol()?,
        })
        .await?;
    Ok(phone_call_reply(reply))
}
