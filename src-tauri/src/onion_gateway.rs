//! Reading from an onion server.
//!
//! The Arti inside the engine (0.43, pinned by zcash_client_backend 0.25)
//! reaches an onion lightwalletd once and then fails to build hidden-service
//! circuits (seen on Lock it Mac, 9 Dec 2026). So, as on the Mac, Lock it
//! starts the Arti 2.8 shipped in `node\arti.exe` as a SOCKS5 gateway on
//! 127.0.0.1 only, and only while an onion server is chosen; the normal gRPC
//! connection goes through it. The gateway stops when another server is
//! chosen, and with Lock it (its process group closes with the app).

use std::{
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use lockit_node::process::{NodeProcess, ProcessGroup};
use tauri::{AppHandle, Manager};

/// Not Arti's usual 9150; the same port as Lock it Mac's gateway.
pub const SOCKS_PORT: u16 = 9152;

/// How long Arti may take to open its port.
const START_PATIENCE: Duration = Duration::from_secs(30);

struct Running {
    process: NodeProcess,
    // Closing the group ends Arti, also if Lock it crashes.
    _group: ProcessGroup,
}

/// The gateway, if running.
#[derive(Default)]
pub struct OnionGateway {
    running: Mutex<Option<Running>>,
}

/// Arti's settings: its own folders, SOCKS on this computer only.
pub fn config(root: &Path) -> String {
    let path = |dir: &str| root.join(dir).display().to_string().replace('\\', "/");
    format!(
        "[storage]\ncache_dir = \"{}\"\nstate_dir = \"{}\"\n\n[proxy]\nsocks_listen = \"127.0.0.1:{SOCKS_PORT}\"\n",
        path("cache"),
        path("state")
    )
}

/// Whether `bytes` are the Arti this build ships (tests; the start checks
/// through a held handle, see `ensure`).
#[cfg(test)]
pub fn is_shipped_arti(bytes: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let hex: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    hex == lockit_node::rules::support::ARTI_SHA256
}

fn listening() -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], SOCKS_PORT)), Duration::from_millis(500)).is_ok()
}

/// The port is held by this very Arti, not by another program that took it
/// (audit NEW-08, as Lock it Mac d81f2fe; Go Max checks Zaino the same way).
#[cfg(windows)]
fn ours(process: &NodeProcess) -> bool {
    lockit_node::process::listener_pid(SOCKS_PORT) == Some(process.id())
}

#[cfg(not(windows))]
fn ours(_process: &NodeProcess) -> bool {
    listening()
}

fn arti_exe(app: &AppHandle) -> Result<PathBuf, String> {
    let resources = app.path().resource_dir().map_err(|e| e.to_string())?;
    Ok(resources.join("node").join(format!("arti{}", std::env::consts::EXE_SUFFIX)))
}

impl OnionGateway {
    /// Starts the gateway if needed and waits until it takes connections.
    pub fn ensure(&self, app: &AppHandle) -> Result<(), String> {
        let mut guard = self.running.lock().map_err(|_| "Lock it's Tor is busy".to_owned())?;
        if let Some(running) = guard.as_mut() {
            if running.process.check_running().is_ok() && ours(&running.process) {
                lockit_wallet::set_onion_gateway(SOCKS_PORT);
                return Ok(());
            }
        }
        if let Some(old) = guard.take() {
            let _ = old.process.stop(Duration::from_secs(5));
        }
        lockit_wallet::set_onion_gateway(0);
        if listening() {
            return Err(format!("port {SOCKS_PORT} on this PC is already in use, so Lock it's Tor cannot start"));
        }

        let exe = arti_exe(app)?;
        // Held open from the check until it has started, so it cannot be
        // swapped in between (audit LW-13).
        let held = lockit_node::pinned::PinnedProgram::open(&exe)
            .map_err(|_| "Lock it's Tor (arti.exe) is missing from this install".to_owned())?;
        if held.sha256() != lockit_node::rules::support::ARTI_SHA256 {
            return Err("Lock it's Tor (arti.exe) does not match this build, so it was not started".into());
        }
        let data = crate::machine::data_dir(app);
        let root = data.join("arti-reading");
        for dir in ["cache", "state"] {
            std::fs::create_dir_all(root.join(dir)).map_err(|e| format!("Lock it's Tor folder: {e}"))?;
        }
        let config_file = root.join("arti.toml");
        std::fs::write(&config_file, config(&root)).map_err(|e| format!("Lock it's Tor settings: {e}"))?;
        let log = lockit_node::NodeLayout::new(&data).log_file("arti-reading");
        if let Some(dir) = log.parent() {
            let _ = std::fs::create_dir_all(dir);
        }

        let group = ProcessGroup::new().map_err(|e| e.to_string())?;
        let args = [std::ffi::OsStr::new("proxy"), std::ffi::OsStr::new("-c"), config_file.as_os_str()];
        let mut process = NodeProcess::start_with_env(&group, "arti", &exe, &args, &log, &[("ARTI_FS_DISABLE_PERMISSION_CHECKS", "1")])
            .map_err(|e| format!("Lock it's Tor did not start: {e}"))?;
        let started = Instant::now();
        while started.elapsed() < START_PATIENCE {
            if ours(&process) {
                *guard = Some(Running { process, _group: group });
                lockit_wallet::set_onion_gateway(SOCKS_PORT);
                return Ok(());
            }
            if process.check_running().is_err() {
                return Err("Lock it's Tor stopped right after starting (see arti-reading.log)".into());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let _ = process.stop(Duration::from_secs(5));
        Err("Lock it's Tor did not open within 30 seconds (see arti-reading.log)".into())
    }

    /// Stops the gateway if it runs.
    pub fn stop(&self) {
        lockit_wallet::set_onion_gateway(0);
        let running = self.running.lock().ok().and_then(|mut guard| guard.take());
        if let Some(running) = running {
            let _ = running.process.stop(Duration::from_secs(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gateway_listens_on_this_pc_only_with_its_own_folders() {
        let text = config(Path::new(r"C:\Users\me\AppData\Local\Zecky\arti-reading"));
        assert!(text.contains("socks_listen = \"127.0.0.1:9152\""), "{text}");
        assert!(text.contains("cache_dir = \"C:/Users/me/AppData/Local/Zecky/arti-reading/cache\""), "{text}");
        assert!(text.contains("state_dir = \"C:/Users/me/AppData/Local/Zecky/arti-reading/state\""), "{text}");
        assert!(!text.contains("0.0.0.0"));
    }

    #[test]
    fn only_the_shipped_arti_is_started() {
        assert!(!is_shipped_arti(b"not arti"));
        assert_eq!(lockit_node::rules::support::ARTI_SHA256.len(), 64);
        assert!(lockit_node::rules::support::ARTI_SHA256.starts_with("5803bb9c"), "Arti 2.9.0 for Windows, reproducible build of 12 Dec 2026");
    }
}
