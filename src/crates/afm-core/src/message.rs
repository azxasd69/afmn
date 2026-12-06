//! Конверт сообщений обмена (раздел 8.1 спецификации) и его подпись.

use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

use crate::crypto::{self, TAG_MESSAGE};
use crate::did;
use crate::error::{Error, Result};
use crate::util::now_rfc3339;

/// Собирает конверт и подписывает его ключом отправителя.
pub fn build(kind: &str, sender: &str, payload: &Value, key: &SigningKey) -> Result<Value> {
    let body = json!({
        "afm": "0.1",
        "type": kind,
        "id": message_id(),
        "sender": sender,
        "created_at": now_rfc3339(),
        "payload": payload,
    });
    let signature = crypto::sign_object(&body, TAG_MESSAGE, sender, key)?;
    let mut envelope = body;
    envelope["signature"] = signature;
    Ok(envelope)
}

/// Проверяет конверт и возвращает тип сообщения и payload.
pub fn verify(envelope: &Value) -> Result<(String, Value)> {
    let object = envelope
        .as_object()
        .ok_or_else(|| Error::Msg("конверт должен быть объектом".into()))?;
    if object.get("afm").and_then(Value::as_str) != Some("0.1") {
        return Err(Error::Msg("afm должен быть 0.1".into()));
    }
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет поля type".into()))?;
    if object
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .is_empty()
    {
        return Err(Error::Msg("нет поля id".into()));
    }
    let sender = object
        .get("sender")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет поля sender".into()))?;
    did::key_from_did(sender)?;
    let payload = object
        .get("payload")
        .cloned()
        .ok_or_else(|| Error::Msg("нет поля payload".into()))?;
    let signature = object
        .get("signature")
        .ok_or_else(|| Error::Msg("нет поля signature".into()))?;
    let mut body = envelope.clone();
    if let Some(map) = body.as_object_mut() {
        map.remove("signature");
    }
    crypto::verify_object(&body, signature, TAG_MESSAGE, sender)?;
    Ok((kind.to_string(), payload))
}

fn message_id() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::getrandom(&mut bytes);
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::did::did_from_key;

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[5u8; 32])
    }

    #[test]
    fn roundtrip_preserves_payload() {
        let key = key();
        let sender = did_from_key(&key.verifying_key());
        let envelope = build("ANNOUNCE", &sender, &json!({"manifest": "bagaaiera"}), &key).unwrap();
        let (kind, payload) = verify(&envelope).expect("конверт");
        assert_eq!(kind, "ANNOUNCE");
        assert_eq!(payload["manifest"], "bagaaiera");
        assert_eq!(envelope["sender"], sender);
    }

    #[test]
    fn tampered_payload_is_rejected() {
        let key = key();
        let sender = did_from_key(&key.verifying_key());
        let mut envelope = build("ANNOUNCE", &sender, &json!({"manifest": "a"}), &key).unwrap();
        envelope["payload"]["manifest"] = json!("b");
        assert!(verify(&envelope).is_err());
    }

    #[test]
    fn unknown_version_is_rejected() {
        let key = key();
        let sender = did_from_key(&key.verifying_key());
        let mut envelope = build("ANNOUNCE", &sender, &json!({}), &key).unwrap();
        envelope["afm"] = json!("0.2");
        assert!(verify(&envelope).is_err());
    }
}
