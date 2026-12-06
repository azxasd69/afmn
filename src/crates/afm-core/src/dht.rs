use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::bencode::{self, Value};
use crate::error::{Error, Result};
use crate::sha1;

/// Публичные точки входа BitTorrent DHT (BEP 5).
pub const BOOTSTRAP: [&str; 3] = [
    "router.bittorrent.com:6881",
    "dht.transmissionbt.com:6881",
    "dht.libtorrent.org:25401",
];

pub const PREFIX: &str = "afmn-v0.1:";

/// Ключ DHT для CID: SHA-1 от префикса протокола и строки CID.
/// Префикс отделяет пространство имён AFMN от информационных хешей BitTorrent.
pub fn infohash(cid: &str) -> [u8; 20] {
    let mut data = PREFIX.as_bytes().to_vec();
    data.extend_from_slice(cid.as_bytes());
    sha1::sha1(&data)
}

pub fn infohash_hex(cid: &str) -> String {
    sha1::hex(&infohash(cid))
}

struct Node {
    id: [u8; 20],
    addr: SocketAddr,
}

impl Clone for Node {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            addr: self.addr,
        }
    }
}

struct Lookup {
    peers: Vec<SocketAddr>,
    tokens: Vec<(SocketAddr, Vec<u8>)>,
}

pub struct Client {
    socket: UdpSocket,
    id: [u8; 20],
    nodes: Vec<Node>,
    timeout: Duration,
    max_queries: usize,
    counter: u64,
}

impl Client {
    pub fn new() -> Result<Self> {
        let socket = UdpSocket::bind("0.0.0.0:0")
            .map_err(|error| Error::Msg(format!("UDP сокет: {error}")))?;
        socket
            .set_read_timeout(Some(Duration::from_millis(1200)))
            .map_err(|error| Error::Msg(format!("таймаут сокета: {error}")))?;
        Ok(Self {
            socket,
            id: random_id(),
            nodes: Vec::new(),
            timeout: Duration::from_millis(1200),
            max_queries: 40,
            counter: 0,
        })
    }

    /// Ограничения на один поиск: таймаут запроса и число опрошенных узлов.
    pub fn set_limits(&mut self, timeout_ms: u64, max_queries: usize) {
        self.timeout = Duration::from_millis(timeout_ms.max(200));
        self.max_queries = max_queries.clamp(1, 40);
    }

    pub fn id_hex(&self) -> String {
        sha1::hex(&self.id)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn bootstrap(&mut self) -> Result<usize> {
        let mut answered = 0;
        for address in BOOTSTRAP {
            let Ok(resolved) = address.to_socket_addrs() else {
                continue;
            };
            for addr in resolved.take(1) {
                if let Ok(nodes) = self.find_node(addr, self.id) {
                    self.add_nodes(nodes);
                    answered += 1;
                }
            }
        }
        if answered == 0 {
            return Err(Error::Msg("ни одна точка входа DHT не ответила".into()));
        }
        Ok(answered)
    }

    pub fn ping(&mut self, addr: SocketAddr) -> Result<()> {
        self.query(addr, "ping", Value::dict())?;
        Ok(())
    }

    pub fn find_node(
        &mut self,
        addr: SocketAddr,
        target: [u8; 20],
    ) -> Result<Vec<([u8; 20], SocketAddr)>> {
        let mut args = Value::dict();
        args.insert("target", Value::Bytes(target.to_vec()));
        let response = self.query(addr, "find_node", args)?;
        Ok(parse_nodes(response.get("nodes")))
    }

    /// Возвращает известные адреса провайдеров для CID.
    pub fn get_peers(&mut self, cid: &str) -> Result<Vec<SocketAddr>> {
        self.ensure_nodes()?;
        let info_hash = infohash(cid);
        Ok(self.lookup(&info_hash)?.peers)
    }

    /// Объявляет себя провайдером CID. Возвращает число узлов, принявших запись.
    /// При нулевом результате таблица узлов пересобирается и попытка повторяется:
    /// после долгой работы часть узлов перестаёт отвечать, и токенов не остаётся.
    pub fn announce(&mut self, cid: &str, port: u16) -> Result<usize> {
        let mut accepted = self.announce_once(cid, port)?;
        if accepted == 0 {
            self.nodes.clear();
            if self.bootstrap().is_ok() {
                accepted = self.announce_once(cid, port)?;
            }
        }
        Ok(accepted)
    }

    fn announce_once(&mut self, cid: &str, port: u16) -> Result<usize> {
        self.ensure_nodes()?;
        let info_hash = infohash(cid);
        let lookup = self.lookup(&info_hash)?;
        let mut accepted = 0;
        for (addr, token) in lookup.tokens.iter().take(8) {
            let mut args = Value::dict();
            args.insert("info_hash", Value::Bytes(info_hash.to_vec()));
            args.insert("port", Value::Int(i64::from(port)));
            args.insert("token", Value::Bytes(token.clone()));
            if self.query(*addr, "announce_peer", args).is_ok() {
                accepted += 1;
            }
        }
        Ok(accepted)
    }

    /// Итеративный поиск: опрашиваем узлы, всё более близкие к ключу,
    /// пока не кончатся кандидаты или не исчерпан лимит запросов.
    fn lookup(&mut self, info_hash: &[u8; 20]) -> Result<Lookup> {
        let mut shortlist: Vec<Node> = self.nodes.clone();
        let mut queried: Vec<SocketAddr> = Vec::new();
        let mut peers = Vec::new();
        let mut tokens: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        for _ in 0..self.max_queries {
            shortlist
                .sort_by_key(|node| std::cmp::Reverse(leading_equal_bits(info_hash, &node.id)));
            let next = shortlist
                .iter()
                .find(|node| !queried.contains(&node.addr))
                .map(|node| node.addr);
            let Some(addr) = next else {
                break;
            };
            queried.push(addr);
            let Ok(response) = self.get_peers_from(addr, *info_hash) else {
                continue;
            };
            for peer in parse_peers(response.get("values")) {
                if !peers.contains(&peer) {
                    peers.push(peer);
                }
            }
            if let Some(Value::Bytes(token)) = response.get("token") {
                tokens.push((addr, token.clone()));
            }
            for (id, node_addr) in parse_nodes(response.get("nodes")) {
                if !shortlist.iter().any(|node| node.addr == node_addr) {
                    shortlist.push(Node {
                        id,
                        addr: node_addr,
                    });
                }
            }
        }
        // токены ближайших узлов важнее дальних
        tokens.sort_by_key(|(addr, _)| {
            let rank = shortlist
                .iter()
                .find(|node| node.addr == *addr)
                .map(|node| leading_equal_bits(info_hash, &node.id))
                .unwrap_or(0);
            std::cmp::Reverse(rank)
        });
        Ok(Lookup { peers, tokens })
    }

    fn ensure_nodes(&mut self) -> Result<()> {
        if self.nodes.is_empty() {
            self.bootstrap()?;
        }
        Ok(())
    }

    fn get_peers_from(&mut self, addr: SocketAddr, info_hash: [u8; 20]) -> Result<Value> {
        let mut args = Value::dict();
        args.insert("info_hash", Value::Bytes(info_hash.to_vec()));
        self.query(addr, "get_peers", args)
    }

    fn add_nodes(&mut self, nodes: Vec<([u8; 20], SocketAddr)>) {
        for (id, addr) in nodes {
            if self.nodes.len() < 256 && !self.nodes.iter().any(|node| node.addr == addr) {
                self.nodes.push(Node { id, addr });
            }
        }
    }

    fn query(&mut self, addr: SocketAddr, method: &str, args: Value) -> Result<Value> {
        let transaction = self.next_transaction();
        let mut message = Value::dict();
        message.insert("t", Value::text(&transaction));
        message.insert("y", Value::text("q"));
        message.insert("q", Value::text(method));
        let mut arguments = args;
        arguments.insert("id", Value::Bytes(self.id.to_vec()));
        message.insert("a", arguments);
        let bytes = bencode::encode(&message);
        self.socket
            .send_to(&bytes, addr)
            .map_err(|error| Error::Msg(format!("отправка DHT: {error}")))?;
        let deadline = SystemTime::now() + self.timeout;
        let mut buffer = [0u8; 8192];
        loop {
            if SystemTime::now() > deadline {
                return Err(Error::Msg(format!("нет ответа DHT от {addr}")));
            }
            let (size, from) = match self.socket.recv_from(&mut buffer) {
                Ok(values) => values,
                Err(_) => return Err(Error::Msg(format!("нет ответа DHT от {addr}"))),
            };
            let Ok(response) = bencode::decode_all(&buffer[..size]) else {
                continue;
            };
            let Some(reply) = response.get("t").and_then(bencode::Value::as_str) else {
                continue;
            };
            if reply != transaction || from != addr {
                continue;
            }
            if let Some(error) = response.get("e") {
                let code = error
                    .as_list()
                    .and_then(|items| items.first())
                    .and_then(bencode::Value::as_int)
                    .unwrap_or(0);
                return Err(Error::Msg(format!("DHT ошибка {code} от {addr}")));
            }
            if let Some(result) = response.get("r") {
                return Ok(result.clone());
            }
            return Err(Error::Msg("ответ DHT без поля r".into()));
        }
    }

    fn next_transaction(&mut self) -> String {
        self.counter += 1;
        format!("a{:02}", self.counter % 100)
    }
}

fn leading_equal_bits(left: &[u8; 20], right: &[u8; 20]) -> u32 {
    let mut equal = 0;
    for (a, b) in left.iter().zip(right.iter()) {
        let byte = a ^ b;
        if byte == 0 {
            equal += 8;
        } else {
            equal += byte.leading_zeros();
            break;
        }
    }
    equal
}

fn random_id() -> [u8; 20] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    let mut seed = Vec::new();
    seed.extend_from_slice(&nanos.to_le_bytes());
    seed.extend_from_slice(&std::process::id().to_le_bytes());
    if let Ok(addr) = UdpSocket::bind("0.0.0.0:0").and_then(|socket| socket.local_addr()) {
        seed.extend_from_slice(addr.to_string().as_bytes());
    }
    sha1::sha1(&seed)
}

fn parse_nodes(value: Option<&Value>) -> Vec<([u8; 20], SocketAddr)> {
    let Some(Value::Bytes(bytes)) = value else {
        return Vec::new();
    };
    bytes
        .chunks_exact(26)
        .filter_map(|chunk| {
            let mut id = [0u8; 20];
            id.copy_from_slice(&chunk[..20]);
            let ip = std::net::Ipv4Addr::new(chunk[20], chunk[21], chunk[22], chunk[23]);
            let port = u16::from_be_bytes([chunk[24], chunk[25]]);
            if port == 0 {
                return None;
            }
            Some((id, SocketAddr::from((ip, port))))
        })
        .collect()
}

fn parse_peers(value: Option<&Value>) -> Vec<SocketAddr> {
    let Some(list) = value.and_then(bencode::Value::as_list) else {
        return Vec::new();
    };
    let mut peers = Vec::new();
    for item in list {
        let Value::Bytes(bytes) = item else {
            continue;
        };
        for chunk in bytes.chunks_exact(6) {
            let ip = std::net::Ipv4Addr::new(chunk[0], chunk[1], chunk[2], chunk[3]);
            let port = u16::from_be_bytes([chunk[4], chunk[5]]);
            if port != 0 {
                peers.push(SocketAddr::from((ip, port)));
            }
        }
    }
    peers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cid() -> &'static str {
        "bafkreiasdhhozqd3rd24g3hzl6mokthrtlaa2fcra6akqyixd5s3a3ltt4"
    }

    #[test]
    fn infohash_is_stable_and_prefixed() {
        let first = infohash(cid());
        assert_eq!(first, infohash(cid()));
        assert_ne!(
            first,
            infohash("bagaaieracptcih3bkqcfignt2u2ryaxgoj2uy2vuxml4qymymtshwnxav2dq")
        );
        assert_ne!(first, sha1::sha1(cid().as_bytes()));
    }

    #[test]
    fn query_message_has_required_fields() {
        let mut client = Client::new().unwrap();
        let mut args = Value::dict();
        args.insert("info_hash", Value::Bytes(vec![9u8; 20]));
        let transaction = client.next_transaction();
        let mut message = Value::dict();
        message.insert("t", Value::text(&transaction));
        message.insert("y", Value::text("q"));
        message.insert("q", Value::text("get_peers"));
        let mut arguments = args;
        arguments.insert("id", Value::Bytes(client.id.to_vec()));
        message.insert("a", arguments);
        let decoded = bencode::decode_all(&bencode::encode(&message)).unwrap();
        assert_eq!(
            decoded.get("q").and_then(bencode::Value::as_str),
            Some("get_peers")
        );
        assert!(decoded.get("a").unwrap().get("id").is_some());
        assert!(decoded.get("t").is_some());
    }

    #[test]
    fn parses_compact_nodes_and_peers() {
        let mut node = Vec::new();
        node.extend_from_slice(&[1u8; 20]);
        node.extend_from_slice(&[93, 184, 216, 34]);
        node.extend_from_slice(&6881u16.to_be_bytes());
        let nodes = parse_nodes(Some(&Value::Bytes(node)));
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].1.to_string(), "93.184.216.34:6881");

        let mut peer = Vec::new();
        peer.extend_from_slice(&[192, 168, 1, 10]);
        peer.extend_from_slice(&8081u16.to_be_bytes());
        let peers = parse_peers(Some(&Value::List(vec![Value::Bytes(peer)])));
        assert_eq!(peers[0].to_string(), "192.168.1.10:8081");
    }

    #[test]
    fn distance_prefers_common_prefix() {
        let target = [0u8; 20];
        let mut near = [0u8; 20];
        near[0] = 0b0000_0001;
        let mut far = [0u8; 20];
        far[0] = 0b1000_0000;
        assert!(leading_equal_bits(&target, &near) > leading_equal_bits(&target, &far));
    }
}
