//! Объявления AFMN в Nostr (NIP-01, kind 1063).

use std::path::Path;

use secp256k1::{schnorr, Keypair, SecretKey, XOnlyPublicKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Kind файлового объявления по NIP-94.
pub const KIND_FILE: u64 = 1063;
/// Тег версии протокола в объявлении.
pub const AFM_TAG: &str = "afm";

/// Данные объявления, которые попадают в content и теги.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    pub manifest: String,
    pub artifact: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub license: String,
    pub description: String,
    pub size: u64,
    pub author: String,
    pub tags: Vec<String>,
}

impl Announcement {
    pub fn from_manifest(manifest: &Value) -> Result<Self> {
        let field = |name: &str| {
            manifest
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| Error::Msg(format!("в манифесте нет поля {name}")))
        };
        let tags = manifest
            .get("tags")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            manifest: crate::manifest::verify(manifest)?,
            artifact: field("artifact")?,
            name: field("name")?,
            version: field("version")?,
            kind: field("kind")?,
            license: field("license")?,
            description: manifest
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            size: manifest.get("size").and_then(Value::as_u64).unwrap_or(0),
            author: field("author")?,
            tags,
        })
    }

    pub fn content(&self) -> Value {
        json!({
            "afm": "0.1",
            "manifest": self.manifest,
            "artifact": self.artifact,
            "name": self.name,
            "version": self.version,
            "kind": self.kind,
            "license": self.license,
            "description": self.description,
            "size": self.size,
            "author": self.author,
            "tags": self.tags,
        })
    }

    pub fn tags(&self) -> Vec<Vec<String>> {
        let mut tags = vec![
            vec!["t".to_string(), "afm".to_string()],
            vec!["t".to_string(), "afm-0.1".to_string()],
            vec![AFM_TAG.to_string(), "0.1".to_string()],
            vec!["manifest".to_string(), self.manifest.clone()],
            vec!["artifact".to_string(), self.artifact.clone()],
            vec!["kind".to_string(), self.kind.clone()],
            vec!["license".to_string(), self.license.clone()],
            vec!["name".to_string(), self.name.clone()],
            vec!["version".to_string(), self.version.clone()],
        ];
        for tag in &self.tags {
            tags.push(vec!["t".to_string(), tag.clone()]);
        }
        tags
    }

    pub fn from_content(value: &Value) -> Result<Self> {
        if value.get("afm").and_then(Value::as_str) != Some("0.1") {
            return Err(Error::Msg("не объявление AFM 0.1".into()));
        }
        let field = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| Error::Msg(format!("в объявлении нет поля {name}")))
        };
        Ok(Self {
            manifest: field("manifest")?,
            artifact: field("artifact")?,
            name: field("name")?,
            version: field("version")?,
            kind: field("kind")?,
            license: field("license")?,
            description: value
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            size: value.get("size").and_then(Value::as_u64).unwrap_or(0),
            author: field("author")?,
            tags: value
                .get("tags")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

/// Канонический JSON события по NIP-01: `[0, pubkey, created_at, kind, tags, content]`.
pub fn event_json(
    pubkey: &str,
    created_at: u64,
    kind: u64,
    tags: &[Vec<String>],
    content: &str,
) -> String {
    let tags = Value::Array(
        tags.iter()
            .map(|tag| Value::Array(tag.iter().map(|item| Value::String(item.clone())).collect()))
            .collect(),
    );
    serde_json::to_string(&json!([0, pubkey, created_at, kind, tags, content])).unwrap_or_default()
}

pub fn event_id(
    pubkey: &str,
    created_at: u64,
    kind: u64,
    tags: &[Vec<String>],
    content: &str,
) -> [u8; 32] {
    let text = event_json(pubkey, created_at, kind, tags, content);
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.finalize().into()
}

/// Публичный ключ в hex (x-only, 32 байта).
pub fn public_key_hex(secret: &SecretKey) -> String {
    let keypair = Keypair::from_secret_key(secret);
    let (xonly, _) = keypair.x_only_public_key();
    hex::encode(xonly.to_byte_array())
}

/// Событие с подписью Schnorr.
pub fn build_event(secret: &SecretKey, created_at: u64, announcement: &Announcement) -> Value {
    let keypair = Keypair::from_secret_key(secret);
    let (xonly, _) = keypair.x_only_public_key();
    let pubkey = hex::encode(xonly.to_byte_array());
    let tags = announcement.tags();
    let content = announcement.content().to_string();
    let id = event_id(&pubkey, created_at, KIND_FILE, &tags, &content);
    let signature = schnorr::sign_no_aux_rand(&id, &keypair);
    json!({
        "id": hex::encode(id),
        "pubkey": pubkey,
        "created_at": created_at,
        "kind": KIND_FILE,
        "tags": tags,
        "content": content,
        "sig": hex::encode(signature.to_byte_array()),
    })
}

/// Проверка подписи и идентификатора события.
pub fn verify_event(event: &Value) -> Result<()> {
    let id = event
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет id".into()))?;
    let pubkey = event
        .get("pubkey")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет pubkey".into()))?;
    let created_at = event
        .get("created_at")
        .and_then(Value::as_u64)
        .ok_or_else(|| Error::Msg("нет created_at".into()))?;
    let kind = event
        .get("kind")
        .and_then(Value::as_u64)
        .ok_or_else(|| Error::Msg("нет kind".into()))?;
    let content = event
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет content".into()))?;
    let sig = event
        .get("sig")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("нет sig".into()))?;
    let tags: Vec<Vec<String>> = event
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|tag| {
                    tag.as_array()
                        .map(|parts| {
                            parts
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let computed = event_id(pubkey, created_at, kind, &tags, content);
    if hex::encode(computed) != id {
        return Err(Error::Msg("id события не совпадает".into()));
    }
    let pubkey_bytes = hex::decode(pubkey).map_err(|_| Error::Msg("pubkey не hex".into()))?;
    let pubkey_array: [u8; 32] = pubkey_bytes
        .try_into()
        .map_err(|_| Error::Msg("pubkey не 32 байта".into()))?;
    let xonly = XOnlyPublicKey::from_byte_array(pubkey_array)
        .map_err(|_| Error::Msg("pubkey не x-only".into()))?;
    let sig_bytes = hex::decode(sig).map_err(|_| Error::Msg("sig не hex".into()))?;
    let sig_array: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| Error::Msg("sig не 64 байта".into()))?;
    let signature = schnorr::Signature::from_byte_array(sig_array);
    schnorr::verify(&signature, &computed, &xonly)
        .map_err(|_| Error::Msg("подпись события неверна".into()))
}

/// Загрузка ключа Nostr из `keys/nostr.secp256k1`, создание при отсутствии.
pub fn load_or_create_key(home: &Path) -> Result<SecretKey> {
    let path = home.join("keys").join("nostr.secp256k1");
    if path.exists() {
        let text = std::fs::read_to_string(&path)?;
        let bytes = hex::decode(text.trim()).map_err(|_| Error::Msg("ключ Nostr не hex".into()))?;
        let array: [u8; 32] = bytes
            .try_into()
            .map_err(|_| Error::Msg("ключ Nostr не 32 байта".into()))?;
        return SecretKey::from_secret_bytes(array)
            .map_err(|_| Error::Msg("ключ Nostr неверен".into()));
    }
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| Error::Msg(format!("нет случайности: {error}")))?;
    let secret = SecretKey::from_secret_bytes(bytes)
        .map_err(|_| Error::Msg("не удалось создать ключ Nostr".into()))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, hex::encode(secret.to_secret_bytes()))?;
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Announcement {
        Announcement {
            manifest: "bagaaieracptcih3bkqcfignt2u2ryaxgoj2uy2vuxml4qymymtshwnxav2dq".into(),
            artifact: "bafkreigoihzumqov2mxi5twoza55yyyg32y3b7eruhz45wzlchaweeonaa".into(),
            name: "afm-spec".into(),
            version: "0.1.0".into(),
            kind: "document".into(),
            license: "CC-BY-4.0".into(),
            description: "Спецификация".into(),
            size: 100,
            author: "did:key:z6Mk".into(),
            tags: vec!["spec".into(), "protocol".into()],
        }
    }

    #[test]
    fn event_json_is_canonical() {
        let text = event_json("ab", 1, KIND_FILE, &[vec!["t".into(), "x".into()]], "c");
        assert_eq!(text, r#"[0,"ab",1,1063,[["t","x"]],"c"]"#);
    }

    #[test]
    fn sign_and_verify() {
        let secret = SecretKey::from_secret_bytes([7u8; 32]).unwrap();
        let event = build_event(&secret, 1_700_000_000, &sample());
        verify_event(&event).expect("подпись должна проходить");
    }

    #[test]
    fn tampered_content_is_rejected() {
        let secret = SecretKey::from_secret_bytes([9u8; 32]).unwrap();
        let mut event = build_event(&secret, 1_700_000_000, &sample());
        event["content"] = Value::String("подмена".into());
        assert!(verify_event(&event).is_err());
    }

    #[test]
    fn announcement_roundtrip() {
        let announcement = sample();
        let restored = Announcement::from_content(&announcement.content()).expect("разбор");
        assert_eq!(announcement, restored);
    }

    #[test]
    fn tags_carry_cid_and_protocol() {
        let tags = sample().tags();
        assert!(tags
            .iter()
            .any(|tag| tag == &vec!["afm".to_string(), "0.1".to_string()]));
        assert!(tags.iter().any(|tag| tag[0] == "manifest"));
        assert!(tags
            .iter()
            .any(|tag| tag == &vec!["t".to_string(), "spec".to_string()]));
    }
}
