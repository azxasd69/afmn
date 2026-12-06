//! HTTP-привязка записи: отправка манифеста в индексер по токену.

use afm_core::manifest;
use afm_core::store::Node;
use anyhow::{anyhow, Result};
use serde_json::Value;

use crate::httpc;
use crate::{flag, home};

/// Отправляет манифест в индексер и сверяет ответ с локальным CID.
pub fn cmd_push(args: &[String]) -> Result<()> {
    let cid = args
        .iter()
        .find(|item| !item.starts_with("--") && !item.contains('/') && !item.contains('='))
        .ok_or_else(|| anyhow!("нужен CID манифеста"))?
        .to_string();
    let indexer = flag(args, "--indexer").ok_or_else(|| anyhow!("нужен --indexer URL"))?;
    let token = match (flag(args, "--token"), flag(args, "--token-file")) {
        (Some(token), _) => token.to_string(),
        (_, Some(path)) => std::fs::read_to_string(path)?.trim().to_string(),
        _ => return Err(anyhow!("нужен --token или --token-file")),
    };
    let node = Node::new(home(args));
    let manifest: Value = node.load_manifest(&cid)?;
    let computed = manifest::verify(&manifest)?;
    if computed != cid {
        return Err(anyhow!("cid не совпадает с манифестом: {computed}"));
    }
    let url = format!("{}/v0.1/manifests/{}", indexer.trim_end_matches('/'), cid);
    let body = serde_json::to_vec(&manifest)?;
    let response = httpc::request(
        "PUT",
        &url,
        &[
            ("Content-Type".to_string(), "application/json".to_string()),
            ("X-AFM-Token".to_string(), token),
        ],
        Some(&body),
    )?;
    if !(200..300).contains(&response.status) {
        return Err(anyhow!(
            "индексер ответил {}: {}",
            response.status,
            response.text()
        ));
    }
    println!("принято индексером: {cid}");
    Ok(())
}
