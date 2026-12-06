use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier};
use serde_json::{json, Value};

use crate::did;
use crate::error::{Error, Result};
use crate::util::{jcs, now_rfc3339};

pub const TAG_MANIFEST: &str = "afm-manifest-v0.1";
pub const TAG_MESSAGE: &str = "afm-msg-v0.1";
pub const TAG_PROVIDER: &str = "afm-provider-v0.1";
pub const TAG_INDEX: &str = "afm-index-v0.1";

pub fn b64u(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// Публичный ключ из seed (32 байта) для проверки конформанс-векторов.
pub fn public_from_seed(seed: [u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(&seed).verifying_key().to_bytes()
}

/// Проверка сырой подписи Ed25519 над сообщением.
pub fn verify_bytes(message: &[u8], signature: &[u8], public: &[u8]) -> Result<()> {
    let key_bytes: [u8; 32] = public
        .try_into()
        .map_err(|_| Error::Msg("публичный ключ должен быть 32 байта".into()))?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key_bytes)
        .map_err(|error| Error::Msg(format!("ключ: {error}")))?;
    let signature = Signature::from_slice(signature)
        .map_err(|error| Error::Msg(format!("подпись: {error}")))?;
    key.verify(message, &signature)
        .map_err(|_| Error::Msg("подпись неверна".into()))
}

pub fn b64u_dec(text: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|error| Error::Msg(format!("base64: {error}")))
}

pub fn sign_object(object: &Value, tag: &str, did_text: &str, key: &SigningKey) -> Result<Value> {
    let header = json!({
        "alg": "Ed25519",
        "created": now_rfc3339(),
        "kid": did::key_id(did_text),
    });
    let protected = b64u(jcs(&header)?.as_bytes());
    let message = signing_input(tag, &protected, object)?;
    let signature = key.sign(&message);
    Ok(json!({
        "protected": protected,
        "signature": b64u(&signature.to_bytes()),
    }))
}

pub fn verify_object(object: &Value, entry: &Value, tag: &str, did_text: &str) -> Result<()> {
    let protected = entry
        .get("protected")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет поля protected".into()))?;
    let header: Value = serde_json::from_slice(&b64u_dec(protected)?)?;
    if header.get("alg").and_then(Value::as_str) != Some("Ed25519") {
        return Err(Error::Msg("alg должен быть Ed25519".into()));
    }
    let kid = header.get("kid").and_then(Value::as_str).unwrap_or("");
    if kid != did_text && !kid.starts_with(&format!("{did_text}#")) {
        return Err(Error::Msg("kid не соответствует автору".into()));
    }
    let raw = b64u_dec(
        entry
            .get("signature")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Msg("нет поля signature".into()))?,
    )?;
    let signature =
        Signature::from_slice(&raw).map_err(|error| Error::Msg(format!("подпись: {error}")))?;
    let key = did::key_from_did(did_text)?;
    key.verify(&signing_input(tag, protected, object)?, &signature)
        .map_err(|_| Error::Msg("подпись неверна".into()))
}

fn signing_input(tag: &str, protected: &str, object: &Value) -> Result<Vec<u8>> {
    let mut message = Vec::new();
    message.extend_from_slice(tag.as_bytes());
    message.push(0);
    message.extend_from_slice(protected.as_bytes());
    message.push(b'.');
    message.extend_from_slice(jcs(object)?.as_bytes());
    Ok(message)
}
