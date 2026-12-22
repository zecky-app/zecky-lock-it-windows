//! Talking to a light-wallet server: your own node (Go Max) or a public one.
//!
//! Reading: from Go Max on this computer when it runs, otherwise from a
//! public server over TLS.
//!
//! Sending: over Tor by default, as on Lock it Mac. The payment goes to two
//! public servers at once, each over its own Tor circuit. Your own node is not
//! among them, because it would announce the payment from your internet
//! address. Without Tor, the payment goes to the server Lock it reads from.

use std::{path::Path, time::Duration};

use tonic::transport::{Channel, ClientTlsConfig, Endpoint, Uri};
use zcash_client_backend::{
    proto::service::{
        compact_tx_streamer_client::CompactTxStreamerClient, BlockId, ChainSpec, RawTransaction, TreeState,
    },
};

use crate::{Error, Result};

/// The built-in public servers, the same list as Lock it Mac.
pub const PUBLIC_SERVERS: [&str; 5] =
    ["zec.rocks", "eu.zec.rocks", "na.zec.rocks", "sa.zec.rocks", "ap.zec.rocks"];

/// How long sending over Tor may take, the first connection included.
const TOR_PATIENCE: Duration = Duration::from_secs(180);

/// Where Lock it reads from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Server {
    /// Your own node, Go Max, on this computer (Zaino's port, no TLS).
    OwnNode {
        /// Zaino's port.
        port: u16,
    },
    /// A public server, over TLS on port 443.
    Public {
        /// Its host name.
        host: String,
    },
    /// A server or node of the owner's choice. On a home or Tailscale
    /// address it is reached without TLS (as Lock it Mac does for Rock it);
    /// anywhere else with TLS.
    Custom {
        /// Host name or IP address.
        host: String,
        /// Port.
        port: u16,
    },
}

/// Whether `host` is on a home network, this PC, or a Tailscale address:
/// such a node is reached without TLS, as Lock it Mac does.
pub fn is_private_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".local") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            let [a, b, ..] = ip.octets();
            ip.is_private() || ip.is_loopback() || (a == 100 && (64..=127).contains(&b))
        }
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

/// Whether `host` is an onion service (`….onion`).
pub fn is_onion(host: &str) -> bool {
    host.to_ascii_lowercase().ends_with(".onion")
}

/// The local Arti gateway (SOCKS5 on 127.0.0.1) for reading from an onion
/// server; 0 while it is not running. Set by the app.
static ONION_GATEWAY: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// Tells this crate where the onion gateway listens (0: not running).
pub fn set_onion_gateway(port: u16) {
    ONION_GATEWAY.store(port, std::sync::atomic::Ordering::SeqCst);
}

/// Asks whether Tailscale runs on this PC; set by the app (audit NEW-03).
static TAILSCALE_CHECK: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();

/// Tells this crate how to see whether Tailscale runs on this PC.
pub fn set_tailscale_check(check: fn() -> bool) {
    let _ = TAILSCALE_CHECK.set(check);
}

/// What the owner reads when a Tailscale address is chosen without Tailscale.
pub const TAILSCALE_DOWN: &str = "Tailscale is not running on this PC, so Lock it does not connect to your node's Tailscale address (it would not be encrypted on the way). Start Tailscale, or choose another server in Settings › Network.";

/// Whether `host` is an address in Tailscale's range, 100.64.0.0/10.
pub fn is_tailscale_ip(host: &str) -> bool {
    matches!(host.parse::<std::net::Ipv4Addr>(), Ok(ip) if ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]))
}

/// A Tailscale address is reached without TLS only while Tailscale runs on
/// this PC: the same range is used by carriers' NAT, where the traffic would
/// cross the carrier's network in plain text (audit NEW-03, as Lock it Mac
/// b85f766). Without the app's check, it counts as not running.
fn tailscale_refused(host: &str) -> bool {
    is_tailscale_ip(host) && !TAILSCALE_CHECK.get().is_some_and(|check| check())
}

fn onion_gateway() -> u16 {
    ONION_GATEWAY.load(std::sync::atomic::Ordering::SeqCst)
}

/// Opens a TCP stream to `host:port` through the SOCKS5 gateway on
/// 127.0.0.1:`gateway`; the name is resolved by Tor. With `isolation`, the
/// stream logs in with that name: Tor puts streams with different logins on
/// different circuits (Arti's default, as Tor Browser does per site).
pub(crate) async fn socks5_connect(gateway: u16, host: &str, port: u16) -> std::io::Result<tokio::net::TcpStream> {
    socks5_connect_as(gateway, host, port, None).await
}

pub(crate) async fn socks5_connect_as(
    gateway: u16,
    host: &str,
    port: u16,
    isolation: Option<&str>,
) -> std::io::Result<tokio::net::TcpStream> {
    use std::io::{Error as IoError, ErrorKind};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let fail = |what: &str| IoError::new(ErrorKind::Other, format!("Lock it's Tor {what}"));
    if host.is_empty() || host.len() > 255 {
        return Err(IoError::new(ErrorKind::InvalidInput, "server name too long"));
    }
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", gateway)).await?;
    match isolation {
        None => {
            stream.write_all(&[5, 1, 0]).await?;
            let mut reply = [0u8; 2];
            stream.read_exact(&mut reply).await?;
            if reply != [5, 0] {
                return Err(fail("refused the greeting"));
            }
        }
        Some(name) => {
            let name = &name.as_bytes()[..name.len().min(255)];
            stream.write_all(&[5, 1, 2]).await?;
            let mut reply = [0u8; 2];
            stream.read_exact(&mut reply).await?;
            if reply != [5, 2] {
                return Err(fail("refused the login"));
            }
            let mut login = vec![1, name.len() as u8];
            login.extend_from_slice(name);
            login.extend_from_slice(&[1, b'x']);
            stream.write_all(&login).await?;
            let mut status = [0u8; 2];
            stream.read_exact(&mut status).await?;
            if status[1] != 0 {
                return Err(fail("refused the login"));
            }
        }
    }
    let mut request = vec![5, 1, 0, 3, host.len() as u8];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await?;
    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Err(fail("answered in an unknown way"));
    }
    if head[1] != 0 {
        let why = match head[1] {
            1 => "general failure",
            3 => "network unreachable",
            4 => "onion service unreachable",
            5 => "connection refused",
            6 => "timed out",
            _ => "could not connect",
        };
        return Err(fail(&format!("could not reach {host} ({why})")));
    }
    // Skip the bound address in the reply.
    let skip = match head[3] {
        1 => 4 + 2,
        4 => 16 + 2,
        3 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            usize::from(len[0]) + 2
        }
        _ => return Err(fail("answered with an unknown address type")),
    };
    let mut rest = vec![0u8; skip];
    stream.read_exact(&mut rest).await?;
    Ok(stream)
}

impl Server {
    /// The default public server.
    pub fn default_public() -> Self {
        Self::Public { host: PUBLIC_SERVERS[0].to_owned() }
    }

    fn uses_tls(&self) -> bool {
        match self {
            Self::OwnNode { .. } => false,
            Self::Public { .. } => true,
            // An onion server is reached through Tor, which already
            // encrypts and authenticates it by its address: plain gRPC.
            Self::Custom { host, .. } => !is_private_host(host) && !is_onion(host),
        }
    }

    /// Whether this server is an onion service.
    pub fn is_onion(&self) -> bool {
        matches!(self, Self::Custom { host, .. } if is_onion(host))
    }

    fn uri(&self) -> String {
        match self {
            Self::OwnNode { port } => format!("http://127.0.0.1:{port}"),
            Self::Public { host } => format!("https://{host}:443"),
            Self::Custom { host, port } => {
                let host = if host.contains(':') { format!("[{host}]") } else { host.clone() };
                format!("{}://{host}:{port}", if self.uses_tls() { "https" } else { "http" })
            }
        }
    }

    /// For the status line: "your own node" or the host.
    pub fn label(&self) -> String {
        match self {
            Self::OwnNode { .. } => "your own node (Go Max)".into(),
            Self::Public { host } => host.clone(),
            Self::Custom { host, port } => format!("{host}:{port}"),
        }
    }

    fn filter_onion(self) -> Option<Self> {
        self.is_onion().then_some(self)
    }

    /// Opens a connection for reading: directly, or for an onion server
    /// through the local Arti gateway.
    pub async fn connect(&self) -> Result<CompactTxStreamerClient<Channel>> {
        if let Self::Custom { host, .. } = self {
            if tailscale_refused(host) {
                return Err(Error::Server(TAILSCALE_DOWN.into()));
            }
        }
        let uri: Uri = self.uri().parse().map_err(|e| Error::Server(format!("{e}")))?;
        let mut endpoint = Endpoint::from(uri)
            .connect_timeout(Duration::from_secs(10))
            .http2_keep_alive_interval(Duration::from_secs(30))
            .keep_alive_timeout(Duration::from_secs(20));
        if self.uses_tls() {
            endpoint = endpoint
                .tls_config(ClientTlsConfig::new().with_webpki_roots())
                .map_err(|e| Error::Server(e.to_string()))?;
        }
        let channel = if let Some(Self::Custom { host, port }) = self.clone().filter_onion() {
            // Through the local Arti gateway (SOCKS5), never directly.
            let gateway = onion_gateway();
            if gateway == 0 {
                return Err(Error::Server(format!("{}: the onion gateway is not running", self.label())));
            }
            let connector = tower::service_fn(move |_: Uri| {
                let host = host.clone();
                async move { socks5_connect(gateway, &host, port).await.map(hyper_util::rt::TokioIo::new) }
            });
            endpoint
                .connect_timeout(Duration::from_secs(120))
                .connect_with_connector(connector)
                .await
                .map_err(|e| Error::Server(format!("{}: {}", self.label(), error_chain(&e))))?
        } else {
            endpoint.connect().await.map_err(|e| Error::Server(format!("{}: {e}", self.label())))?
        };
        Ok(CompactTxStreamerClient::new(channel).max_decoding_message_size(64 * 1024 * 1024))
    }
}

/// A name for one Tor circuit: every call gives a new one.
pub fn fresh_isolation(purpose: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("zecky-{purpose}-{nanos:x}-{n}")
}

/// A public server (TLS on port 443) over Lock it's Tor (`arti.exe`, the
/// gateway), on a circuit of its own. Beta 15: the Tor inside the NU8
/// libraries (Arti 0.44) stalls on Windows, so Lock it for Windows sends
/// through the Arti it ships (2.8.0), as it reads onion servers.
pub(crate) async fn tor_client(host: &str, purpose: &str) -> Result<CompactTxStreamerClient<Channel>> {
    let gateway = onion_gateway();
    if gateway == 0 {
        return Err(Error::Tor("Lock it's Tor is not running".into()));
    }
    let uri: Uri = format!("https://{host}:443").parse().map_err(|e| Error::Tor(format!("{e}")))?;
    let endpoint = Endpoint::from(uri)
        .connect_timeout(Duration::from_secs(120))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .keep_alive_timeout(Duration::from_secs(20))
        .tls_config(ClientTlsConfig::new().with_webpki_roots())
        .map_err(|e| Error::Tor(e.to_string()))?;
    let isolation = fresh_isolation(purpose);
    let target = host.to_owned();
    let connector = tower::service_fn(move |_: Uri| {
        let target = target.clone();
        let isolation = isolation.clone();
        async move { socks5_connect_as(gateway, &target, 443, Some(&isolation)).await.map(hyper_util::rt::TokioIo::new) }
    });
    let channel = endpoint
        .connect_with_connector(connector)
        .await
        .map_err(|e| Error::Tor(format!("{host}: {}", error_chain(&e))))?;
    Ok(CompactTxStreamerClient::new(channel).max_decoding_message_size(64 * 1024 * 1024))
}

/// An error with its causes, so "transport error" says why.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// The newest block height the server knows.
pub(crate) async fn tip(client: &mut CompactTxStreamerClient<Channel>) -> Result<u32> {
    let block = client
        .get_latest_block(ChainSpec::default())
        .await
        .map_err(|e| Error::Server(e.message().to_owned()))?
        .into_inner();
    u32::try_from(block.height).map_err(|_| Error::Server("an impossible block height".into()))
}

/// The server's consensus branch at its tip, from GetLightdInfo: `None`
/// when the server does not say (then nothing changes).
pub(crate) async fn branch_at_tip(client: &mut CompactTxStreamerClient<Channel>) -> Option<(u32, u32)> {
    let info = client.get_lightd_info(zcash_client_backend::proto::service::Empty {}).await.ok()?.into_inner();
    let branch = crate::upgrade::parse_branch(&info.consensus_branch_id)?;
    let tip = u32::try_from(info.block_height).ok().filter(|h| *h > 0)?;
    Some((branch, tip))
}

/// Whether the server still has the block at `height`: `Some(false)` when it
/// answers "not found" (a pruned node), `None` when it cannot be told.
pub(crate) async fn has_block(server: &Server, height: u32) -> Option<bool> {
    let mut client = server.connect().await.ok()?;
    let asked = client.get_block(BlockId { height: height.into(), hash: vec![] });
    match tokio::time::timeout(std::time::Duration::from_secs(15), asked).await {
        Ok(Ok(_)) => Some(true),
        Ok(Err(status)) => {
            let text = status.message().to_lowercase();
            (status.code() == tonic::Code::NotFound || text.contains("not found") || text.contains("pruned")).then_some(false)
        }
        Err(_) => None,
    }
}

/// The note commitment trees at `height`, to start a wallet from.
pub(crate) async fn tree_state(client: &mut CompactTxStreamerClient<Channel>, height: u32) -> Result<TreeState> {
    Ok(client
        .get_tree_state(BlockId { height: height.into(), hash: vec![] })
        .await
        .map_err(|e| Error::Server(e.message().to_owned()))?
        .into_inner())
}

/// Hands a payment to one server. `Ok` only if the server accepted it.
async fn submit_to(client: &mut CompactTxStreamerClient<Channel>, raw: &[u8], label: &str) -> Result<()> {
    let response = client
        .send_transaction(RawTransaction { data: raw.to_vec(), height: 0 })
        .await
        .map_err(|e| Error::Server(format!("{label}: {}", e.message())))?
        .into_inner();
    if response.error_code != 0 {
        return Err(Error::Server(format!("{label} refused the payment: {}", response.error_message)));
    }
    Ok(())
}

/// The built-in servers a payment over Tor goes to: two, never the server
/// Lock it reads from. That one sees this PC's internet address with every
/// sync, and a payment arriving from Tor a minute later would link the two
/// (audit WP5-02, as Lock it Mac cd169fa). The owner's own node is never
/// among them either: Tor cannot reach it.
pub(crate) fn tor_send_servers(reading_from: &Server) -> Vec<&'static str> {
    let reading = match reading_from {
        Server::Public { host } | Server::Custom { host, .. } => host.to_ascii_lowercase(),
        _ => String::new(),
    };
    PUBLIC_SERVERS.iter().copied().filter(|host| *host != reading).take(2).collect()
}

/// Hands a payment to the network.
///
/// Over Tor: to two built-in public servers at once (never the one Lock it
/// reads from), each on its own circuit; succeeds if at least one accepted it. Never falls back to a direct connection by
/// itself: if Tor fails, the error says so and the app asks first.
pub(crate) async fn submit(raw: &[u8], reading_from: &Server, over_tor: bool, tor_dir: &Path) -> Result<Vec<String>> {
    if !over_tor {
        let mut client = reading_from.connect().await?;
        submit_to(&mut client, raw, &reading_from.label()).await?;
        return Ok(vec![reading_from.label()]);
    }

    let _ = tor_dir;

    let hosts: Vec<String> = tor_send_servers(reading_from).into_iter().map(str::to_owned).collect();

    let attempts = hosts.iter().map(|host| {
        let host = host.clone();
        async move {
            let mut client = tor_client(&host, "send").await?;
            submit_to(&mut client, raw, &host).await.map(|()| host)
        }
    });
    // Tor can take a while the first time; never longer than this.
    let results = match tokio::time::timeout(TOR_PATIENCE, futures_util::future::join_all(attempts)).await {
        Ok(results) => results,
        Err(_) => return Err(Error::Tor("no server was reached within 3 minutes".into())),
    };

    let accepted: Vec<String> = results.iter().filter_map(|r| r.as_ref().ok().cloned()).collect();
    if accepted.is_empty() {
        let reasons: Vec<String> = results.into_iter().filter_map(|r| r.err().map(|e| e.to_string())).collect();
        return Err(Error::Tor(reasons.join("; ")));
    }
    Ok(accepted)
}

/// NU8 Phase 1: what each quorum server says about the next upgrade, each
/// over its own Tor circuit. Nothing is stored.
pub(crate) async fn upgrade_claims(tor_dir: &Path) -> Vec<(&'static str, crate::nu8::Said)> {
    use crate::nu8::{said, Said, QUORUM};
    let none = || QUORUM.iter().map(|(_, who)| (*who, Said::NoAnswer)).collect::<Vec<_>>();
    let _ = tor_dir;
    if onion_gateway() == 0 {
        return none();
    }
    let asks = QUORUM.iter().map(|(host, who)| {
        async move {
            let answer = async {
                let mut client = tor_client(host, "nu8").await.ok()?;
                let info = client.get_lightd_info(zcash_client_backend::proto::service::Empty {}).await.ok()?.into_inner();
                Some(said(&info.upgrade_name, info.upgrade_height))
            };
            let said = tokio::time::timeout(TOR_PATIENCE, answer).await.ok().flatten().unwrap_or(Said::NoAnswer);
            (*who, said)
        }
    });
    futures_util::future::join_all(asks).await
}



/// Where the price comes from, the same request as Lock it Mac.
pub const PRICE_URL: &str = "https://api.coingecko.com/api/v3/simple/price?ids=zcash&vs_currencies=usd,eur,btc";

/// The rates from CoinGecko's answer.
pub fn rates_from(json: &serde_json::Value) -> Result<std::collections::HashMap<String, f64>> {
    let zcash = json.get("zcash").and_then(|z| z.as_object()).ok_or_else(|| Error::Tor("the price could not be read".into()))?;
    Ok(zcash.iter().filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_price_answer_is_read() {
        let json: serde_json::Value = serde_json::from_str(r#"{"zcash":{"usd":45.12,"eur":41.3,"btc":0.00051234}}"#).unwrap();
        let rates = rates_from(&json).unwrap();
        assert_eq!(rates["usd"], 45.12);
        assert_eq!(rates["btc"], 0.00051234);
        assert!(rates_from(&serde_json::json!({"bitcoin": {}})).is_err());
    }

    /// Audit WP5-02: over Tor, never the server Lock it reads from.
    #[test]
    fn tor_payments_never_go_to_the_server_lock_it_reads_from() {
        let public = |host: &str| Server::Public { host: host.to_owned() };
        assert_eq!(tor_send_servers(&public("zec.rocks")), ["eu.zec.rocks", "na.zec.rocks"]);
        assert_eq!(tor_send_servers(&public("EU.zec.rocks")), ["zec.rocks", "na.zec.rocks"]);
        assert_eq!(tor_send_servers(&Server::default_public()), ["eu.zec.rocks", "na.zec.rocks"]);
        let typed = Server::Custom { host: "Zec.Rocks".into(), port: 443 };
        assert_eq!(tor_send_servers(&typed), ["eu.zec.rocks", "na.zec.rocks"]);
        let own = Server::Custom { host: "127.0.0.1".into(), port: 8137 };
        assert_eq!(tor_send_servers(&own), ["zec.rocks", "eu.zec.rocks"]);
    }

    #[test]
    fn home_and_tailscale_addresses_skip_tls_and_public_ones_use_it() {
        for host in ["192.168.1.20", "10.0.0.5", "172.16.3.4", "100.101.102.103", "127.0.0.1", "localhost", "umbrel.local"] {
            assert!(is_private_host(host), "{host}");
        }
        for host in ["zec.rocks", "8.8.8.8", "100.200.1.1", "example.com"] {
            assert!(!is_private_host(host), "{host}");
        }
        assert_eq!(Server::Custom { host: "192.168.1.20".into(), port: 9067 }.uri(), "http://192.168.1.20:9067");
        assert_eq!(Server::Custom { host: "lwd.example.com".into(), port: 443 }.uri(), "https://lwd.example.com:443");
        let onion = Server::Custom { host: "cakezecgh6enylxz3yya52pu4rq3bojy7zfhvnegqkq4qbbpzderjiqd.onion".into(), port: 9067 };
        assert!(onion.is_onion());
        assert_eq!(onion.uri(), "http://cakezecgh6enylxz3yya52pu4rq3bojy7zfhvnegqkq4qbbpzderjiqd.onion:9067");
        assert!(!Server::Custom { host: "lwd.example.com".into(), port: 443 }.is_onion());
        assert!(!Server::default_public().is_onion());
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    /// A one-shot SOCKS5 server that checks the request and answers `code`.
    async fn fake_gateway(code: u8) -> (u16, tokio::task::JoinHandle<(String, u16)>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut greet = [0u8; 3];
            s.read_exact(&mut greet).await.unwrap();
            assert_eq!(greet, [5, 1, 0]);
            s.write_all(&[5, 0]).await.unwrap();
            let mut head = [0u8; 5];
            s.read_exact(&mut head).await.unwrap();
            assert_eq!(&head[..4], &[5, 1, 0, 3], "CONNECT by name, resolved by Tor");
            let mut name = vec![0u8; usize::from(head[4])];
            s.read_exact(&mut name).await.unwrap();
            let mut port = [0u8; 2];
            s.read_exact(&mut port).await.unwrap();
            s.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
            if code == 0 {
                s.write_all(b"hello").await.unwrap();
            }
            (String::from_utf8(name).unwrap(), u16::from_be_bytes(port))
        });
        (port, task)
    }

    #[test]
    fn socks5_asks_the_gateway_for_the_onion_by_name() {
        block_on(async {
            use tokio::io::AsyncReadExt;
            let (gateway, task) = fake_gateway(0).await;
            let mut stream = socks5_connect(gateway, "abc.onion", 9067).await.unwrap();
            let mut hello = [0u8; 5];
            stream.read_exact(&mut hello).await.unwrap();
            assert_eq!(&hello, b"hello", "the stream carries on after the handshake");
            assert_eq!(task.await.unwrap(), ("abc.onion".to_owned(), 9067));
        });
    }

    #[test]
    fn a_refused_onion_says_why() {
        block_on(async {
            let (gateway, task) = fake_gateway(4).await;
            let error = socks5_connect(gateway, "abc.onion", 9067).await.unwrap_err();
            assert!(error.to_string().contains("onion service unreachable"), "{error}");
            task.await.unwrap();
        });
    }

    #[test]
    fn without_the_gateway_an_onion_is_never_reached_directly() {
        block_on(async {
            set_onion_gateway(0);
            let onion = Server::Custom { host: "abc.onion".into(), port: 9067 };
            let error = onion.connect().await.err().expect("no direct connection");
            assert!(error.to_string().contains("the onion gateway is not running"), "{error}");
        });
    }

    #[test]
    fn a_tailscale_address_is_not_reached_without_tailscale() {
        assert!(is_tailscale_ip("100.101.102.103"));
        assert!(!is_tailscale_ip("100.128.0.1"));
        assert!(!is_tailscale_ip("192.168.1.20"));
        assert!(!is_tailscale_ip("node.example.com"));
        // Without the app's check, Tailscale counts as not running.
        assert!(tailscale_refused("100.101.102.103"));
        assert!(!tailscale_refused("192.168.1.20"));
        block_on(async {
            let node = Server::Custom { host: "100.101.102.103".into(), port: 9067 };
            let error = node.connect().await.err().expect("not connected");
            assert!(error.to_string().contains("Tailscale is not running on this PC"), "{error}");
        });
    }
}
