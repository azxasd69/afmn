use std::path::PathBuf;

use serde_json::Value;

fn demo_bytes() -> Vec<u8> {
    let unit = b"AFM demo artifact pdf-extract 2.1.0\n";
    let mut data = Vec::new();
    while data.len() < 123_456 {
        data.extend_from_slice(unit);
    }
    data.truncate(123_456);
    data
}

#[test]
fn demo_bytes_match_reference() {
    let data = demo_bytes();
    assert_eq!(data.len(), 123_456);
    assert_eq!(
        afm_core::cid::cid_raw(&data),
        "bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4"
    );
    assert_eq!(
        afm_core::chunk::root_hex(&data),
        "f0528212a7915c1995303c17fbf48a461c4d00a9e72ad1cad8c72a8cd704b4da"
    );
}

#[test]
fn example_manifest_signature_verifies() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../examples/manifest.example.json");
    let text = std::fs::read_to_string(&path).expect("пример манифеста");
    let value: Value = serde_json::from_str(&text).expect("json примера");
    let cid = afm_core::manifest::verify(&value).expect("подпись и CID примера");
    assert!(cid.starts_with("bagaai"), "CID манифеста: {cid}");
}

#[test]
fn tampered_example_is_rejected() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../examples/manifest.example.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    value["description"] = Value::String("подмена".into());
    assert!(afm_core::manifest::verify(&value).is_err());
}

#[test]
fn publish_and_read_roundtrip() {
    let dir = std::env::temp_dir().join(format!("afm-rust-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let node = afm_core::store::Node::new(&dir);
    let did = node.init_with_seed([7u8; 32]).expect("init");
    let key = node.load_key().expect("ключ");
    let meta = afm_core::manifest::Meta {
        kind: "document".into(),
        name: "note".into(),
        version: "0.1.0".into(),
        license: "unknown".into(),
        ..Default::default()
    };
    let data = b"# note\n";
    let manifest = afm_core::manifest::build(data, &meta, &did).expect("build");
    let manifest = afm_core::manifest::sign(manifest, &key, &did).expect("sign");
    let cid = node.save_manifest(&manifest).expect("save");
    let artifact = manifest["artifact"].as_str().unwrap().to_string();
    node.save_blob(&artifact, data).expect("blob");
    let loaded = node.load_manifest(&cid).expect("load");
    assert_eq!(afm_core::manifest::verify(&loaded).unwrap(), cid);
    assert_eq!(node.load_blob(&artifact).unwrap(), data);
    let _ = std::fs::remove_dir_all(&dir);
}
