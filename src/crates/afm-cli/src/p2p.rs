//! Привязка обмена к libp2p: протокол `/afm/0.1.0`, конверт сообщения, ANNOUNCE и RECEIPT.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use afm_core::message;
use afm_core::store::Node;
use anyhow::{anyhow, Result};
use futures::StreamExt;
use libp2p::request_response::{self, json, ProtocolSupport};
use libp2p::swarm::{StreamProtocol, SwarmEvent};
use libp2p::{noise, tcp, yamux, Multiaddr, PeerId, Swarm, SwarmBuilder};
use serde_json::{json, Value};

const PROTOCOL: &str = "/afm/0.1.0";

#[derive(libp2p::swarm::NetworkBehaviour)]
struct Behaviour {
    exchange: json::Behaviour<Value, Value>,
}

fn build() -> Result<Swarm<Behaviour>> {
    let swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )?
        .with_dns()?
        .with_behaviour(|_| {
            let config =
                request_response::Config::default().with_request_timeout(Duration::from_secs(20));
            Ok(Behaviour {
                exchange: json::Behaviour::new(
                    [(StreamProtocol::new(PROTOCOL), ProtocolSupport::Full)],
                    config,
                ),
            })
        })?
        .build();
    Ok(swarm)
}

fn peer_of(address: &Multiaddr) -> Option<PeerId> {
    address.iter().find_map(|protocol| match protocol {
        libp2p::multiaddr::Protocol::P2p(peer) => Some(peer),
        _ => None,
    })
}

/// Принимает ANNOUNCE и отвечает RECEIPT; манифест проверяется до записи.
fn handle(node: &Node, did: &str, key: &ed25519_dalek::SigningKey, request: &Value) -> Value {
    let receipt =
        |payload: Value| message::build("RECEIPT", did, &payload, key).unwrap_or(Value::Null);
    let (kind, payload) = match message::verify(request) {
        Ok(value) => value,
        Err(error) => return receipt(json!({"verified": false, "error": error.to_string()})),
    };
    if kind != "ANNOUNCE" {
        return receipt(
            json!({"verified": false, "error": format!("тип {kind} не поддерживается")}),
        );
    }
    let manifest = match payload.get("manifest") {
        Some(value) => value.clone(),
        None => return receipt(json!({"verified": false, "error": "нет manifest"})),
    };
    let cid = match payload.get("cid").and_then(Value::as_str) {
        Some(value) => value.to_string(),
        None => return receipt(json!({"verified": false, "error": "нет cid"})),
    };
    let computed = match afm_core::manifest::verify(&manifest) {
        Ok(value) => value,
        Err(error) => return receipt(json!({"verified": false, "error": error.to_string()})),
    };
    if computed != cid {
        return receipt(json!({"verified": false, "error": "cid_mismatch"}));
    }
    let duplicate = node.load_manifest(&cid).is_ok();
    if !duplicate {
        if let Err(error) = node.save_manifest(&manifest) {
            return receipt(json!({"verified": false, "error": error.to_string()}));
        }
    }
    let sender = request.get("sender").and_then(Value::as_str).unwrap_or("");
    println!(
        "принято: {cid} от {sender}{}",
        if duplicate { " (повтор)" } else { "" }
    );
    receipt(json!({"manifest": cid, "verified": true, "duplicate": duplicate}))
}

pub fn serve(home: PathBuf, listen: Vec<Multiaddr>, seconds: u64) -> Result<()> {
    let node = Node::new(home);
    node.init()?;
    let did = node.did()?;
    let key = node.load_key()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let mut swarm = build()?;
        for address in &listen {
            swarm.listen_on(address.clone())?;
        }
        let local = *swarm.local_peer_id();
        println!("did: {did}");
        println!("узел: {local}");
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            if Instant::now() >= deadline {
                break;
            }
            let wait = deadline.saturating_duration_since(Instant::now());
            let event = match tokio::time::timeout(wait, swarm.next()).await {
                Ok(Some(event)) => event,
                _ => break,
            };
            if std::env::var("AFM_P2P_DEBUG").is_ok() {
                eprintln!("[server] {event:?}");
            }
            match event {
                SwarmEvent::NewListenAddr { address, .. } => {
                    println!("слушаю: {address}/p2p/{local}");
                }
                SwarmEvent::Behaviour(BehaviourEvent::Exchange(
                    request_response::Event::Message {
                        message:
                            request_response::Message::Request {
                                request, channel, ..
                            },
                        ..
                    },
                )) => {
                    let response = handle(&node, &did, &key, &request);
                    let _ = swarm
                        .behaviour_mut()
                        .exchange
                        .send_response(channel, response);
                }
                _ => {}
            }
        }
        Ok(())
    })
}

pub fn send(home: PathBuf, cid: String, peers: Vec<Multiaddr>, seconds: u64) -> Result<()> {
    let node = Node::new(home);
    let manifest = node.load_manifest(&cid)?;
    let did = node.did()?;
    let key = node.load_key()?;
    let payload = json!({"cid": cid, "manifest": manifest, "transports": []});
    let envelope = message::build("ANNOUNCE", &did, &payload, &key)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let mut swarm = build()?;
        let peer = peers
            .iter()
            .find_map(peer_of)
            .ok_or_else(|| anyhow!("в адресе нет /p2p/<peer>"))?;
        for address in &peers {
            swarm.add_peer_address(peer, address.clone());
            if let Err(error) = swarm.dial(address.clone()) {
                println!("ошибка подключения {address}: {error}");
            }
        }
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let mut sent = false;
        loop {
            if Instant::now() >= deadline {
                return Err(anyhow!("нет ответа за {seconds} с"));
            }
            let wait = deadline.saturating_duration_since(Instant::now());
            let event = match tokio::time::timeout(wait, swarm.next()).await {
                Ok(Some(event)) => event,
                _ => return Err(anyhow!("нет ответа за {seconds} с")),
            };
            if std::env::var("AFM_P2P_DEBUG").is_ok() {
                eprintln!("[client] {event:?}");
            }
            match event {
                SwarmEvent::ConnectionEstablished { peer_id, .. } if peer_id == peer && !sent => {
                    swarm
                        .behaviour_mut()
                        .exchange
                        .send_request(&peer, envelope.clone());
                    sent = true;
                }
                SwarmEvent::Behaviour(BehaviourEvent::Exchange(
                    request_response::Event::Message {
                        message: request_response::Message::Response { response, .. },
                        ..
                    },
                )) => {
                    let (kind, payload) = message::verify(&response)?;
                    println!("ответ: {kind} {payload}");
                    return Ok(());
                }
                SwarmEvent::Behaviour(BehaviourEvent::Exchange(
                    request_response::Event::OutboundFailure { error, .. },
                )) => {
                    return Err(anyhow!("обмен не удался: {error:?}"));
                }
                _ => {}
            }
        }
    })
}
