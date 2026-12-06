use std::path::PathBuf;

use afm_core::{chunk, cid, crypto, util};
use serde_json::Value;

fn vectors() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("tests")
        .join("vectors")
}

fn load(name: &str) -> Value {
    let path = vectors().join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("нет вектора {}: {error}", path.display()));
    serde_json::from_str(&text).expect("вектор должен быть JSON")
}

fn cases(value: &Value) -> Vec<Value> {
    value["cases"].as_array().cloned().unwrap_or_default()
}

#[test]
fn cid_vectors_match() {
    for case in cases(&load("cid.json")) {
        let name = case["name"].as_str().unwrap_or("");
        let data = hex::decode(case["data_hex"].as_str().unwrap_or("")).unwrap();
        assert_eq!(
            cid::cid_raw(&data),
            case["cid_raw"].as_str().unwrap(),
            "cid_raw {name}"
        );
        assert_eq!(
            cid::cid_json(&data),
            case["cid_json"].as_str().unwrap(),
            "cid_json {name}"
        );
    }
}

#[test]
fn jcs_vectors_match() {
    for case in cases(&load("jcs.json")) {
        let name = case["name"].as_str().unwrap_or("");
        let canonical = util::jcs(&case["input"]).unwrap();
        assert_eq!(canonical, case["canonical"].as_str().unwrap(), "jcs {name}");
    }
}

#[test]
fn merkle_vectors_match() {
    for case in cases(&load("merkle.json")) {
        let name = case["name"].as_str().unwrap_or("");
        let length = case["length"].as_u64().unwrap_or(0) as usize;
        let data: Vec<u8> = (0..length).map(|index| (index % 251) as u8).collect();
        assert_eq!(
            chunk::root_hex(&data),
            case["root_hex"].as_str().unwrap(),
            "merkle {name}"
        );
    }
}

#[test]
fn ed25519_vectors_match() {
    for case in cases(&load("ed25519.json")) {
        let name = case["name"].as_str().unwrap_or("");
        let seed: [u8; 32] = hex::decode(case["seed_hex"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let public = crypto::public_from_seed(seed);
        assert_eq!(
            hex::encode(public),
            case["public_hex"].as_str().unwrap(),
            "public {name}"
        );
        let message = hex::decode(case["message_hex"].as_str().unwrap()).unwrap();
        let signature = hex::decode(case["signature_hex"].as_str().unwrap()).unwrap();
        crypto::verify_bytes(&message, &signature, &public).unwrap_or_else(|error| {
            panic!("подпись {name}: {error}");
        });
    }
}
