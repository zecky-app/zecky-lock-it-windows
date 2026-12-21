//! Reading the node's status for the Go Max page.

use std::{net::SocketAddr, path::PathBuf, time::Duration};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{Error, Result};

/// A client for Zakura's JSON-RPC on this computer.
///
/// Authenticates with the cookie Zakura writes at every start, so no password
/// is ever stored or shown.
#[derive(Clone, Debug)]
pub struct NodeRpc {
    address: SocketAddr,
    cookie: PathBuf,
}

/// What the Go Max page shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NodeStatus {
    /// Height of the newest block this node has checked.
    pub height: u32,
    /// Height of the newest header this node knows of.
    pub headers: u32,
    /// The node's estimate of the network's current height.
    pub estimated_height: u32,
    /// How far the sync is, from 0 to 1, as reported by the node.
    pub progress: f64,
    /// Peers connected right now.
    pub peers: usize,
    /// Of those, how many connected to us.
    pub inbound_peers: usize,
    /// Whether the node keeps a pruned chain.
    pub pruned: bool,
    /// Chain state size on disk, in bytes, as reported by the node.
    pub size_on_disk: u64,
}

impl NodeStatus {
    /// Whether the node has caught up with the network, within two blocks.
    ///
    /// Judged against real heights: the newest header the node has from its
    /// peers, and `heard`, the newest height a wallet server reported (0 when
    /// unknown). The node's own estimate (last block plus time since, divided
    /// by the block time) runs a few blocks ahead since NU7's 25-second
    /// blocks, because miners' timestamps lag; it counts only when nothing
    /// else is known, and then with a margin of eight blocks.
    ///
    /// With nothing heard from a wallet server yet (just after a restart, or
    /// while the server can't be reached), the headers alone are not enough:
    /// a node that was off for a day reports headers equal to its own old
    /// height until its peers tell it more, and Lock it would read new
    /// payments late from it. Then the estimate has to agree too.
    ///
    /// And always (Lock it Mac build 25): a node more than 60 blocks behind
    /// its own estimate is catching up, whatever was heard. After a long
    /// sleep the newest height heard may be the node's own old one, so
    /// without this Lock it would stay on a node hours behind.
    pub fn caught_up(&self, heard: u32) -> bool {
        const CATCHING_UP: u32 = 60;
        if self.estimated_height > 0 && self.height.saturating_add(CATCHING_UP) < self.estimated_height {
            return false;
        }
        let estimate_agrees = self.estimated_height == 0 || self.height.saturating_add(8) >= self.estimated_height;
        let reference = self.headers.max(heard);
        if reference > 0 {
            return self.height.saturating_add(2) >= reference && (heard > 0 || estimate_agrees);
        }
        self.estimated_height > 0 && estimate_agrees
    }
}

#[cfg(test)]
mod caught_up_tests {
    use super::NodeStatus;

    fn status(height: u32, headers: u32, estimated_height: u32) -> NodeStatus {
        NodeStatus { height, headers, estimated_height, progress: 1.0, peers: 8, inbound_peers: 0, pruned: true, size_on_disk: 0 }
    }

    #[test]
    fn an_estimate_a_few_blocks_ahead_does_not_hold_it_back() {
        // 19 Nov: node at the tip, estimate 4 ahead, headers equal to the node.
        assert!(status(3_590_000, 3_590_000, 3_590_004).caught_up(3_590_000));
    }

    #[test]
    fn real_headers_ahead_mean_behind() {
        assert!(!status(3_590_000, 3_590_010, 3_590_010).caught_up(0));
    }

    #[test]
    fn the_wallet_server_counts() {
        assert!(!status(3_590_000, 3_590_000, 0).caught_up(3_590_005));
        assert!(status(3_590_000, 3_590_000, 0).caught_up(3_590_002));
    }

    #[test]
    fn after_a_restart_a_node_a_day_behind_is_not_caught_up() {
        // 19 Dec (Mac build 24): off for a day, headers still equal to its own
        // old height, nothing heard from a wallet server yet. 25-second
        // blocks: a day is about 3,456 blocks.
        assert!(!status(3_690_000, 3_690_000, 3_693_456).caught_up(0));
        // Once a wallet server has been heard, that decides.
        assert!(!status(3_690_000, 3_690_000, 3_693_456).caught_up(3_693_450));
        // At the tip, with the estimate a few blocks ahead: caught up.
        assert!(status(3_693_450, 3_693_450, 3_693_454).caught_up(0));
    }

    #[test]
    fn after_a_long_sleep_a_node_hours_behind_is_not_caught_up() {
        // Lock it Mac build 25: woken after a night, the newest height heard
        // is the node's own old one (it was read from the node), headers too.
        assert!(!status(3_690_000, 3_690_000, 3_691_500).caught_up(3_690_000));
        // 60 blocks behind its estimate still counts as at the tip (timestamps lag).
        assert!(status(3_690_000, 3_690_000, 3_690_060).caught_up(3_690_000));
        assert!(!status(3_690_000, 3_690_000, 3_690_061).caught_up(3_690_000));
    }

    #[test]
    fn only_the_estimate_known() {
        assert!(status(100, 0, 106).caught_up(0));
        assert!(!status(100, 0, 120).caught_up(0));
        assert!(!status(100, 0, 0).caught_up(0));
    }
}

#[derive(Deserialize)]
struct BlockchainInfo {
    blocks: u32,
    headers: u32,
    #[serde(rename = "estimatedheight")]
    estimated_height: u32,
    #[serde(rename = "verificationprogress")]
    progress: f64,
    pruned: bool,
    size_on_disk: u64,
}

#[derive(Deserialize)]
struct PeerInfo {
    #[serde(default)]
    inbound: bool,
}

/// The pending upgrade with the lowest height in a getblockchaininfo answer.
pub fn pending_from(info: &Value) -> Option<(String, u64)> {
    info.get("upgrades")?
        .as_object()?
        .values()
        .filter(|u| u.get("status").and_then(Value::as_str) == Some("pending"))
        .filter_map(|u| Some((u.get("name")?.as_str()?.to_owned(), u.get("activationheight")?.as_u64()?)))
        .min_by_key(|(_, height)| *height)
}

/// NU8's height in a getblockchaininfo answer, pending or active.
pub fn nu8_from(info: &Value) -> Option<u64> {
    info.get("upgrades")?
        .as_object()?
        .values()
        .find(|u| u.get("name").and_then(Value::as_str).is_some_and(|n| n.trim().eq_ignore_ascii_case("nu8")))?
        .get("activationheight")?
        .as_u64()
}

impl NodeRpc {
    /// A client for the node at `address`, using the cookie at `cookie`.
    pub fn new(address: SocketAddr, cookie: impl Into<PathBuf>) -> Self {
        Self { address, cookie: cookie.into() }
    }

    /// Whether the node answers at all.
    ///
    /// Any JSON-RPC answer counts, an error included: on an empty chain some
    /// methods answer with an error until the first block arrives.
    pub fn is_ready(&self) -> bool {
        self.post("getblockchaininfo", json!([])).is_ok()
    }

    /// NU8 Phase 1: the next pending upgrade from getblockchaininfo's
    /// "upgrades" (status "pending", lowest height), as (name, height).
    pub fn pending_upgrade(&self) -> Result<Option<(String, u64)>> {
        Ok(pending_from(&self.call("getblockchaininfo", json!([]))?))
    }

    /// NU8's height as this node knows it (pending or active).
    pub fn nu8_height(&self) -> Result<Option<u64>> {
        Ok(nu8_from(&self.call("getblockchaininfo", json!([]))?))
    }

    /// Reads the status.
    pub fn status(&self) -> Result<NodeStatus> {
        let info: BlockchainInfo = serde_json::from_value(self.call("getblockchaininfo", json!([]))?)
            .map_err(|e| Error::Rpc(format!("unexpected answer to getblockchaininfo: {e}")))?;
        let peers: Vec<PeerInfo> = serde_json::from_value(self.call("getpeerinfo", json!([]))?)
            .map_err(|e| Error::Rpc(format!("unexpected answer to getpeerinfo: {e}")))?;
        Ok(NodeStatus {
            height: info.blocks,
            headers: info.headers,
            estimated_height: info.estimated_height,
            progress: info.progress,
            peers: peers.len(),
            inbound_peers: peers.iter().filter(|peer| peer.inbound).count(),
            pruned: info.pruned,
            size_on_disk: info.size_on_disk,
        })
    }

    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let mut answer = self.post(method, params)?;
        if let Some(error) = answer.get("error").filter(|error| !error.is_null()) {
            return Err(Error::Rpc(error.to_string()));
        }
        Ok(answer.get_mut("result").map(Value::take).unwrap_or(Value::Null))
    }

    /// Sends one request and returns the whole JSON-RPC answer.
    fn post(&self, method: &str, params: Value) -> Result<Value> {
        let cookie = std::fs::read_to_string(&self.cookie)
            .map_err(|_| Error::Rpc("the node's cookie is not there yet".into()))?;
        let auth = format!("Basic {}", B64.encode(cookie.trim()));
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });

        // Short timeouts: the node is on this computer, and the Go Max page
        // asks every few seconds from the window's thread.
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(1))
            .timeout(Duration::from_secs(3))
            .build();
        let response = match agent
            .post(&format!("http://{}/", self.address))
            .set("Authorization", &auth)
            .send_json(body)
        {
            Ok(response) => response,
            // JSON-RPC errors may come with an HTTP error status; the body
            // still holds the answer.
            Err(ureq::Error::Status(_, response)) => response,
            Err(error) => return Err(Error::Rpc(error.to_string())),
        };
        response.into_json().map_err(|e| Error::Rpc(format!("the node's answer was not JSON: {e}")))
    }
}

#[cfg(test)]
mod pending_tests {
    use super::pending_from;
    use serde_json::json;

    #[test]
    fn the_lowest_pending_upgrade_is_read() {
        let info = json!({"upgrades": {
            "c8e71055": {"name": "NU6", "activationheight": 2726400, "status": "active"},
            "77190ad9": {"name": "NU7", "activationheight": 3543405, "status": "active"},
            "42e13092": {"name": "NU8", "activationheight": 3760000, "status": "pending"},
            "ffffffff": {"name": "NU9", "activationheight": 3900000, "status": "pending"}
        }});
        assert_eq!(pending_from(&info), Some(("NU8".into(), 3_760_000)));
    }

    #[test]
    fn nu8_is_found_pending_or_active() {
        let active = json!({"upgrades": {"42e13092": {"name": "NU8", "activationheight": 4726000, "status": "active"}}});
        assert_eq!(super::nu8_from(&active), Some(4_726_000));
        assert_eq!(super::nu8_from(&json!({"upgrades": {"77190ad9": {"name": "NU7", "activationheight": 3543405, "status": "active"}}})), None);
    }

    #[test]
    fn nothing_pending_or_no_upgrades_is_none() {
        assert_eq!(pending_from(&json!({"upgrades": {"77190ad9": {"name": "NU7", "activationheight": 3543405, "status": "active"}}})), None);
        assert_eq!(pending_from(&json!({})), None);
    }
}
