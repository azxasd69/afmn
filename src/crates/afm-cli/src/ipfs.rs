//! Адаптер IPFS DHT: провайдеры CID через libp2p Kademlia.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use futures::StreamExt;
use libp2p::kad::store::MemoryStore;
use libp2p::kad::{self, Event as KadEvent, QueryResult};
use libp2p::multiaddr::Protocol;
use libp2p::swarm::SwarmEvent;
use libp2p::{identify, noise, tcp, yamux, Multiaddr, PeerId, Swarm, SwarmBuilder};

/// Публичные bootstrap-узлы IPFS.
pub const BOOTSTRAP: [&str; 2] = [
    "/dnsaddr/bootstrap.libp2p.io/p2p/QmNnooDu7bfjPFoTZYxMNLWUQJyrVwtbZg5gBMjTezGAJN",
    "/dnsaddr/bootstrap.libp2p.io/p2p/QmQCU2EcMqAqQPR2i9bChDtGNJchTbq5TbXJJ16u19uLTa",
];

#[derive(libp2p::swarm::NetworkBehaviour)]
struct Behaviour {
    kad: kad::Behaviour<MemoryStore>,
    identify: identify::Behaviour,
}

fn build(listen: &[Multiaddr]) -> Result<Swarm<Behaviour>> {
    let mut swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )?
        .with_dns()?
        .with_behaviour(|key| {
            let peer = key.public().to_peer_id();
            let store = MemoryStore::new(peer);
            let mut kad = kad::Behaviour::new(peer, store);
            kad.set_mode(Some(kad::Mode::Server));
            let identify = identify::Behaviour::new(identify::Config::new(
                "afm/0.1.0".to_string(),
                key.public(),
            ));
            Ok(Behaviour { kad, identify })
        })?
        .with_swarm_config(|config| config.with_idle_connection_timeout(Duration::from_secs(120)))
        .build();
    if listen.is_empty() {
        swarm.listen_on("/ip4/127.0.0.1/tcp/0".parse()?)?;
    } else {
        for address in listen {
            swarm.listen_on(address.clone())?;
        }
    }
    Ok(swarm)
}

fn peer_of(address: &Multiaddr) -> Option<PeerId> {
    address.iter().find_map(|protocol| match protocol {
        Protocol::P2p(peer) => Some(peer),
        _ => None,
    })
}

fn connect(swarm: &mut Swarm<Behaviour>, peers: &[Multiaddr]) {
    for address in peers {
        if let Some(peer) = peer_of(address) {
            swarm
                .behaviour_mut()
                .kad
                .add_address(&peer, address.clone());
        }
        if let Err(error) = swarm.dial(address.clone()) {
            println!("ошибка подключения {address}: {error}");
        }
    }
}

fn local_peer(swarm: &Swarm<Behaviour>) -> PeerId {
    *swarm.local_peer_id()
}

async fn next_event(
    swarm: &mut Swarm<Behaviour>,
    wait: Duration,
) -> Option<SwarmEvent<BehaviourEvent>> {
    match tokio::time::timeout(wait, swarm.next()).await {
        Ok(Some(event)) => Some(event),
        _ => None,
    }
}

/// Объявляет CID провайдером и держит узел открытым указанное время.
pub fn provide(
    cid: &str,
    listen: Vec<Multiaddr>,
    peers: Vec<Multiaddr>,
    seconds: u64,
) -> Result<()> {
    let multihash =
        afm_core::cid::multihash(cid).ok_or_else(|| anyhow!("CID не разобран: {cid}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let mut swarm = build(&listen)?;
        let local = local_peer(&swarm);
        println!("узел: {local}");
        connect(&mut swarm, &peers);
        let key = kad::RecordKey::new(&multihash);
        swarm.behaviour_mut().kad.start_providing(key)?;
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let mut announced = false;
        while Instant::now() < deadline {
            let wait = deadline.saturating_duration_since(Instant::now());
            let event = match next_event(&mut swarm, wait).await {
                Some(event) => event,
                None => break,
            };
            match event {
                SwarmEvent::NewListenAddr { address, .. } => {
                    println!("слушаю: {address}/p2p/{local}");
                }
                SwarmEvent::Behaviour(BehaviourEvent::Kad(KadEvent::OutboundQueryProgressed {
                    result: QueryResult::StartProviding(Ok(_)),
                    ..
                })) => {
                    if !announced {
                        println!("провайдер объявлен: {cid}");
                        announced = true;
                    }
                }
                SwarmEvent::Behaviour(BehaviourEvent::Kad(KadEvent::OutboundQueryProgressed {
                    result: QueryResult::StartProviding(Err(error)),
                    ..
                })) => {
                    return Err(anyhow!("не удалось объявить провайдера: {error:?}"));
                }
                _ => {}
            }
        }
        if !announced {
            return Err(anyhow!("провайдер не объявлен за {seconds} с"));
        }
        Ok(())
    })
}

/// Ищет провайдеров CID и возвращает их в виде `peer` и известных адресов.
pub fn find(
    cid: &str,
    listen: Vec<Multiaddr>,
    peers: Vec<Multiaddr>,
    seconds: u64,
) -> Result<Vec<(String, Vec<String>)>> {
    let multihash =
        afm_core::cid::multihash(cid).ok_or_else(|| anyhow!("CID не разобран: {cid}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let mut swarm = build(&listen)?;
        let local = local_peer(&swarm);
        println!("узел: {local}");
        connect(&mut swarm, &peers);
        let key = kad::RecordKey::new(&multihash);
        swarm.behaviour_mut().kad.get_providers(key);
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let mut found: Vec<(String, Vec<String>)> = Vec::new();
        let mut known: HashMap<PeerId, Vec<String>> = HashMap::new();
        let mut finished = false;
        while Instant::now() < deadline && !finished {
            let wait = deadline.saturating_duration_since(Instant::now());
            let event = match next_event(&mut swarm, wait).await {
                Some(event) => event,
                None => break,
            };
            if std::env::var("AFM_IPFS_DEBUG").is_ok() {
                eprintln!("<- {event:?}");
            }
            if let SwarmEvent::ConnectionEstablished { peer_id, .. } = &event {
                println!("соединение: {peer_id}");
                swarm.behaviour_mut().kad.bootstrap()?;
            }
            if let SwarmEvent::Behaviour(BehaviourEvent::Identify(identify::Event::Received {
                peer_id,
                info,
                ..
            })) = &event
            {
                known.insert(
                    *peer_id,
                    info.listen_addrs
                        .iter()
                        .map(|address| address.to_string())
                        .collect(),
                );
                continue;
            }
            if let SwarmEvent::Behaviour(BehaviourEvent::Kad(KadEvent::OutboundQueryProgressed {
                result,
                ..
            })) = event
            {
                match result {
                    QueryResult::GetProviders(Ok(kad::GetProvidersOk::FoundProviders {
                        providers,
                        ..
                    })) => {
                        for peer in providers {
                            if found.iter().any(|(known, _)| known == &peer.to_string()) {
                                continue;
                            }
                            let addresses = known.get(&peer).cloned().unwrap_or_default();
                            println!("провайдер: {peer}");
                            for address in &addresses {
                                println!("  {address}");
                            }
                            found.push((peer.to_string(), addresses));
                        }
                    }
                    QueryResult::GetProviders(Ok(
                        kad::GetProvidersOk::FinishedWithNoAdditionalRecord { .. },
                    )) => {
                        finished = true;
                    }
                    QueryResult::GetProviders(Err(error)) => {
                        println!("ошибка запроса провайдеров: {error:?}");
                        finished = true;
                    }
                    _ => {}
                }
            }
        }
        Ok(found)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_addresses_parse() {
        for value in BOOTSTRAP {
            let address: Multiaddr = value.parse().expect("bootstrap");
            assert!(peer_of(&address).is_some());
        }
    }
}
