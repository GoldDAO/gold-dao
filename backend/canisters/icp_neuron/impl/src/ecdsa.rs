use ic_cdk::api::call::CallResult;
use ic_cdk::api::management_canister::ecdsa::{
    EcdsaCurve, EcdsaKeyId, EcdsaPublicKeyArgument, SignWithEcdsaArgument,
};
use ic_cdk::api::management_canister::http_request::{
    CanisterHttpRequestArgument, HttpHeader, HttpMethod, TransformContext, TransformFunc,
};
use ic_transport_types::{to_request_id, EnvelopeContent};
use serde::Serialize;
use sha256::sha256;
use tracing::{error, info};
use types::CanisterId;

pub fn get_key_id(is_local_dev_mode: bool) -> EcdsaKeyId {
    let key_name = if is_local_dev_mode {
        "dfx_test_key"
    } else {
        "key_1"
    };

    EcdsaKeyId {
        curve: EcdsaCurve::Secp256k1,
        name: key_name.to_string(),
    }
}

pub async fn get_public_key(key_id: EcdsaKeyId) -> CallResult<Vec<u8>> {
    match ic_cdk::api::management_canister::ecdsa::ecdsa_public_key(EcdsaPublicKeyArgument {
        canister_id: None,
        derivation_path: Vec::new(),
        key_id,
    })
    .await
    {
        Ok((res,)) => Ok(res.public_key),
        Err(error) => {
            error!(?error, "Error calling 'ecdsa_public_key'");
            Err(error)
        }
    }
}

pub struct CanisterEcdsaRequest {
    pub envelope_content: EnvelopeContent,
    pub request_url: String,
    pub public_key: Vec<u8>,
    pub key_id: EcdsaKeyId,
    pub this_canister_id: CanisterId,
}

pub async fn make_canister_call_via_ecdsa(request: CanisterEcdsaRequest) -> Result<String, String> {
    let body =
        match sign_envelope(request.envelope_content, request.public_key, request.key_id).await {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(format!("Failed to sign envelope: {error:?}"));
            }
        };

    let (response,) = ic_cdk::api::management_canister::http_request::http_request(
        CanisterHttpRequestArgument {
            url: request.request_url,
            max_response_bytes: Some(1024 * 1024), // 1 MB
            method: HttpMethod::POST,
            headers: vec![HttpHeader {
                name: "content-type".to_string(),
                value: "application/cbor".to_string(),
            }],
            body: Some(body),
            transform: Some(TransformContext {
                function: TransformFunc::new(
                    request.this_canister_id,
                    "transform_http_response".to_string(),
                ),
                context: Vec::new(),
            }),
        },
        100_000_000_000,
    )
    .await
    .map_err(|error| format!("Failed to make http request: {error:?}"))?;

    interpret_call_response(response.status, response.body)
}

/// The `/api/v2/canister/{id}/call` endpoint answers 202 Accepted when the IC has accepted the
/// signed message for execution. That is all it says: the message may still fail or not be
/// executed at all. Any other status means the message was not accepted.
fn interpret_call_response(status: candid::Nat, body: Vec<u8>) -> Result<String, String> {
    let body = String::from_utf8_lossy(&body).into_owned();
    if status == candid::Nat::from(202u16) {
        Ok(body)
    } else {
        Err(format!(
            "The call was not accepted (HTTP status {status}): {body}"
        ))
    }
}

async fn sign_envelope(
    content: EnvelopeContent,
    public_key: Vec<u8>,
    key_id: EcdsaKeyId,
) -> CallResult<Vec<u8>> {
    let request_id = to_request_id(&content).unwrap();

    let signature = sign(key_id, &request_id.signable()).await?;

    let envelope = Envelope {
        content: content.clone(),
        sender_pubkey: Some(public_key),
        sender_sig: Some(signature.clone()),
    };

    let mut serialized_bytes = Vec::new();
    let mut serializer = serde_cbor::Serializer::new(&mut serialized_bytes);
    serializer.self_describe().unwrap();
    envelope.serialize(&mut serializer).unwrap();

    info!(
        request_id = String::from(request_id),
        signature = hex::encode(signature),
        "Signed envelope"
    );

    Ok(serialized_bytes)
}

async fn sign(key_id: EcdsaKeyId, message: &[u8]) -> CallResult<Vec<u8>> {
    let message_hash = sha256(message);

    match ic_cdk::api::management_canister::ecdsa::sign_with_ecdsa(SignWithEcdsaArgument {
        message_hash: message_hash.to_vec(),
        derivation_path: Vec::new(),
        key_id,
    })
    .await
    {
        Ok(res) => Ok(res.0.signature),
        Err(error) => {
            error!(?error, "Error calling 'sign_with_ecdsa'");
            Err(error)
        }
    }
}

#[derive(Serialize)]
struct Envelope {
    content: EnvelopeContent,
    #[serde(with = "serde_bytes")]
    sender_pubkey: Option<Vec<u8>>,
    #[serde(with = "serde_bytes")]
    sender_sig: Option<Vec<u8>>,
}

// In the following, we register a custom getrandom implementation because
// otherwise getrandom (which is a dependency of k256) fails to compile.
// This is necessary because getrandom by default fails to compile for the
// wasm32-unknown-unknown target (which is required for deploying a canister).
// Our custom implementation always fails, which is sufficient here because
// we only use the k256 crate for converting SEC1 encoding to DER, and such
// conversion does not require any randomness.
getrandom::register_custom_getrandom!(always_fail);
pub fn always_fail(_buf: &mut [u8]) -> Result<(), getrandom::Error> {
    Err(getrandom::Error::UNSUPPORTED)
}

#[cfg(test)]
mod tests {
    use super::interpret_call_response;
    use candid::Nat;

    #[test]
    fn only_202_means_accepted() {
        assert_eq!(
            interpret_call_response(Nat::from(202u16), vec![]),
            Ok(String::new())
        );
        for status in [200u16, 400, 403, 429, 500, 503] {
            let result = interpret_call_response(Nat::from(status), b"some error".to_vec());
            let error = result.expect_err("only 202 is accepted");
            assert!(error.contains(&status.to_string()), "{error}");
            assert!(error.contains("some error"), "{error}");
        }
    }

    #[test]
    fn body_that_is_not_utf8_is_no_trap() {
        let result = interpret_call_response(Nat::from(400u16), vec![0xff, 0xfe, b'x']);
        assert!(result.unwrap_err().contains('x'));
        assert!(interpret_call_response(Nat::from(202u16), vec![0xff]).is_ok());
    }
}
