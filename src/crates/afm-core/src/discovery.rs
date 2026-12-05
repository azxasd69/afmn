use ed25519_dalek::SigningKey;
use serde_json::{json, Map, Value};

use crate::cid::is_cid;
use crate::crypto::{self, TAG_PROVIDER};
use crate::error::{Error, Result};
use crate::util::{now_unix, rfc3339_from_unix};

/// Подписанная запись провайдера: узел может отдать CID по указанным транспортам.
pub fn build(
    cid: &str,
    transports: &[String],
    ttl_seconds: u64,
    provider: &str,
    key: &SigningKey,
) -> Result<Value> {
    if !is_cid(cid) {
        return Err(Error::Msg("cid должен быть CID артефакта".into()));
    }
    if transports.is_empty() {
        return Err(Error::Msg("нужен хотя бы один транспорт".into()));
    }
    for transport in transports {
        if !is_transport(transport) {
            return Err(Error::Msg(format!(
                "неподдерживаемый транспорт: {transport}"
            )));
        }
    }
    if ttl_seconds == 0 || ttl_seconds > 86_400 {
        return Err(Error::Msg("ttl должен быть от 1 до 86400 секунд".into()));
    }
    let mut map = Map::new();
    map.insert("afm".into(), json!("0.1"));
    map.insert("cid".into(), json!(cid));
    map.insert("provider".into(), json!(provider));
    map.insert("transports".into(), json!(transports));
    map.insert(
        "expires".into(),
        json!(rfc3339_from_unix(now_unix() + ttl_seconds as i64)),
    );
    let body = Value::Object(map);
    let signature = crypto::sign_object(&body, TAG_PROVIDER, provider, key)?;
    let mut record = body
        .as_object()
        .ok_or_else(|| Error::Msg("запись должна быть объектом".into()))?
        .clone();
    record.insert("signature".into(), signature);
    Ok(Value::Object(record))
}

#[derive(Debug, Clone)]
pub struct Verified {
    pub cid: String,
    pub provider: String,
    pub expires: String,
}

/// Проверка записи и срока действия. Время сравнивается как RFC 3339 UTC,
/// такие строки сортируются лексикографически.
pub fn verify(record: &Value, now: &str) -> Result<Verified> {
    let object = record
        .as_object()
        .ok_or_else(|| Error::Msg("запись должна быть объектом".into()))?;
    for field in [
        "afm",
        "cid",
        "provider",
        "transports",
        "expires",
        "signature",
    ] {
        if !object.contains_key(field) {
            return Err(Error::Msg(format!("нет поля {field}")));
        }
    }
    let cid = object["cid"]
        .as_str()
        .ok_or_else(|| Error::Msg("cid должен быть строкой".into()))?;
    if !is_cid(cid) {
        return Err(Error::Msg("cid не похож на CID".into()));
    }
    let provider = object["provider"]
        .as_str()
        .ok_or_else(|| Error::Msg("provider должен быть строкой".into()))?;
    let transports = object["transports"]
        .as_array()
        .ok_or_else(|| Error::Msg("transports должен быть массивом".into()))?;
    if transports.is_empty() {
        return Err(Error::Msg("нужен хотя бы один транспорт".into()));
    }
    for transport in transports {
        let text = transport
            .as_str()
            .ok_or_else(|| Error::Msg("транспорт должен быть строкой".into()))?;
        if !is_transport(text) {
            return Err(Error::Msg(format!("неподдерживаемый транспорт: {text}")));
        }
    }
    let expires = object["expires"]
        .as_str()
        .ok_or_else(|| Error::Msg("expires должен быть строкой".into()))?;
    if expires.len() != 20 || !expires.ends_with('Z') {
        return Err(Error::Msg("expires должен быть RFC 3339 UTC".into()));
    }
    let mut body = object.clone();
    body.remove("signature");
    crypto::verify_object(
        &Value::Object(body),
        &object["signature"],
        TAG_PROVIDER,
        provider,
    )?;
    if expires < now {
        return Err(Error::Msg("запись провайдера просрочена".into()));
    }
    Ok(Verified {
        cid: cid.to_string(),
        provider: provider.to_string(),
        expires: expires.to_string(),
    })
}

fn is_transport(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("magnet:")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::now_rfc3339;

    fn key() -> (SigningKey, String) {
        let key = SigningKey::from_bytes(&[5u8; 32]);
        let did = crate::did::did_from_key(&key.verifying_key());
        (key, did)
    }

    #[test]
    fn roundtrip_verify() {
        let (key, did) = key();
        let record = build(
            "bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4",
            &["https://example.org/blob".to_string()],
            3600,
            &did,
            &key,
        )
        .unwrap();
        let verified = verify(&record, &now_rfc3339()).unwrap();
        assert_eq!(verified.provider, did);
    }

    #[test]
    fn tampered_record_is_rejected() {
        let (key, did) = key();
        let mut record = build(
            "bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4",
            &["https://example.org/blob".to_string()],
            3600,
            &did,
            &key,
        )
        .unwrap();
        record["transports"] = json!(["https://evil.example/blob"]);
        assert!(verify(&record, &now_rfc3339()).is_err());
    }

    #[test]
    fn expired_record_is_rejected() {
        let (key, did) = key();
        let record = build(
            "bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4",
            &["https://example.org/blob".to_string()],
            60,
            &did,
            &key,
        )
        .unwrap();
        let later = rfc3339_from_unix(now_unix() + 3600);
        assert!(verify(&record, &later).is_err());
    }
}
