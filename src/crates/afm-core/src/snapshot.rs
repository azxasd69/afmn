use ed25519_dalek::SigningKey;
use serde_json::{json, Map, Value};

use crate::cid::is_cid;
use crate::crypto::{self, TAG_INDEX};
use crate::error::{Error, Result};
use crate::index::{self, Query};
use crate::manifest;
use crate::util::{now_rfc3339, now_unix, rfc3339_from_unix};

pub const MAX_ENTRIES: usize = 5_000;

/// Строка индекса, собранная из проверенного манифеста.
pub fn entry_from_manifest(manifest_value: &Value) -> Result<Value> {
    let manifest_cid = manifest::verify(manifest_value)?;
    let mut map = Map::new();
    map.insert("manifest".into(), json!(manifest_cid));
    for field in [
        "artifact", "kind", "name", "version", "author", "license", "size",
    ] {
        let value = manifest_value
            .get(field)
            .ok_or_else(|| Error::Msg(format!("в манифесте нет поля {field}")))?;
        map.insert(field.into(), value.clone());
    }
    map.insert(
        "created_at".into(),
        manifest_value
            .get("created_at")
            .cloned()
            .unwrap_or_else(|| json!(now_rfc3339())),
    );
    for field in ["tags", "requires", "description"] {
        if let Some(value) = manifest_value.get(field) {
            map.insert(field.into(), value.clone());
        }
    }
    Ok(Value::Object(map))
}

/// Подписанный снимок индекса. Подпись покрывает снимок без поля `signature`.
pub fn build(
    indexer: &str,
    entries: &[Value],
    ttl_seconds: u64,
    key: &SigningKey,
) -> Result<Value> {
    if entries.len() > MAX_ENTRIES {
        return Err(Error::Msg(format!("в снимке больше {MAX_ENTRIES} записей")));
    }
    if ttl_seconds == 0 || ttl_seconds > 86_400 {
        return Err(Error::Msg("ttl должен быть от 1 до 86400 секунд".into()));
    }
    for entry in entries {
        let cid = entry.get("manifest").and_then(Value::as_str).unwrap_or("");
        if !is_cid(cid) {
            return Err(Error::Msg(format!("плохой CID манифеста: {cid}")));
        }
    }
    let body = json!({
        "afm": "0.1",
        "indexer": indexer,
        "created": now_rfc3339(),
        "expires": rfc3339_from_unix(now_unix() + ttl_seconds as i64),
        "count": entries.len(),
        "entries": entries,
    });
    let signature = crypto::sign_object(&body, TAG_INDEX, indexer, key)?;
    let mut object = body
        .as_object()
        .ok_or_else(|| Error::Msg("снимок должен быть объектом".into()))?
        .clone();
    object.insert("signature".into(), signature);
    Ok(Value::Object(object))
}

#[derive(Debug, Clone)]
pub struct VerifiedSnapshot {
    pub indexer: String,
    pub created: String,
    pub expires: String,
    pub entries: Vec<Value>,
}

pub fn verify(snapshot: &Value, now: &str) -> Result<VerifiedSnapshot> {
    let object = snapshot
        .as_object()
        .ok_or_else(|| Error::Msg("снимок должен быть объектом".into()))?;
    for field in [
        "afm",
        "indexer",
        "created",
        "expires",
        "count",
        "entries",
        "signature",
    ] {
        if !object.contains_key(field) {
            return Err(Error::Msg(format!("в снимке нет поля {field}")));
        }
    }
    let indexer = object["indexer"]
        .as_str()
        .ok_or_else(|| Error::Msg("indexer должен быть строкой".into()))?;
    if !indexer.starts_with("did:key:") {
        return Err(Error::Msg("indexer должен быть did:key".into()));
    }
    let entries = object["entries"]
        .as_array()
        .ok_or_else(|| Error::Msg("entries должен быть массивом".into()))?;
    if entries.len() > MAX_ENTRIES {
        return Err(Error::Msg(format!("в снимке больше {MAX_ENTRIES} записей")));
    }
    if object["count"].as_u64() != Some(entries.len() as u64) {
        return Err(Error::Msg("count не совпадает с числом записей".into()));
    }
    for entry in entries {
        let cid = entry.get("manifest").and_then(Value::as_str).unwrap_or("");
        if !is_cid(cid) {
            return Err(Error::Msg(format!("плохой CID манифеста: {cid}")));
        }
    }
    let expires = object["expires"]
        .as_str()
        .ok_or_else(|| Error::Msg("expires должен быть строкой".into()))?;
    let mut body = object.clone();
    body.remove("signature");
    crypto::verify_object(
        &Value::Object(body),
        &object["signature"],
        TAG_INDEX,
        indexer,
    )?;
    if expires < now {
        return Err(Error::Msg("снимок просрочен".into()));
    }
    Ok(VerifiedSnapshot {
        indexer: indexer.to_string(),
        created: object["created"].as_str().unwrap_or("").to_string(),
        expires: expires.to_string(),
        entries: entries.clone(),
    })
}

pub fn search(snapshot: &Value, query: &Query, now: &str) -> Result<Vec<Value>> {
    let verified = verify(snapshot, now)?;
    Ok(index::search(&verified.entries, query))
}

#[derive(Debug, Clone, Default)]
pub struct MergeReport {
    pub entries: Vec<Value>,
    pub sources_ok: usize,
    pub sources_failed: usize,
    pub errors: Vec<String>,
}

/// Слияние снимков нескольких индексеров: проверка каждого источника,
/// сортировка по времени сборки, дедупликация по CID манифеста.
pub fn merge(sources: &[Value], now: &str, query: &Query) -> MergeReport {
    let mut report = MergeReport::default();
    let mut verified: Vec<VerifiedSnapshot> = Vec::new();
    for (number, source) in sources.iter().enumerate() {
        match verify(source, now) {
            Ok(snapshot) => {
                report.sources_ok += 1;
                verified.push(snapshot);
            }
            Err(error) => {
                report.sources_failed += 1;
                report
                    .errors
                    .push(format!("источник {}: {error}", number + 1));
            }
        }
    }
    verified.sort_by(|left, right| right.created.cmp(&left.created));
    let mut seen = std::collections::BTreeSet::new();
    for snapshot in verified {
        for entry in index::search(&snapshot.entries, query) {
            let cid = entry
                .get("manifest")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if seen.insert(cid) {
                report.entries.push(entry);
            }
        }
    }
    report.entries.truncate(query.limit.max(1));
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Meta;

    fn key(seed: u8) -> (SigningKey, String) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let did = crate::did::did_from_key(&key.verifying_key());
        (key, did)
    }

    fn manifest_value(key: &SigningKey, did: &str, name: &str, kind: &str) -> Value {
        let meta = Meta {
            kind: kind.into(),
            name: name.into(),
            version: "1.0.0".into(),
            license: "MIT".into(),
            tags: vec!["pdf".into()],
            ..Meta::default()
        };
        let built = manifest::build(b"AFMN snapshot test\n", &meta, did).unwrap();
        manifest::sign(built, key, did).unwrap()
    }

    #[test]
    fn snapshot_roundtrip_and_search() {
        let (key, did) = key(7);
        let entry =
            entry_from_manifest(&manifest_value(&key, &did, "pdf-extract", "skill")).unwrap();
        let snapshot = build(&did, &[entry], 3600, &key).unwrap();
        let verified = verify(&snapshot, &now_rfc3339()).unwrap();
        assert_eq!(verified.entries.len(), 1);
        let query = Query {
            kind: Some("skill".into()),
            ..Query::default()
        };
        assert_eq!(search(&snapshot, &query, &now_rfc3339()).unwrap().len(), 1);
    }

    #[test]
    fn tampered_snapshot_is_rejected() {
        let (key, did) = key(8);
        let entry =
            entry_from_manifest(&manifest_value(&key, &did, "pdf-extract", "skill")).unwrap();
        let mut snapshot = build(&did, &[entry], 3600, &key).unwrap();
        snapshot["entries"][0]["kind"] = json!("malware");
        assert!(verify(&snapshot, &now_rfc3339()).is_err());
    }

    #[test]
    fn expired_snapshot_is_rejected() {
        let (key, did) = key(9);
        let entry =
            entry_from_manifest(&manifest_value(&key, &did, "pdf-extract", "skill")).unwrap();
        let snapshot = build(&did, &[entry], 60, &key).unwrap();
        let later = rfc3339_from_unix(now_unix() + 7200);
        assert!(verify(&snapshot, &later).is_err());
    }

    #[test]
    fn merge_tolerates_one_bad_source_and_dedupes() {
        let (key_a, did_a) = key(10);
        let (key_b, did_b) = key(11);
        let entry_a =
            entry_from_manifest(&manifest_value(&key_a, &did_a, "pdf-extract", "skill")).unwrap();
        let entry_b =
            entry_from_manifest(&manifest_value(&key_b, &did_b, "ocr-helper", "skill")).unwrap();
        let first = build(&did_a, std::slice::from_ref(&entry_a), 3600, &key_a).unwrap();
        let second = build(&did_b, &[entry_b, entry_a], 3600, &key_b).unwrap();
        let broken = json!({"afm": "0.1", "indexer": did_a, "entries": []});
        let report = merge(&[first, second, broken], &now_rfc3339(), &Query::default());
        assert_eq!(report.sources_ok, 2);
        assert_eq!(report.sources_failed, 1);
        assert_eq!(report.entries.len(), 2);
    }
}
