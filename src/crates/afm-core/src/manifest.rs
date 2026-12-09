use ed25519_dalek::SigningKey;
use serde_json::{json, Map, Value};

use crate::chunk;
use crate::cid::{self, is_cid};
use crate::crypto::{self, TAG_MANIFEST};
use crate::error::{Error, Result};
use crate::util::{jcs, now_rfc3339};

pub const CHUNK_SIZE: u64 = 262_144;

const REQUIRED: [&str; 13] = [
    "afm",
    "artifact",
    "kind",
    "name",
    "version",
    "media_type",
    "size",
    "chunk_root",
    "chunk_size",
    "license",
    "author",
    "created_at",
    "signatures",
];

#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub kind: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub media_type: String,
    pub homepage: Option<String>,
}

pub fn build(data: &[u8], meta: &Meta, author: &str) -> Result<Value> {
    build_from(
        data.len() as u64,
        &chunk::root_hex(data),
        &cid::cid_raw(data),
        meta,
        author,
    )
}

/// Собирает манифест по готовым размеру, корню дерева и CID артефакта.
pub fn build_from(
    size: u64,
    chunk_root: &str,
    artifact: &str,
    meta: &Meta,
    author: &str,
) -> Result<Value> {
    if meta.name.trim().is_empty() {
        return Err(Error::Msg("нужно имя артефакта".into()));
    }
    if meta.kind.trim().is_empty() {
        return Err(Error::Msg("нужен тип артефакта".into()));
    }
    if !is_cid(artifact) {
        return Err(Error::Msg("artifact не похож на CID".into()));
    }
    let root_ok = chunk_root.len() == 64
        && chunk_root
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !root_ok {
        return Err(Error::Msg(
            "chunk_root должен быть 64 hex в нижнем регистре".into(),
        ));
    }
    let media_type = if meta.media_type.trim().is_empty() {
        "application/octet-stream".to_string()
    } else {
        meta.media_type.clone()
    };
    let license = if meta.license.trim().is_empty() {
        "unknown".to_string()
    } else {
        meta.license.clone()
    };
    let mut map = Map::new();
    map.insert("afm".into(), json!("0.1"));
    map.insert("artifact".into(), json!(artifact));
    map.insert("kind".into(), json!(meta.kind.as_str()));
    map.insert("name".into(), json!(meta.name.as_str()));
    map.insert("version".into(), json!(meta.version.as_str()));
    map.insert("media_type".into(), json!(media_type));
    map.insert("size".into(), json!(size));
    map.insert("chunk_root".into(), json!(chunk_root));
    map.insert("chunk_size".into(), json!(CHUNK_SIZE));
    map.insert("license".into(), json!(license));
    map.insert("author".into(), json!(author));
    map.insert("created_at".into(), json!(now_rfc3339()));
    map.insert("access".into(), json!("public"));
    if let Some(description) = meta
        .description
        .as_ref()
        .filter(|text| !text.trim().is_empty())
    {
        map.insert("description".into(), json!(description));
    }
    if !meta.tags.is_empty() {
        map.insert("tags".into(), json!(meta.tags));
    }
    if let Some(homepage) = meta
        .homepage
        .as_ref()
        .filter(|text| !text.trim().is_empty())
    {
        map.insert("homepage".into(), json!(homepage));
    }
    Ok(Value::Object(map))
}

pub fn sign(mut manifest: Value, key: &SigningKey, author: &str) -> Result<Value> {
    let signature = crypto::sign_object(&manifest, TAG_MANIFEST, author, key)?;
    let object = manifest
        .as_object_mut()
        .ok_or_else(|| Error::Msg("манифест должен быть JSON-объектом".into()))?;
    object.insert("signatures".into(), Value::Array(vec![signature]));
    Ok(manifest)
}

pub fn verify(manifest: &Value) -> Result<String> {
    let object = manifest
        .as_object()
        .ok_or_else(|| Error::Msg("манифест должен быть JSON-объектом".into()))?;
    for field in REQUIRED {
        if !object.contains_key(field) {
            return Err(Error::Msg(format!("нет обязательного поля: {field}")));
        }
    }
    let signatures = object
        .get("signatures")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .ok_or_else(|| Error::Msg("нет подписи".into()))?;
    let author = object
        .get("author")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Msg("author должен быть строкой".into()))?;
    let mut body = object.clone();
    body.remove("signatures");
    crypto::verify_object(&Value::Object(body), &signatures[0], TAG_MANIFEST, author)?;

    if object.get("chunk_size").and_then(Value::as_u64) != Some(CHUNK_SIZE) {
        return Err(Error::Msg("chunk_size должен быть 262144".into()));
    }
    let root = object
        .get("chunk_root")
        .and_then(Value::as_str)
        .unwrap_or("");
    let root_ok = root.len() == 64
        && root
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !root_ok {
        return Err(Error::Msg(
            "chunk_root должен быть 64 hex в нижнем регистре".into(),
        ));
    }
    let artifact = object.get("artifact").and_then(Value::as_str).unwrap_or("");
    if !is_cid(artifact) {
        return Err(Error::Msg("artifact не похож на CID".into()));
    }
    Ok(cid::cid_json(jcs(manifest)?.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    fn signed(data: &[u8]) -> Value {
        let key = SigningKey::from_bytes(&[9u8; 32]);
        let author = crate::did::did_from_key(&key.verifying_key());
        let meta = Meta {
            kind: "document".into(),
            name: "sample".into(),
            version: "1.0.0".into(),
            license: "MIT".into(),
            ..Meta::default()
        };
        let manifest = build(data, &meta, &author).unwrap();
        sign(manifest, &key, &author).unwrap()
    }

    #[test]
    fn roundtrip_verify() {
        let manifest = signed(b"afm");
        let cid = verify(&manifest).unwrap();
        assert!(cid.starts_with("bagaai"));
    }

    #[test]
    fn build_from_matches_build() {
        let data = b"stream-build";
        let meta = Meta {
            kind: "document".into(),
            name: "sample".into(),
            version: "1.0.0".into(),
            license: "MIT".into(),
            ..Meta::default()
        };
        let artifact = crate::cid::cid_raw(data);
        let root = crate::chunk::root_hex(data);
        let direct = build(data, &meta, "did:key:zTest").unwrap();
        let streamed =
            build_from(data.len() as u64, &root, &artifact, &meta, "did:key:zTest").unwrap();
        for field in [
            "afm",
            "artifact",
            "kind",
            "name",
            "version",
            "media_type",
            "size",
            "chunk_root",
            "chunk_size",
            "license",
            "access",
        ] {
            assert_eq!(direct[field], streamed[field], "{field}");
        }
    }

    #[test]
    fn tampered_body_is_rejected() {
        let mut manifest = signed(b"afm");
        manifest["description"] = json!("подмена");
        assert!(verify(&manifest).is_err());
    }
}
