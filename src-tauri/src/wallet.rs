//! The wallet in the app: create or restore, receive, send, and keep in sync.
//!
//! Rules this file keeps (as on Lock it Mac):
//!
//! * The 24 words live only inside the lock (`wallet-lock.json`, sealed by
//!   the owner's keys). They are shown once while creating a wallet, so they
//!   can be written down, and are otherwise opened only to sign a payment,
//!   then let go.
//! * Reading: from Go Max when it has caught up and still holds the blocks
//!   the wallet needs; otherwise from a public server (zec.rocks).
//! * Sending: over Tor by default, to two public servers. A signed payment
//!   that could not be handed over is kept, so "try again" never pays twice.

use std::{
    fs,
    path::PathBuf,
    sync::{mpsc, Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use lockit_auth::{KeyDescriptor, Secret, Vault};
use lockit_wallet::{Activity, Balance, PreparedPayment, Server, SignedPayment, Wallet};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

use crate::{go_max::GoMaxSlot, problem, source_for, ChosenKey, CommandResult, KeySummary, Problem};

const LOCK_FILE: &str = "wallet-lock.json";
/// How often the wallet looks for new blocks by itself.
const SYNC_EVERY: Duration = Duration::from_secs(25);
/// One sync pass at most this long; then a new pass asks for the network
/// block again and checks the newest blocks first (older ones continue).
const PASS: Duration = Duration::from_secs(60);
/// After a pass that stopped with blocks left: the next one this soon.
const NEXT_PASS: Duration = Duration::from_millis(500);
/// After a failed round: try again this soon, for about a minute.
const RETRY_EVERY: Duration = Duration::from_secs(15);
const QUICK_RETRIES: u32 = 4;

/// How the sync is doing, for the home screen.
#[derive(Clone, Default, Serialize)]
pub struct SyncView {
    /// "starting", "syncing", "up_to_date" or "problem".
    state: String,
    /// Where Lock it reads from.
    server: String,
    /// The last problem, in words.
    problem: Option<String>,
    /// Up to date with the newest blocks while older blocks (for a wallet
    /// just added) are still being checked.
    older: bool,
    /// Reading from a public server for the node's short break.
    on_break: bool,
    /// The short-break question waits for an answer.
    break_ask: bool,
    /// Its words (from the rules), when it waits.
    break_text: Option<String>,
    /// Go Max is on, but this round reads from a server: the status line
    /// says so (audit NEW-02).
    fell_back: bool,
}

/// The wallet's place in the app.
#[derive(Default)]
pub struct WalletSlot {
    /// Tor and "Really open the lock?" as the lock held them at its last
    /// opening, checked by the keys (audit WP5-01).
    pub(crate) sealed_switches: Mutex<Option<(Option<bool>, Option<u32>)>>,
    /// New or typed words, waiting to be sealed into the lock.
    pending: Mutex<Option<Zeroizing<String>>>,
    /// A payment worked out and waiting for "Really open the lock?".
    prepared: Mutex<Option<PreparedPayment>>,
    /// A payment signed but not yet accepted by any server.
    unsent: Mutex<Option<SignedPayment>>,
    /// When a sync round last finished well, in this session.
    last_synced: Mutex<Option<std::time::Instant>>,
    /// Blocks still open (all ranges) over the last minutes, for the pace.
    open_samples: Mutex<Vec<(std::time::Instant, u64)>>,
    /// Which payments get a message (loaded on the first scan).
    arrivals: Mutex<Option<lockit_wallet::ArrivalWatch>>,
    /// Messages waiting to be shown, oldest first.
    arrival_queue: Mutex<std::collections::VecDeque<lockit_wallet::Arrival>>,
    sync: Mutex<SyncView>,
    /// The node's short break around its stop (see go_max::break_now).
    on_break: std::sync::atomic::AtomicBool,
    break_ask: std::sync::atomic::AtomicBool,
    nudge: Mutex<Option<mpsc::Sender<()>>>,
    /// The words while the lock is open (after "Really open the lock?" and
    /// the keys). Let go when it closes, after a payment and when the
    /// window is hidden.
    opened: Mutex<Option<Zeroizing<String>>>,
    /// Counts each opening, so a timer from an earlier one does nothing.
    open_round: std::sync::atomic::AtomicU64,
    /// The Send screen is open: the 2-minute close waits (as Lock it Mac).
    send_screen: std::sync::atomic::AtomicBool,
    /// A payment is being signed or handed over: nothing closes the lock.
    sending: std::sync::atomic::AtomicBool,
    /// Recent sync problems, newest first, at most 5 (as Lock it Mac).
    problems: Mutex<Vec<SyncProblem>>,
    /// Where the last round read from, for handing payments over.
    pub(crate) reading: Mutex<Option<Server>>,
    /// Held by the sync for each pass, so the wallet's files are removed
    /// only between passes (Windows cannot remove a file that is open).
    round: Mutex<()>,
    /// Go Max notes for its page: older blocks from the server, the wallet
    /// quiet on the node, the server not answering after Go Max.
    notes: Mutex<NodeNotes>,
}

#[derive(Clone, Default)]
struct NodeNotes {
    older: Option<String>,
    quiet: bool,
    reconnected: bool,
    unsettled: Option<String>,
    /// The newest height the wallet's server told it.
    heard: u32,
    /// Go Max served blocks that did not line up with the wallet's: older
    /// blocks come from the server until they are all checked.
    gap: bool,
}

/// Go Max's notes from the sync: older blocks from the server, whether the
/// wallet went quiet on the node, and a server not answering after Go Max.
pub(crate) fn node_notes(app: &AppHandle) -> (Option<String>, bool, Option<String>) {
    app.state::<WalletSlot>().notes.lock().map(|n| (n.older.clone(), n.quiet, n.unsettled.clone())).unwrap_or_default()
}

/// The newest network height the wallet's server told it (0: none yet).
pub(crate) fn network_heard(app: &AppHandle) -> u32 {
    app.state::<WalletSlot>().notes.lock().map(|n| n.heard).unwrap_or(0)
}

/// Asks the sync for a round now.
pub(crate) fn nudge_app(app: &AppHandle) {
    nudge(&app.state::<WalletSlot>());
}

/// One sync problem, for the sync details.
#[derive(Clone, Serialize)]
pub struct SyncProblem {
    /// When (Unix seconds).
    at: i64,
    /// In words.
    message: String,
}

pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("lockit-wallet")
            .enable_all()
            .build()
            .expect("the wallet's runtime could not start")
    })
}

pub(crate) fn data_dir(app: &AppHandle) -> CommandResult<PathBuf> {
    let dir = app.path().app_local_data_dir().map_err(|e| problem(format!("the app's data folder could not be found: {e}")))?;
    fs::create_dir_all(&dir).map_err(|e| problem(format!("the app's data folder could not be created: {e}")))?;
    Ok(dir)
}

/// The wallet on screen (the main one, or another on the key ring).
pub(crate) fn wallet(app: &AppHandle) -> CommandResult<Wallet> {
    Ok(main_wallet(app)?.for_account(load_settings(app).current.as_deref()))
}

/// Whether a lock is on this PC.
fn lock_exists(app: &AppHandle) -> bool {
    data_dir(app).map(|dir| dir.join(LOCK_FILE).exists()).unwrap_or(false)
}

/// Removes the wallet's files (every wallet of the key ring lives there),
/// between two sync passes. Windows cannot remove a file that is open, so
/// it tries a few times; it says so when it still cannot, instead of
/// leaving them behind unseen (Acer test, 23 Dec).
fn remove_wallet_files(app: &AppHandle) -> CommandResult<()> {
    let dir = data_dir(app)?.join("wallet");
    let slot = app.state::<WalletSlot>();
    let _round = slot.round.lock().unwrap_or_else(|e| e.into_inner());
    let mut last = None;
    for _ in 0..10 {
        match fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
    Err(problem(format!(
        "the wallet's files could not be removed yet ({}). Close Lock it and open it again: they are removed when it starts.",
        last.map(|e| e.to_string()).unwrap_or_default()
    )))
}

/// Wallet files without a lock are left over from an erase that could not
/// finish: removed at the start and before a new wallet is made.
pub(crate) fn clear_leftover_wallet(app: &AppHandle) -> CommandResult<()> {
    let left = data_dir(app)?.join("wallet").exists() && !lock_exists(app);
    if left {
        remove_wallet_files(app)?;
    }
    Ok(())
}

pub(crate) fn main_wallet(app: &AppHandle) -> CommandResult<Wallet> {
    Ok(Wallet::new(data_dir(app)?.join("wallet")))
}

/// One extra wallet's words, sealed with a key from the main words.
#[derive(Clone, Serialize, Deserialize)]
struct RingEntry {
    id: String,
    sealed: String,
}

fn keyring_path(app: &AppHandle) -> CommandResult<PathBuf> {
    Ok(data_dir(app)?.join("keyring.json"))
}

fn load_keyring(app: &AppHandle) -> Vec<RingEntry> {
    keyring_path(app)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn save_keyring(app: &AppHandle, ring: &[RingEntry]) -> CommandResult<()> {
    let json = serde_json::to_string_pretty(ring).map_err(|e| problem(e.to_string()))?;
    let path = keyring_path(app)?;
    let fresh = path.with_extension("new.json");
    fs::write(&fresh, json).map_err(|e| problem(format!("the key ring could not be saved: {e}")))?;
    fs::rename(&fresh, &path).map_err(|e| problem(format!("the key ring could not be saved: {e}")))
}

/// A handover of the lock to the next wallet (`keyring_erase_main`), written
/// down before the new seal is made. If Lock it stops after the new seal, the
/// next opening with the new words finishes it: the key ring sealed with the
/// new words, the wallet file's lead wallet, the settings. With the old words
/// the new seal was never made, and the note goes (audit WP1-03, as Lock it
/// Mac ec3c038). Before this, a stop between the seal and the key ring left
/// the other wallets sealed with words no longer on this PC.
#[derive(Serialize, Deserialize)]
struct Handover {
    /// `handover_tag` of the new lock words.
    tag: String,
    /// The wallet the lock passes to.
    successor: String,
    /// The erased wallet, if known.
    old_main: Option<String>,
    /// The key ring, sealed with the new lock words.
    ring: Vec<RingEntry>,
}

const HANDOVER_FILE: &str = "handover.json";

/// A tag of the lock words, to tell which words a handover note belongs to.
/// One-way: it reveals nothing about the words.
fn handover_tag(phrase: &str) -> CommandResult<String> {
    use sha2::{Digest, Sha256};
    let seed = lockit_wallet::phrase_to_seed(phrase)?;
    let mut hash = Sha256::new();
    hash.update(b"zecky-lockit/handover/v1");
    hash.update(seed.expose_secret());
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn save_handover(app: &AppHandle, handover: &Handover) -> CommandResult<()> {
    let json = serde_json::to_vec(handover).map_err(|e| problem(e.to_string()))?;
    let path = data_dir(app)?.join(HANDOVER_FILE);
    let fresh = path.with_extension("new.json");
    fs::write(&fresh, json).map_err(|e| problem(format!("the handover could not be written down: {e}")))?;
    fs::rename(&fresh, &path).map_err(|e| problem(format!("the handover could not be written down: {e}")))
}

/// Everything after the new seal, in an order that can run twice: the key
/// ring, the lead wallet in the wallet file, the settings, then the note.
async fn finish_handover(app: &AppHandle, handover: Handover) -> CommandResult<()> {
    save_keyring(app, &handover.ring)?;
    let main = main_wallet(app)?;
    let id = handover.successor.clone();
    tauri::async_runtime::spawn_blocking(move || -> lockit_wallet::Result<()> {
        // Already moved (a stop after this step): nothing to do.
        if main.accounts()?.iter().any(|a| a.main && a.id == id) {
            return Ok(());
        }
        main.hand_over_to(&id)
    })
    .await
    .map_err(|e| problem(e.to_string()))??;
    let mut settings = load_settings(app);
    if let Some(old) = &handover.old_main {
        settings.names.remove(old);
    }
    settings.order.retain(|o| o != &handover.successor);
    settings.hidden.retain(|o| o != &handover.successor);
    settings.current = None;
    save_settings(app, &settings)?;
    let _ = fs::remove_file(data_dir(app)?.join(HANDOVER_FILE));
    Ok(())
}

/// On every opening: a handover note of these words is finished; one of
/// other words (the new seal was never made) or one that can't be read goes.
/// A finish that fails is tried again at the next opening.
async fn finish_interrupted_handover(app: &AppHandle, phrase: &str) {
    let Ok(path) = data_dir(app).map(|d| d.join(HANDOVER_FILE)) else { return };
    let Ok(bytes) = fs::read(&path) else { return };
    let handover = serde_json::from_slice::<Handover>(&bytes).ok();
    match (handover, handover_tag(phrase)) {
        (Some(handover), Ok(tag)) if handover.tag == tag => {
            if finish_handover(app, handover).await.is_ok() {
                crate::rules::log(app, "An interrupted handover of the lock was finished".into());
            }
        }
        _ => {
            let _ = fs::remove_file(&path);
        }
    }
}

/// The words that sign for the wallet on screen: the main words, or an
/// extra wallet's words opened with them.
fn signing_phrase(app: &AppHandle, main_phrase: &Zeroizing<String>) -> CommandResult<Zeroizing<String>> {
    phrase_of(app, main_phrase, load_settings(app).current)
}

/// The words of the wallet with this id (`None`: the main one).
fn phrase_of(app: &AppHandle, main_phrase: &Zeroizing<String>, id: Option<String>) -> CommandResult<Zeroizing<String>> {
    let Some(current) = id else { return Ok(main_phrase.clone()) };
    let entry = load_keyring(app).into_iter().find(|entry| entry.id == current);
    let Some(entry) = entry else {
        return Err(problem("this wallet is watch-only here: it is signed on your signing device"));
    };
    let seed = lockit_wallet::phrase_to_seed(main_phrase)?;
    Ok(lockit_auth::keyring::open_words(seed.expose_secret(), &entry.sealed)?)
}

fn lock_path(app: &AppHandle) -> CommandResult<PathBuf> {
    Ok(data_dir(app)?.join(LOCK_FILE))
}

pub(crate) fn read_lock(app: &AppHandle) -> CommandResult<Option<Vault>> {
    match fs::read_to_string(lock_path(app)?) {
        Ok(json) => Ok(Some(Vault::from_json(&json)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(problem(format!("the lock file could not be read: {e}"))),
    }
}

fn sapling_params(app: &AppHandle) -> CommandResult<PathBuf> {
    let dir = app.path().resource_dir().map_err(|e| problem(format!("the app's own folder could not be found: {e}")))?;
    Ok(dir.join("params"))
}

pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The owner's choices, kept in `settings.json` (nothing secret in it).
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The server chosen in Settings › Network; `None` is zec.rocks.
    server: Option<(String, u16)>,
    /// Send payments over Tor (on by default, as on Lock it Mac).
    pub(crate) tor: bool,
    /// Seconds of "Really open the lock?"; 0 is Don't ask.
    wait: u32,
    /// Ask the keys when Lock it opens and after it locked itself
    /// (key 1, "Opening Zecky" on the Mac). On by default.
    pub(crate) ask_on_start: bool,
    /// The wallet of the key ring on screen (its id); `None` is the main one.
    current: Option<String>,
    /// Names given to wallets after they were added (id → name).
    names: std::collections::BTreeMap<String, String>,
    /// The order of the key ring's chips (ids; "main" for the main wallet).
    order: Vec<String>,
    /// Wallets kept out of sight on the key ring.
    hidden: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { server: None, tor: true, wait: 10, ask_on_start: true, current: None, names: Default::default(), order: Vec::new(), hidden: Vec::new() }
    }
}

const WAITS: [u32; 4] = [10, 5, 3, 0];

fn settings_path(app: &AppHandle) -> CommandResult<PathBuf> {
    Ok(data_dir(app)?.join("settings.json"))
}

pub(crate) fn load_settings(app: &AppHandle) -> Settings {
    let mut settings: Settings = settings_path(app)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    // Tor and "Really open the lock?" come from the lock (audit WP5-01): as
    // checked by the keys at the last opening, else as the lock file says (a
    // changed lock file does not open, so a change there shows).
    let checked = app.try_state::<WalletSlot>().and_then(|slot| slot.sealed_switches.lock().ok().and_then(|s| *s));
    let (tor, wait) = checked.or_else(|| read_lock(app).ok().flatten().map(|v| (v.policy.send_over_tor, v.policy.open_wait))).unwrap_or((None, None));
    if let Some(tor) = tor {
        settings.tor = tor;
    }
    if let Some(wait) = wait.filter(|w| WAITS.contains(w)) {
        settings.wait = wait;
    }
    settings
}

/// The lock's own Tor and "Really open the lock?" values, kept as checked.
fn note_sealed_switches(app: &AppHandle, policy: &lockit_auth::Policy) {
    if let Ok(mut switches) = app.state::<WalletSlot>().sealed_switches.lock() {
        *switches = Some((policy.send_over_tor, policy.open_wait));
    }
}

pub(crate) fn save_settings(app: &AppHandle, settings: &Settings) -> CommandResult<()> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| problem(e.to_string()))?;
    fs::write(settings_path(app)?, json).map_err(|e| problem(format!("the settings could not be saved: {e}")))
}

/// The address the server choice stores for "Your own node (Go Max)".
pub(crate) const OWN_NODE_CHOICE: (&str, u16) = ("127.0.0.1", 8137);

fn server_for(choice: &Option<(String, u16)>) -> Server {
    match choice {
        None => Server::default_public(),
        Some((host, port)) if host == OWN_NODE_CHOICE.0 && *port == OWN_NODE_CHOICE.1 => Server::OwnNode { port: *port },
        Some((host, 443)) if lockit_wallet::PUBLIC_SERVERS.contains(&host.as_str()) => Server::Public { host: host.clone() },
        Some((host, port)) => Server::Custom { host: host.clone(), port: *port },
    }
}

/// The server chosen in Settings › Network.
pub(crate) fn chosen_server(app: &AppHandle) -> Server {
    server_for(&load_settings(app).server)
}

/// Where to read from now: Go Max if it has caught up and still holds the
/// blocks this wallet needs, else the chosen server.
/// Where payments are handed over directly (without Tor): where the last
/// round read from, else the chosen server.
fn reading_server(app: &AppHandle, _wallet: &Wallet) -> Server {
    app.state::<WalletSlot>().reading.lock().ok().and_then(|r| r.clone()).unwrap_or_else(|| chosen_server(app))
}

/// Where a new or restored wallet looks up its birthday (the tree state at
/// that block). Go Max is a pruned node and no longer holds old blocks, so
/// when it is the chosen server the default public server answers instead,
/// as it does for the older blocks of a sync (Acer test, 23 Dec: restoring
/// with Go Max chosen failed with "block not found").
pub(crate) fn birthday_server(app: &AppHandle) -> Server {
    let chosen = chosen_server(app);
    if matches!(chosen, Server::OwnNode { .. }) { Server::default_public() } else { chosen }
}

/// The public server for the node's short break: the one chosen in
/// Settings, or the default when Go Max was chosen.
fn public_for_break(app: &AppHandle) -> Server {
    let chosen = chosen_server(app);
    if matches!(chosen, Server::OwnNode { .. }) { Server::default_public() } else { chosen }
}

/// Where this round reads from. The node only when it has caught up and
/// still has the oldest block the wallet has to scan; otherwise the chosen
/// server, and the Go Max page says why (as on Lock it Mac).
fn choose_server(app: &AppHandle, wallet: &Wallet) -> (Server, Option<String>) {
    use lockit_node::rules::{reading, words};
    let chosen = chosen_server(app);
    // An onion server chosen by the owner is read through Lock it's own Tor
    // gateway, and Go Max does not replace it.
    let gateway = app.state::<crate::onion_gateway::OnionGateway>();
    if chosen.is_onion() {
        let note = gateway.ensure(app).err();
        return (chosen, note);
    }
    // While "Send over Tor" is on the gateway stays: payments and prices go
    // through it (beta 15), so a sync round must not stop it mid-payment.
    if !load_settings(app).tor {
        gateway.stop();
    }
    // "Your own node (Go Max)" chosen by hand: while the node can't serve
    // the wallet, Lock it reads from the default public server and says so.
    let fallback = if matches!(chosen, Server::OwnNode { .. }) { Server::default_public() } else { chosen.clone() };
    let Some(node) = app.state::<GoMaxSlot>().own_node_height(network_heard(app)) else {
        let note = matches!(chosen, Server::OwnNode { .. }).then(|| words::own_node_not_ready(&fallback.label()));
        return (fallback, note);
    };
    let own = Server::OwnNode { port: 8137 };
    let oldest = wallet.oldest_to_scan().ok().flatten();
    // After a pass whose blocks from Go Max did not line up, the older
    // blocks come from the server until none are left.
    let gap = match app.state::<WalletSlot>().notes.lock() {
        Ok(mut notes) => {
            if oldest.is_none() {
                notes.gap = false;
            }
            notes.gap
        }
        Err(_) => false,
    };
    let known = if gap { oldest.filter(|&height| height <= node) } else { reading::too_old(oldest, node) };
    let missing = known.or_else(|| {
        let has = match oldest {
            Some(height) if height <= node => runtime().block_on(Wallet::server_has_block(&own, height)),
            _ => None,
        };
        reading::missing(oldest, node, has)
    });
    match missing {
        Some(from) => {
            let label = fallback.label();
            (fallback, Some(words::older_blocks(from, &label)))
        }
        None => (own, None),
    }
}

/// Up to date with the newest blocks, and whether older ones are still open.
fn set_up_to_date(app: &AppHandle, server: &Server, older: bool) {
    if let Ok(mut sync) = app.state::<WalletSlot>().sync.lock() {
        sync.older = older;
    }
    set_sync(app, "up_to_date", server, None);
}

fn set_sync(app: &AppHandle, state: &str, server: &Server, problem: Option<String>) {
    let problem = problem.map(|text| lockit_node::rules::words::problem_line(&text));
    let slot = app.state::<WalletSlot>();
    if let (Some(message), Ok(mut list)) = (problem.as_ref(), slot.problems.lock()) {
        // The same message again within a minute is the same problem.
        let at = now();
        let repeat = list.first().is_some_and(|last| &last.message == message && at - last.at < 60);
        if !repeat {
            list.insert(0, SyncProblem { at, message: message.clone() });
            list.truncate(5);
        }
    }
    let older = state == "up_to_date" && slot.sync.lock().map(|s| s.older).unwrap_or(false);
    let on_break = slot.on_break.load(std::sync::atomic::Ordering::SeqCst);
    let break_ask = slot.break_ask.load(std::sync::atomic::Ordering::SeqCst);
    let break_text = break_ask
        .then(|| lockit_node::rules::words::break_question(crate::go_max::at_nu8_break(app, network_heard(app))));
    let fell_back = crate::machine::enabled(app) && !on_break && !server.is_onion() && !matches!(server, Server::OwnNode { .. });
    let view = SyncView { state: state.into(), server: server.label(), problem, older, on_break, break_ask, break_text, fell_back };
    if let Ok(mut sync) = slot.sync.lock() {
        *sync = view;
    };
}

/// Starts the background sync: now, then every [`SYNC_EVERY`], and at once
/// when nudged.
pub fn start_syncing(app: AppHandle) {
    use lockit_node::rules::{reading, support, words};
    let (sender, receiver) = mpsc::channel::<()>();
    if let Ok(mut nudge) = app.state::<WalletSlot>().nudge.lock() {
        *nudge = Some(sender);
    }
    std::thread::Builder::new()
        .name("lockit-sync".into())
        .spawn(move || {
            let mut failures = 0u32;
            loop {
                let mut again_soon = false;
                let mut next_pass = false;
                let round_slot = app.state::<WalletSlot>();
                let _round = round_slot.round.lock().unwrap_or_else(|e| e.into_inner());
                if let Ok(wallet) = wallet(&app) {
                    // Only a wallet a lock holds: files left after an erase
                    // are not opened again (Acer test, 23 Dec).
                    if wallet.exists() && lock_exists(&app) {
                        let slot = app.state::<WalletSlot>();
                        let was_on_node = slot.reading.lock().ok().and_then(|r| r.clone()).is_some_and(|s| matches!(s, Server::OwnNode { .. }));
                        // This node version's last block (owner's plan, 4 Dec):
                        // asked once 48 hours before; from an hour before, the
                        // node rests and, only with the owner's OK, Lock it
                        // reads from a public server. Without Go Max nothing
                        // changes. Nothing switches silently.
                        let heard = network_heard(&app);
                        let _ = crate::go_max::support_now(&app, heard);
                        let (phase, allowed) = crate::go_max::break_now(&app, heard);
                        let go_max_on = crate::machine::enabled(&app) || was_on_node;
                        let resting = go_max_on && phase == support::Break::Switch;
                        if resting {
                            crate::go_max::pause_for_break(&app);
                        }
                        let on_break = resting && allowed == Some(true);
                        let waiting = resting && allowed != Some(true);
                        slot.on_break.store(on_break, std::sync::atomic::Ordering::SeqCst);
                        slot.break_ask.store(go_max_on && phase != support::Break::Before && allowed.is_none(), std::sync::atomic::Ordering::SeqCst);
                        // "Stay on my node": while the node can't serve the
                        // wallet, wait for it instead of reading from a
                        // server (audit NEW-02). An onion server the owner
                        // chose is read as before.
                        let for_node = !on_break
                            && crate::machine::enabled(&app)
                            && crate::machine::stays_on_node(&app)
                            && !chosen_server(&app).is_onion()
                            && app.state::<GoMaxSlot>().own_node_height(heard).is_none();
                        if waiting {
                            set_sync(&app, "waiting_update", &Server::OwnNode { port: 8137 }, None);
                        } else if for_node {
                            set_sync(&app, "waiting_node", &Server::OwnNode { port: 8137 }, None);
                        } else {
                            let (server, older) = if on_break { (public_for_break(&app), None) } else { choose_server(&app, &wallet) };
                            let on_node = matches!(server, Server::OwnNode { .. });
                            if let Ok(mut notes) = slot.notes.lock() {
                                notes.older = older;
                            }
                            // While older blocks are checked, each new pass stays
                            // "up to date" (the newest blocks were checked a minute ago).
                            let checking_older = slot.sync.lock().map(|s| s.state == "up_to_date" && s.older).unwrap_or(false);
                            if !checking_older {
                                set_sync(&app, "syncing", &server, None);
                            }
                            match runtime().block_on(wallet.sync_for(&server, PASS)) {
                                Ok(finished) if !finished && !newest_checked_now(&app, &wallet) => {
                                    // Still behind on the newest blocks: carry on at once.
                                    failures = 0;
                                    next_pass = true;
                                    set_sync(&app, "syncing", &server, None);
                                    note_arrivals(&app, false);
                                }
                                Ok(finished) => {
                                    failures = 0;
                                    note_arrivals(&app, true);
                                    next_pass = !finished;
                                    if let Ok(mut at) = slot.last_synced.lock() {
                                        *at = Some(std::time::Instant::now());
                                    }
                                    set_up_to_date(&app, &server, !finished);
                                    if let Ok(mut reading_now) = slot.reading.lock() {
                                        *reading_now = Some(server.clone());
                                    }
                                    if let Ok(balance) = wallet.balance() {
                                        crate::rules::note_synced_height(&app, balance.chain_tip, &server);
                                        // The wallet quiet on the node: the node is 12 or
                                        // more blocks ahead of what the wallet heard.
                                        let node_blocks = app.state::<GoMaxSlot>().status_now().map(|s| s.height).unwrap_or(0);
                                        if let Ok(mut notes) = slot.notes.lock() {
                                            notes.heard = notes.heard.max(balance.chain_tip);
                                            notes.unsettled = None;
                                            let quiet = on_node && reading::wallet_quiet(node_blocks, balance.chain_tip);
                                            if quiet && !notes.reconnected {
                                                // Connect once more (every round opens a fresh connection).
                                                notes.reconnected = true;
                                                again_soon = true;
                                            }
                                            if !quiet {
                                                notes.reconnected = false;
                                            }
                                            notes.quiet = quiet;
                                        }
                                    }
                                }
                                Err(error) if on_node && reading::blocks_do_not_line_up(&error.to_string()) => {
                                    // Go Max's blocks did not line up with the wallet's:
                                    // the older blocks come from the server from now on,
                                    // and the next pass starts at once (25 Nov, Acer).
                                    if let Ok(mut notes) = slot.notes.lock() {
                                        notes.gap = true;
                                    }
                                    next_pass = true;
                                }
                                Err(error) => {
                                    failures += 1;
                                    again_soon = failures <= QUICK_RETRIES;
                                    // Go Max handed the wallet back and the server does
                                    // not answer: keep trying for a minute, and say so.
                                    let handed_back = was_on_node && !on_node;
                                    let text = if handed_back { words::unsettled(&server.label()) } else { error.to_string() };
                                    if let Ok(mut notes) = slot.notes.lock() {
                                        notes.unsettled = handed_back.then(|| text.clone());
                                        if !handed_back {
                                            notes.unsettled = None;
                                        }
                                    }
                                    if !handed_back {
                                        if let Ok(mut reading_now) = slot.reading.lock() {
                                            *reading_now = Some(server.clone());
                                        }
                                    }
                                    set_sync(&app, "problem", &server, Some(text));
                                }
                            }
                        }
                    }
                }
                drop(_round);
                let wait = if next_pass { NEXT_PASS } else if again_soon { RETRY_EVERY } else { SYNC_EVERY };
                match receiver.recv_timeout(wait) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                // Several nudges in a row need only one sync.
                while receiver.try_recv().is_ok() {}
            }
        })
        .expect("the sync could not start");
}

pub(crate) fn nudge_slot(slot: &WalletSlot) {
    nudge(slot);
}

fn nudge(slot: &WalletSlot) {
    if let Ok(nudge) = slot.nudge.lock() {
        if let Some(sender) = nudge.as_ref() {
            let _ = sender.send(());
        }
    }
}

/// What the home screen shows.
#[derive(Serialize)]
pub struct Overview {
    exists: bool,
    keys: Vec<KeySummary>,
    balance: Option<Balance>,
    sync: SyncView,
    unsent: bool,
    lock_open: bool,
    problems: Vec<SyncProblem>,
    settings: Settings,
    /// Every wallet on the key ring, the main one first.
    wallets: Vec<lockit_wallet::AccountInfo>,
    /// Blocks still to check and the time left.
    pace: Pace,
}

/// The wallet at a glance.
#[tauri::command]
pub async fn wallet_overview(app: AppHandle, slot: State<'_, WalletSlot>) -> CommandResult<Overview> {
    let lock = read_lock(&app)?;
    let keys = lock
        .as_ref()
        .map(|vault| vault.keys.iter().map(|key| KeySummary { kind: key.kind, label: key.label.clone() }).collect())
        .unwrap_or_default();
    let wallet = wallet(&app)?;
    let exists = lock.is_some() && wallet.exists();
    let (balance, wallets) = if exists {
        tauri::async_runtime::spawn_blocking(move || (wallet.balance().ok(), wallet.accounts().unwrap_or_default()))
            .await
            .unwrap_or((None, Vec::new()))
    } else {
        (None, Vec::new())
    };
    let sync = slot.sync.lock().map(|s| s.clone()).unwrap_or_default();
    restore_unsent(&app, &slot);
    let unsent = slot.unsent.lock().map(|u| u.is_some()).unwrap_or(false);
    let lock_open = slot.opened.lock().map(|o| o.is_some()).unwrap_or(false);
    let problems = slot.problems.lock().map(|p| p.clone()).unwrap_or_default();
    let settings = load_settings(&app);
    let mut wallets = wallets;
    for wallet in &mut wallets {
        if let Some(name) = settings.names.get(&wallet.id) {
            wallet.name = name.clone();
        }
    }
    let pace = balance.as_ref().map(|b| pace(&app, &slot, b)).unwrap_or_default();
    Ok(Overview { exists, keys, balance, sync, unsent, lock_open, problems, settings, wallets, pace })
}

/// 24 new words, to be written down. Kept until sealed or forgotten.
#[tauri::command]
pub fn wallet_new_words(window: WebviewWindow, slot: State<'_, WalletSlot>) -> CommandResult<Vec<String>> {
    hide_from_capture(&window);
    let phrase = lockit_wallet::new_phrase();
    let words = phrase.split(' ').map(str::to_owned).collect();
    *slot.pending.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(phrase);
    Ok(words)
}

/// Checks typed words for a restore and keeps them until sealed.
#[tauri::command]
pub fn wallet_use_words(slot: State<'_, WalletSlot>, words: String) -> CommandResult<()> {
    let words = Zeroizing::new(words);
    lockit_wallet::validate_phrase(&words)?;
    let normalized = Zeroizing::new(words.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" "));
    *slot.pending.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(normalized);
    Ok(())
}

/// Lets go of words that were not sealed (the owner went back).
#[tauri::command]
pub fn wallet_forget_words(slot: State<'_, WalletSlot>) {
    if let Ok(mut pending) = slot.pending.lock() {
        *pending = None;
    }
}

/// For a restore: the month and year the words were made, or, when the
/// owner has it, the exact birthday block (it wins).
#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct MadeIn {
    pub(crate) year: i32,
    pub(crate) month: u32,
    pub(crate) block: Option<u32>,
}

impl MadeIn {
    /// The block to start scanning from.
    pub(crate) fn birthday(&self, tip: u32) -> u32 {
        match self.block {
            Some(block) => block.clamp(lockit_wallet::SAPLING_ACTIVATION, tip.max(lockit_wallet::SAPLING_ACTIVATION)),
            None => lockit_wallet::estimate_birthday(self.year, self.month, tip, now()),
        }
    }
}

/// Creates the wallet from the pending words and seals them into a new lock.
///
/// The wallet is made first (it needs the network); if sealing then fails or
/// is cancelled, it is removed again and nothing is left behind.
#[tauri::command]
pub async fn wallet_create(
    app: AppHandle,
    window: WebviewWindow,
    slot: State<'_, WalletSlot>,
    keys: Vec<ChosenKey>,
    made_in: Option<MadeIn>,
) -> CommandResult<()> {
    if read_lock(&app)?.is_some() {
        return Err(problem("there is already a wallet on this PC"));
    }
    let phrase = slot.pending.lock().map_err(|_| problem("the app is in an unknown state"))?.clone()
        .ok_or_else(|| problem("the words are missing; start again"))?;
    #[cfg(windows)]
    let handle = crate::raw_window_handle(&window);
    #[cfg(not(windows))]
    let handle = {
        let _ = &window;
        0
    };
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<()> {
        let wallet = wallet(&app2)?;
        let dir = data_dir(&app2)?.join("wallet");
        if dir.exists() && !wallet.exists() {
            // Left over from an attempt that did not finish.
            let _ = fs::remove_dir_all(&dir);
        }
        // Or from an erase that could not remove them: no lock holds them.
        clear_leftover_wallet(&app2)?;
        let seed = lockit_wallet::phrase_to_seed(&phrase)?;
        let server = birthday_server(&app2);
        let birthday = match made_in {
            Some(made) => {
                let tip = runtime().block_on(Wallet::chain_tip(&server))?;
                Some(made.birthday(tip))
            }
            None => None,
        };
        runtime().block_on(wallet.create(&seed, birthday, &server))?;

        let sealed = (|| -> CommandResult<Vault> {
            let mut enrolled: Vec<(KeyDescriptor, Secret)> = Vec::with_capacity(keys.len());
            for chosen in &keys {
                let mut source = source_for(chosen.kind, chosen.passphrase.as_deref(), handle)?;
                enrolled.push(source.enroll(chosen.label.trim())?);
            }
            Ok(Vault::seal(phrase.as_bytes(), enrolled)?)
        })();
        let vault = match sealed {
            Ok(vault) => vault,
            Err(error) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(error);
            }
        };
        let json = vault.to_json()?;
        fs::write(lock_path(&app2)?, json).map_err(|e| {
            let _ = fs::remove_dir_all(&dir);
            problem(format!("the lock could not be saved: {e}"))
        })?;
        Ok(())
    })
    .await
    .map_err(|e| problem(format!("creating the wallet stopped unexpectedly: {e}")))??;

    wallet_forget_words(slot.clone());
    nudge(&slot);
    Ok(())
}

/// The address to receive on, and its QR code.
#[derive(Serialize)]
pub struct Receive {
    address: String,
    qr: String,
}

/// The shielded address to receive on.
#[tauri::command]
pub async fn wallet_receive(app: AppHandle) -> CommandResult<Receive> {
    let wallet = wallet(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<Receive> {
        let address = wallet.receive_address()?;
        let qr = lockit_wallet::qr_svg(&address)?;
        Ok(Receive { address, qr })
    })
    .await
    .map_err(|e| problem(e.to_string()))?
}

/// The wallet's transparent address and its QR code, for the Transparent
/// tab of Receive (as on Lock it iPhone and Mac): one fixed address per
/// wallet, for senders that cannot pay a shielded address.
#[tauri::command]
pub async fn wallet_receive_transparent(app: AppHandle) -> CommandResult<Receive> {
    let wallet = wallet(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<Receive> {
        let address = wallet.transparent_address()?;
        let qr = lockit_wallet::qr_svg(&address)?;
        Ok(Receive { address, qr })
    })
    .await
    .map_err(|e| problem(e.to_string()))?
}

/// One shielded address with how many payments it received.
#[derive(Serialize)]
pub struct HandedOut {
    address: String,
    paid: u32,
}

/// Every shielded address the wallet has handed out (Receive › All addresses).
#[tauri::command]
pub async fn wallet_all_addresses(app: AppHandle) -> CommandResult<Vec<HandedOut>> {
    let wallet = wallet(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<Vec<HandedOut>> {
        Ok(wallet.all_addresses()?.into_iter().map(|(address, paid)| HandedOut { address, paid }).collect())
    })
    .await
    .map_err(|e| problem(e.to_string()))?
}

/// The QR code of a payment request (Receive › Request an amount). Only a
/// zcash: request, kept short.
#[tauri::command]
pub fn wallet_request_qr(request: String) -> CommandResult<String> {
    if !request.starts_with("zcash:") || request.len() > 600 {
        return Err(problem("That is not a payment request."));
    }
    Ok(lockit_wallet::qr_svg(&request)?)
}

/// The newest payments in and out.
#[tauri::command]
pub async fn wallet_activity(app: AppHandle) -> CommandResult<Vec<Activity>> {
    let wallet = wallet(&app)?;
    tauri::async_runtime::spawn_blocking(move || Ok(wallet.activity(1000)?))
        .await
        .map_err(|e| problem(e.to_string()))?
}

/// A payment worked out, before the lock is opened.
#[derive(Serialize)]
pub struct Prepared {
    to: String,
    amount: u64,
    fee: u64,
    total: u64,
}

/// "1.5", "0.001" or "1,5" in ZEC, to zatoshis. At most 8 decimals.
fn parse_zec(text: &str) -> CommandResult<u64> {
    lockit_wallet::parse_zec(text).map_err(problem)
}

/// Nothing is priced or signed until the wallet is up to date: a good sync
/// round in this session (the last two minutes) and at most 3 blocks behind
/// the network, the same rule as Lock it Mac. A payment built on an old view
/// of the chain gets a "valid until" block that can already be in the past,
/// and the network refuses it as expired (Mac, 21 Nov 2026: about 1,000
/// blocks behind right after starting).
pub(crate) fn ready_to_send(app: &AppHandle, slot: &WalletSlot, wallet: &Wallet) -> CommandResult<()> {
    // Every way out passes here: a watch wallet never pays (the engine
    // refuses too: it was imported view-only).
    let current = load_settings(app).current;
    if current.is_some() && wallet.accounts().unwrap_or_default().iter().any(|a| Some(&a.id) == current.as_ref() && a.view_only) {
        return Err(problem("This is a watch-only wallet: Lock it can never spend from it. Nothing was sent."));
    }
    let fresh = slot
        .last_synced
        .lock()
        .ok()
        .and_then(|at| *at)
        .is_some_and(|at| at.elapsed() < Duration::from_secs(120));
    let balance = wallet.balance().ok();
    let network = balance.as_ref().map(|b| b.chain_tip).unwrap_or(0).max(network_heard(app));
    let scanned = balance.as_ref().map(|b| b.scanned_height).unwrap_or(0);
    let to_scan = balance.as_ref().map(|b| b.to_scan.clone()).unwrap_or_default();
    // The newest blocks are what a payment is built on, and the paying
    // wallet's own blocks from its start must be checked too: a wallet just
    // added with an older start waits, the others send (as Lock it Mac).
    let own_start = balance.as_ref().map(|b| b.birthday).unwrap_or(0);
    let check = send_check(network, scanned, &to_scan, own_start);
    if fresh && check.is_ok() {
        return Ok(());
    }
    if let (true, Err(SendWait::OlderBlocks { since })) = (fresh, &check) {
        return Err(problem(lockit_node::rules::words::older_blocks_before_send(*since)));
    }
    nudge(slot);
    Err(problem(lockit_node::rules::words::catching_up_before_send(if fresh { scanned } else { 0 }, network)))
}

use lockit_node::rules::{minutes_left, newest_checked, open_count, own_checked, send_check, SendWait, NEWEST_WINDOW};

/// The newest blocks are checked now, against the newest network block heard.
fn newest_checked_now(app: &AppHandle, wallet: &Wallet) -> bool {
    let Ok(balance) = wallet.balance() else { return false };
    let network = balance.chain_tip.max(network_heard(app));
    newest_checked(&balance.to_scan, network, NEWEST_WINDOW)
}

/// The payments announced before, newest last, kept across restarts.
const ANNOUNCED_FILE: &str = "announced.json";

/// After a scan: new payments of every wallet that are news get a message
/// (as Lock it Mac's noteArrivals). `current`: Lock it is up to date.
fn note_arrivals(app: &AppHandle, current: bool) {
    let Ok(main) = main_wallet(app) else { return };
    let Ok(lines) = main.incoming(200) else { return };
    let network = main.balance().map(|b| b.chain_tip).unwrap_or(0).max(network_heard(app));
    let path = data_dir(app).map(|d| d.join(ANNOUNCED_FILE)).ok();
    let slot = app.state::<WalletSlot>();
    let at = now();
    let (new, announced) = {
        let Ok(mut guard) = slot.arrivals.lock() else { return };
        let watch = guard.get_or_insert_with(|| {
            let before = path.as_ref().and_then(|p| fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            lockit_wallet::ArrivalWatch::new(before)
        });
        let new = watch.note(&lines, current, at, |block, time, since| lockit_node::rules::is_news(block, time, network, since, at));
        (new, watch.announced())
    };
    if new.is_empty() {
        return;
    }
    if let (Some(path), Ok(bytes)) = (path, serde_json::to_vec(&announced)) {
        let _ = fs::write(path, bytes);
    }
    if let Ok(mut queue) = slot.arrival_queue.lock() {
        queue.extend(new);
    };
}

/// The selected wallet's payments as a CSV file (as Lock it Mac's Export
/// CSV…): a Save dialog, then the file. `offsets`: minutes east of UTC at
/// each payment's time (the screen knows summer time), `today_offset` for
/// the rest; `name`: the wallet's name for the file name. Returns the saved
/// file's name and whether older blocks are still checked (the file may
/// miss payments), or None when the dialog was closed.
#[tauri::command]
pub async fn wallet_export_csv(
    app: AppHandle,
    name: String,
    offsets: std::collections::HashMap<String, i32>,
    today_offset: i32,
) -> CommandResult<Option<(String, bool)>> {
    use tauri_plugin_dialog::DialogExt;
    let wallet = wallet(&app)?;
    let heard = network_heard(&app);
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<Option<(String, bool)>> {
        let activity = wallet.activity(100_000)?;
        let memos = wallet.memos()?;
        let (contacts, _) = saved_contacts(&app);
        let mut rows = Vec::new();
        for item in &activity {
            // A payment to several recipients: a row for each (Mac build 18).
            if item.recipients.is_some_and(|n| n > 1) {
                let lines = wallet.paid_lines(&item.txid).unwrap_or_default();
                if lines.len() > 1 {
                    rows.extend(lockit_wallet::csv::rows(item, &lines, |a| name_of(&contacts, a)));
                    continue;
                }
            }
            rows.push(lockit_wallet::csv::row(item, memos.get(&item.txid).cloned()));
        }
        let bytes = lockit_wallet::csv::file(&rows, |time| time.and_then(|t| offsets.get(&t.to_string()).copied()).unwrap_or(today_offset));
        let file_name = lockit_wallet::csv::file_name(&name, lockit_wallet::csv::today(now(), today_offset));
        let Some(path) = app.dialog().file().set_file_name(&file_name).add_filter("CSV", &["csv"]).blocking_save_file() else {
            return Ok(None);
        };
        let path = path.into_path().map_err(|_| problem("Lock it could not save there. Choose a folder on this PC."))?;
        fs::write(&path, bytes).map_err(|e| problem(format!("Could not save: {e}")))?;
        let saved = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(file_name);
        let balance = wallet.balance()?;
        let network = balance.chain_tip.max(heard);
        let may_miss = !own_checked(&balance.to_scan, balance.birthday, network);
        Ok(Some((saved, may_miss)))
    })
    .await
    .map_err(|e| problem(format!("the export stopped unexpectedly: {e}")))?
}

/// The next arrival message to show, if any (the screen asks when it is free).
#[tauri::command]
pub fn wallet_take_arrival(slot: State<'_, WalletSlot>) -> Option<lockit_wallet::Arrival> {
    slot.arrival_queue.lock().ok().and_then(|mut queue| queue.pop_front())
}

/// Blocks still to check and the time left, from blocks checked per minute.
#[derive(Clone, Default, Serialize)]
pub struct Pace {
    /// Blocks below the network block still to check, all wallets.
    open: u64,
    /// About this many minutes to go; None until the pace is known.
    minutes: Option<u64>,
    /// The newest blocks are checked (older ones may still be open).
    newest_checked: bool,
    /// The selected wallet's own blocks, from its start, are all checked.
    own_checked: bool,
}

/// Notes how many blocks are open now and works out the pace.
fn pace(app: &AppHandle, slot: &WalletSlot, balance: &Balance) -> Pace {
    let network = balance.chain_tip.max(network_heard(app));
    let open = open_count(&balance.to_scan, network);
    let now = std::time::Instant::now();
    let samples = slot
        .open_samples
        .lock()
        .map(|mut list| {
            if list.last().map_or(true, |&(at, _)| now.duration_since(at) >= Duration::from_secs(2)) {
                list.push((now, open));
            }
            // A drop to zero or a new wallet starts a new count.
            if list.len() >= 2 && list[list.len() - 1].1 > list[list.len() - 2].1 {
                let last = list[list.len() - 1];
                list.clear();
                list.push(last);
            }
            list.retain(|&(at, _)| now.duration_since(at) <= Duration::from_secs(180));
            let start = list.first().map(|&(at, _)| at).unwrap_or(now);
            list.iter().map(|&(at, n)| (at.duration_since(start).as_secs_f64(), n)).collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Pace {
        open,
        minutes: minutes_left(open, &samples),
        newest_checked: newest_checked(&balance.to_scan, network, NEWEST_WINDOW),
        own_checked: own_checked(&balance.to_scan, balance.birthday, network),
    }
}

/// The NU8 safety net: while the network is on NU8 and this engine is not,
/// nothing is prepared, signed or sent (in memory only; clears by itself).
pub(crate) fn nu8_pause(app: &AppHandle) -> CommandResult<()> {
    // By the server's branch, or by NU8's official height (whichever first).
    // An engine that knows NU8 (beta 15 on) never pauses for it.
    let past_nu8 = !lockit_wallet::upgrade::engine_knows_nu8()
        && network_heard(app) >= lockit_wallet::upgrade::NU8_MAINNET_HEIGHT;
    if lockit_wallet::upgrade::upgrade_ahead() || past_nu8 {
        let height = app.state::<GoMaxSlot>().nu8_height().or(Some(lockit_wallet::upgrade::NU8_MAINNET_HEIGHT));
        return Err(problem(lockit_node::rules::words::nu8_sending_paused(height)));
    }
    Ok(())
}

/// NU8 Phase 1 (debug builds only): own node first, else 2-of-3 public
/// servers over Tor. Sending pauses from 40 blocks before an agreed height.
/// Asked at the moment a payment is worked out; nothing is stored.
pub(crate) async fn nu8_phase1(app: &AppHandle) -> CommandResult<()> {
    use lockit_wallet::nu8::{self, Decision, Said};
    let reading_own = matches!(reading_server(app, &wallet(app)?), Server::OwnNode { .. });
    let outcome = nu8::check(nu8::ENABLED, || async {
        let own = if reading_own { app.state::<GoMaxSlot>().nu8_said() } else { None };
        if matches!(own, Some(Said::Nothing | Said::Nu8At(_))) {
            return (own, Vec::new());
        }
        let public = match wallet(app) {
            Ok(w) => w.nu8_public_claims().await,
            Err(_) => nu8::QUORUM.iter().map(|(_, who)| (*who, Said::NoAnswer)).collect(),
        };
        (own, public)
    })
    .await;
    let Some((decision, line)) = outcome else { return Ok(()) };
    eprintln!("{line}");
    if nu8::pauses(decision, network_heard(app)) {
        if let Decision::Nu8At(height) = decision {
            return Err(problem(lockit_node::rules::words::nu8_paused_before(height)));
        }
    }
    Ok(())
}

/// The waiting payment's file, next to the wallet.
const UNSENT_FILE: &str = "unsent-payment.json";

/// Writes (or, with `None`, removes) the waiting payment's file.
fn keep_unsent_on_disk(app: &AppHandle, payment: Option<&SignedPayment>) {
    let Ok(dir) = data_dir(app) else { return };
    let path = dir.join(UNSENT_FILE);
    match payment {
        Some(payment) => {
            if let Ok(json) = serde_json::to_vec(payment) {
                let tmp = path.with_extension("new.json");
                if fs::write(&tmp, json).is_ok() {
                    let _ = fs::rename(&tmp, &path);
                }
            }
        }
        None => {
            let _ = fs::remove_file(&path);
        }
    }
}

/// After a restart: a payment that was signed but not handed over waits
/// again for "Send again" (or is dropped once it has expired).
fn restore_unsent(app: &AppHandle, slot: &WalletSlot) {
    let Ok(mut unsent) = slot.unsent.lock() else { return };
    if unsent.is_some() {
        return;
    }
    let Ok(dir) = data_dir(app) else { return };
    if let Ok(bytes) = fs::read(dir.join(UNSENT_FILE)) {
        match serde_json::from_slice::<SignedPayment>(&bytes) {
            Ok(payment) => *unsent = Some(payment),
            Err(_) => keep_unsent_on_disk(app, None),
        }
    }
}

/// A signed payment that never got through and has since expired is
/// dropped: it was never paid. Says so once; a payment that is still valid
/// keeps waiting for "Send again".
fn check_waiting_payment(app: &AppHandle, slot: &WalletSlot) -> CommandResult<()> {
    restore_unsent(app, slot);
    let mut unsent = slot.unsent.lock().map_err(|_| problem("the app is in an unknown state"))?;
    let Some(waiting) = unsent.as_ref() else { return Ok(()) };
    if waiting.expired_at(network_heard(app)) {
        let name = waiting.short_name();
        *unsent = None;
        keep_unsent_on_disk(app, None);
        return Err(problem(lockit_node::rules::words::waiting_payment_expired(&name)));
    }
    Err(problem(format!("{} is still waiting to be handed to the network; send that one first", waiting.short_name())))
}

/// Works out a payment and its fee. Nothing is signed or sent.
#[tauri::command]
pub async fn wallet_prepare(
    app: AppHandle,
    slot: State<'_, WalletSlot>,
    to: String,
    amount: String,
    memo: Option<String>,
    max: Option<bool>,
    fee_included: Option<bool>,
) -> CommandResult<Prepared> {
    nu8_pause(&app)?;
    nu8_phase1(&app).await?;
    check_waiting_payment(&app, &slot)?;
    let max = max.unwrap_or(false);
    let fee_included = fee_included.unwrap_or(false) && !max;
    let zats = if max { 0 } else { parse_zec(&amount)? };
    if let Some(policy) = read_lock(&app)?.map(|v| v.policy) {
        if policy.only_saved && !policy.contacts.iter().any(|c| c.address == to.trim()) {
            return Err(problem("only saved addresses can be used; pick one from your address book, or change the rule in Settings"));
        }
    }
    let wallet = wallet(&app)?;
    ready_to_send(&app, &slot, &wallet)?;
    let payment = tauri::async_runtime::spawn_blocking(move || {
        if max {
            wallet.prepare_max(&to, memo.as_deref())
        } else if fee_included {
            wallet.prepare_fee_included(&to, zats, memo.as_deref())
        } else {
            wallet.prepare(&to, zats, memo.as_deref())
        }
    })
        .await
        .map_err(|e| problem(e.to_string()))??;
    let view = Prepared { to: payment.to.clone(), amount: payment.amount, fee: payment.fee, total: payment.amount + payment.fee };
    *slot.prepared.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(payment);
    Ok(view)
}

/// The saved addresses (name, address), readable without opening the lock.
fn saved_contacts(app: &AppHandle) -> (Vec<(String, String)>, bool) {
    match read_lock(app).ok().flatten() {
        Some(v) => (v.policy.contacts.iter().map(|c| (c.name.clone(), c.address.clone())).collect(), v.policy.only_saved),
        None => (Vec::new(), false),
    }
}

/// The address saved under this name (any case).
fn address_named(contacts: &[(String, String)], name: &str) -> Option<String> {
    let n = name.trim().to_lowercase();
    contacts.iter().find(|(saved, _)| saved.to_lowercase() == n).map(|(_, a)| a.clone())
}

/// The name an address is saved under.
fn name_of(contacts: &[(String, String)], address: &str) -> Option<String> {
    contacts.iter().find(|(_, a)| a == address.trim()).map(|(n, _)| n.clone())
}

/// A pasted request: one recipient (the normal Send form), or several (the
/// several-recipients screen, rows to check or change).
#[derive(Serialize)]
pub struct ReadRequest {
    single: Option<lockit_wallet::PaymentRequest>,
    rows: Option<Vec<lockit_wallet::batch::BatchRow>>,
}

/// Reads a payment request ("zcash:..."). A request for several recipients
/// is read in full, every field checked, or refused as a whole (Lock it Mac
/// build 18).
#[tauri::command]
pub fn wallet_read_request(app: AppHandle, text: String) -> CommandResult<ReadRequest> {
    match lockit_wallet::batch::batch_from(&text) {
        Ok(Some(payments)) => {
            let (contacts, _) = saved_contacts(&app);
            Ok(ReadRequest { single: None, rows: Some(lockit_wallet::batch::rows_from(&payments, |a| name_of(&contacts, a))) })
        }
        Ok(None) => Ok(ReadRequest { single: Some(lockit_wallet::parse_payment_request(&text).map_err(|e| problem(e.to_string().replace("this is not a Zcash address Lock it can pay: ", "")))?), rows: None }),
        Err(problem_) => Err(problem(problem_.to_string())),
    }
}

/// For each row, what is wrong with it (if anything), for the red marks on
/// the several-recipients screen. Row numbers count the filled rows.
#[tauri::command]
pub fn wallet_check_rows(app: AppHandle, rows: Vec<lockit_wallet::batch::BatchRow>) -> Vec<Option<String>> {
    let (contacts, _) = saved_contacts(&app);
    let mut number = 0;
    rows.iter()
        .map(|row| {
            if row.is_empty() {
                return None;
            }
            number += 1;
            lockit_wallet::batch::row_problem(row, number, &|t| address_named(&contacts, t), &|t| lockit_wallet::is_valid_address(t))
                .map(|p| p.to_string())
        })
        .collect()
}

/// Several recipients pasted into one field, or a list to import (file or
/// clipboard text): rows, or `None` for one recipient. One bad line refuses
/// the whole list.
#[tauri::command]
pub fn wallet_rows_from_text(text: String, list: bool) -> CommandResult<Option<Vec<lockit_wallet::batch::BatchRow>>> {
    if list {
        return Ok(Some(lockit_wallet::batch::import_list(&text).map_err(|e| problem(e.to_string()))?));
    }
    lockit_wallet::batch::pasted(&text, &|t| lockit_wallet::is_valid_address(t)).map_err(|e| problem(e.to_string()))
}

/// One recipient on the receipt.
#[derive(Serialize)]
pub struct PreparedLine {
    /// A saved name, or the address.
    to: String,
    address: String,
    amount: u64,
    note: Option<String>,
}

/// A payment to several recipients, worked out (nothing signed or sent).
#[derive(Serialize)]
pub struct PreparedBatch {
    lines: Vec<PreparedLine>,
    amount: u64,
    fee: u64,
    total: u64,
}

/// Works out one payment to every row: all of them, or none (Lock it Mac's
/// planBatch). Only with Lock it's own key, not with a signing device.
#[tauri::command]
pub async fn wallet_prepare_batch(
    app: AppHandle,
    slot: State<'_, WalletSlot>,
    rows: Vec<lockit_wallet::batch::BatchRow>,
) -> CommandResult<PreparedBatch> {
    nu8_pause(&app)?;
    nu8_phase1(&app).await?;
    check_waiting_payment(&app, &slot)?;
    let (contacts, only_saved) = saved_contacts(&app);
    let payments = lockit_wallet::batch::request_from_rows(&rows, &|t| address_named(&contacts, t), &|t| lockit_wallet::is_valid_address(t))
        .map_err(|e| problem(e.to_string()))?;
    lockit_wallet::batch::check_batch(&payments, only_saved, &|a| name_of(&contacts, a).is_some()).map_err(|e| problem(e.to_string()))?;
    let wallet = wallet(&app)?;
    let current = load_settings(&app).current;
    if current.is_some() && wallet.accounts().unwrap_or_default().iter().any(|a| Some(&a.id) == current.as_ref() && a.watch_only) {
        return Err(problem("Paying several recipients works with Lock it's own key only, not with a signing device. Nothing was sent."));
    }
    ready_to_send(&app, &slot, &wallet)?;
    let for_engine = payments.clone();
    let payment = tauri::async_runtime::spawn_blocking(move || wallet.prepare_batch(&for_engine))
        .await
        .map_err(|e| problem(e.to_string()))??;
    let lines = payments
        .iter()
        .map(|p| PreparedLine {
            to: name_of(&contacts, &p.address).unwrap_or_else(|| p.address.clone()),
            address: p.address.clone(),
            amount: p.amount.as_deref().and_then(lockit_wallet::batch::zats_of).unwrap_or(0),
            note: p.memo.clone(),
        })
        .collect();
    let view = PreparedBatch { lines, amount: payment.amount, fee: payment.fee, total: payment.amount + payment.fee };
    *slot.prepared.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(payment);
    Ok(view)
}

/// Who a sent payment paid, for the details of a payment to several.
#[tauri::command]
pub async fn wallet_paid_lines(app: AppHandle, txid: String) -> CommandResult<Vec<PreparedLine>> {
    let wallet = wallet(&app)?;
    let (contacts, _) = saved_contacts(&app);
    let lines = tauri::async_runtime::spawn_blocking(move || wallet.paid_lines(&txid))
        .await
        .map_err(|e| problem(e.to_string()))??;
    Ok(lines
        .into_iter()
        .map(|l| PreparedLine { to: name_of(&contacts, &l.address).unwrap_or_else(|| l.address.clone()), address: l.address, amount: l.amount, note: l.note })
        .collect())
}

/// A payment that the network accepted.
#[derive(Serialize)]
pub struct Sent {
    txids: Vec<String>,
    accepted_by: Vec<String>,
}

pub(crate) async fn broadcast(app: &AppHandle, slot: &WalletSlot, signed: SignedPayment, over_tor: bool) -> CommandResult<Sent> {
    let wallet = wallet(app)?;
    let server = reading_server(app, &wallet);
    // Over Tor: Lock it's Tor (arti.exe) carries the payment (beta 15). If it
    // can't start, nothing is sent, and the payment waits to be tried again.
    let gateway_app = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        if over_tor {
            if let Err(why) = gateway_app.state::<crate::onion_gateway::OnionGateway>().ensure(&gateway_app) {
                return (signed, Err((0, lockit_wallet::Error::Tor(why))));
            }
        }
        let outcome = runtime().block_on(wallet.broadcast(&signed, &server, over_tor));
        (signed, outcome)
    })
    .await
    .map_err(|e| problem(e.to_string()))?;
    match result {
        (signed, Ok(accepted_by)) => {
            keep_unsent_on_disk(app, None);
            nudge(slot);
            Ok(Sent { txids: signed.txids, accepted_by })
        }
        (signed, Err((done, error))) => {
            if done > 0 {
                // Part went through (TEX step 1): keep only the rest waiting.
                let rest = signed.without_first(done);
                keep_unsent_on_disk(app, Some(&rest));
                if let Ok(mut unsent) = slot.unsent.lock() {
                    *unsent = Some(rest);
                }
                nudge(slot);
                return Err(Problem { unsent: true, ..problem(lockit_node::rules::words::partly_refused(&error.to_string())) });
            }
            let name = signed.short_name();
            if signed.expired_at(network_heard(app)) {
                // Refused because it is too late: never paid, nothing to resend.
                keep_unsent_on_disk(app, None);
                return Err(problem(lockit_node::rules::words::waiting_payment_expired(&name)));
            }
            keep_unsent_on_disk(app, Some(&signed));
            if let Ok(mut unsent) = slot.unsent.lock() {
                *unsent = Some(signed);
            }
            Err(Problem { unsent: true, ..problem(format!("{name} is signed, but not handed to the network yet: {error}")) })
        }
    }
}

/// What the owner typed for the keys that are typed: the passphrase and the
/// Zecky code. Wiped when dropped.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Typed {
    passphrase: Option<Zeroizing<String>>,
    code: Option<Zeroizing<String>>,
}

impl Typed {
    fn for_kind(&self, kind: lockit_auth::KeyKind) -> Option<&str> {
        match kind {
            lockit_auth::KeyKind::Code => self.code.as_ref().map(|c| c.as_str()),
            _ => self.passphrase.as_ref().map(|p| p.as_str()),
        }
    }
}

/// The lock, opened: the words, every key with its secret (to seal it again
/// with other rules or keys), and its rules.
pub(crate) struct OpenedLock {
    pub phrase: Zeroizing<String>,
    pub keys: Vec<(lockit_auth::KeyDescriptor, lockit_auth::Secret)>,
    pub policy: lockit_auth::Policy,
}

/// Asks every key of the lock and opens it. A shorter time lock whose wait
/// has passed takes over here, sealed into the lock. When "Lost my keys" has
/// run its 48 hours, the security key is not asked and is taken off here.
pub(crate) async fn open_fully(app: &AppHandle, window: &WebviewWindow, typed: Typed) -> CommandResult<OpenedLock> {
    open_lock_inner(app, window, typed, false).await
}

/// Opens the lock without asking a security key: only for starting "Lost my
/// keys", which checks the owner with the other keys.
pub(crate) async fn open_without_security_key(app: &AppHandle, window: &WebviewWindow, typed: Typed) -> CommandResult<OpenedLock> {
    open_lock_inner(app, window, typed, true).await
}

async fn open_lock_inner(app: &AppHandle, window: &WebviewWindow, typed: Typed, skip_check: bool) -> CommandResult<OpenedLock> {
    let vault = read_lock(app)?.ok_or_else(|| problem("there is no wallet on this PC"))?;
    // Waits after wrong codes, before any key is asked (audit WP2-04).
    crate::rules::may_try_code(app)?;
    let typed_secret = vault.keys.iter().any(|k| matches!(k.kind, lockit_auth::KeyKind::Code | lockit_auth::KeyKind::Passphrase));
    #[cfg(windows)]
    let handle = crate::raw_window_handle(window);
    #[cfg(not(windows))]
    let handle = {
        let _ = window;
        0
    };
    let removal_due = crate::rules::removal_due(app);
    let skip = skip_check || removal_due;
    let wrong = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let wrong_seen = wrong.clone();
    let opened = tauri::async_runtime::spawn_blocking(move || -> CommandResult<OpenedLock> {
        let opened = vault.open_with_secrets(|descriptor| {
            if skip && descriptor.kind == lockit_auth::KeyKind::SecurityKey {
                return lockit_auth::keys::key_check::vault_secret(descriptor);
            }
            let mut source = source_for(descriptor.kind, typed.for_kind(descriptor.kind), handle)?;
            source.unlock(descriptor)
        });
        if matches!(opened, Err(lockit_auth::Error::WrongKeyOrDamaged)) {
            wrong_seen.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let (payload, keys) = opened?;
        let phrase = std::str::from_utf8(&payload).map_err(|_| problem("the lock holds damaged words"))?;
        Ok(OpenedLock { phrase: Zeroizing::new(phrase.to_owned()), keys, policy: vault.policy.clone() })
    })
    .await
    .map_err(|e| problem(format!("asking the keys stopped unexpectedly: {e}")))?;
    // A wrong code or passphrase counts towards the waits; a cancelled
    // Windows Hello prompt does not.
    let mut opened = match opened {
        Ok(opened) => opened,
        Err(_) if typed_secret && wrong.load(std::sync::atomic::Ordering::SeqCst) => {
            return Err(problem(crate::rules::wrong_code(app)));
        }
        Err(failure) => return Err(failure),
    };
    if typed_secret {
        crate::rules::right_code(app);
    }
    let mut changed = false;
    if let Some(hours) = opened.policy.pending_hours {
        // Takes over only once its wait has passed by the clock and the blocks.
        if crate::rules::pending_due(app, &opened.policy) {
            opened.policy.time_lock_hours = hours;
            opened.policy.pending_hours = None;
            opened.policy.pending_from = None;
            opened.policy.pending_asked_at = None;
            opened.policy.pending_height = None;
            changed = true;
        }
    }
    if removal_due && opened.keys.iter().any(|(k, _)| k.kind == lockit_auth::KeyKind::SecurityKey) {
        opened.keys.retain(|(k, _)| k.kind != lockit_auth::KeyKind::SecurityKey);
        changed = true;
    }
    // Once: Tor and "Really open the lock?" move from settings.json into the
    // lock (audit WP5-01).
    if opened.policy.send_over_tor.is_none() || opened.policy.open_wait.is_none() {
        let old = load_settings(app);
        opened.policy.send_over_tor.get_or_insert(old.tor);
        opened.policy.open_wait.get_or_insert(old.wait);
        changed = true;
    }
    if changed {
        reseal(app, &opened)?;
    }
    note_sealed_switches(app, &opened.policy);
    if removal_due {
        crate::rules::finish_removal(app);
    }
    finish_interrupted_handover(app, &opened.phrase).await;
    Ok(opened)
}

/// Seals the lock again with the same words, `opened.keys` and
/// `opened.policy`. Written to a new file first, then moved over the old one.
pub(crate) fn reseal(app: &AppHandle, opened: &OpenedLock) -> CommandResult<()> {
    let vault = Vault::seal_with_policy(opened.phrase.as_bytes(), opened.keys.clone(), opened.policy.clone())?;
    let json = vault.to_json()?;
    let path = lock_path(app)?;
    let fresh = path.with_extension("new.json");
    fs::write(&fresh, json).map_err(|e| problem(format!("the lock could not be saved: {e}")))?;
    fs::rename(&fresh, &path).map_err(|e| problem(format!("the lock could not be saved: {e}")))?;
    Ok(())
}

/// Asks every key of the lock and returns the words. Used as the check
/// before showing the words, the viewing key, erasing, and weakening a key.
async fn ask_the_keys(app: &AppHandle, window: &WebviewWindow, typed: Typed) -> CommandResult<Zeroizing<String>> {
    Ok(open_fully(app, window, typed).await?.phrase)
}

/// Opens the lock: every key of the lock is asked. The words stay in memory
/// until the lock closes.
#[tauri::command]
pub async fn wallet_open_lock(
    app: AppHandle,
    window: WebviewWindow,
    slot: State<'_, WalletSlot>,
    typed: Typed,
) -> CommandResult<()> {
    crate::rules::may_open(&app)?;
    let phrase = ask_the_keys(&app, &window, typed).await?;
    *slot.opened.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(phrase);
    close_by_itself(&app, &slot);
    Ok(())
}

/// An open lock waits on the home screen for 2 minutes, then closes by
/// itself, as on Lock it Mac. While the Send screen is open it waits longer,
/// but never past 10 minutes; while a payment is being signed or handed
/// over it never closes. Kept here, not in the window, so the words leave
/// memory even if the window stops working (audit LW-03).
const OPEN_LIMIT: Duration = Duration::from_secs(120);
const OPEN_LIMIT_SENDING: Duration = Duration::from_secs(600);

pub(crate) fn close_by_itself(app: &AppHandle, slot: &WalletSlot) {
    use std::sync::atomic::Ordering;
    let round = slot.open_round.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        let opened_at = std::time::Instant::now();
        std::thread::sleep(OPEN_LIMIT);
        loop {
            let slot = app.state::<WalletSlot>();
            let still_open = slot.opened.lock().map(|o| o.is_some()).unwrap_or(false);
            if slot.open_round.load(Ordering::SeqCst) != round || !still_open {
                return;
            }
            let busy = slot.sending.load(Ordering::SeqCst);
            let on_send = slot.send_screen.load(Ordering::SeqCst);
            if !busy && (!on_send || opened_at.elapsed() >= OPEN_LIMIT_SENDING) {
                close_now(&slot);
                let _ = app.emit("lock-closed", ());
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// The window says whether the Send screen is open.
#[tauri::command]
pub fn wallet_send_screen(slot: State<'_, WalletSlot>, open: bool) {
    slot.send_screen.store(open, std::sync::atomic::Ordering::SeqCst);
}

/// Marks a payment as being signed or handed over, until dropped.
struct Sending<'a>(&'a WalletSlot);

impl<'a> Sending<'a> {
    fn start(slot: &'a WalletSlot) -> Self {
        slot.sending.store(true, std::sync::atomic::Ordering::SeqCst);
        Self(slot)
    }
}

impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.sending.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The sync's state and where it reads from, as plain words.
pub(crate) fn sync_state(slot: &WalletSlot) -> (String, String) {
    slot.sync.lock().map(|s| (s.state.clone(), s.server.clone())).unwrap_or_default()
}

/// Keeps the opened words: the lock is open.
pub(crate) fn set_opened(app: &AppHandle, slot: &WalletSlot, phrase: Zeroizing<String>) {
    if let Ok(mut opened) = slot.opened.lock() {
        *opened = Some(phrase);
    }
    close_by_itself(app, slot);
}

/// Closes the lock: the words are let go.
#[tauri::command]
pub fn wallet_close_lock(slot: State<'_, WalletSlot>) {
    close_now(&slot);
}

/// Lets go of the words and of a worked-out payment.
pub(crate) fn close_now(slot: &WalletSlot) {
    if let Ok(mut opened) = slot.opened.lock() {
        *opened = None;
    }
    if let Ok(mut prepared) = slot.prepared.lock() {
        *prepared = None;
    }
}

pub(crate) fn step(app: &AppHandle, text: &str) {
    let _ = app.emit("send-step", text);
}

/// Signs the prepared payment with the open lock's words and hands it to
/// the network. The lock closes again once the payment is out.
#[tauri::command]
pub async fn wallet_send(app: AppHandle, slot: State<'_, WalletSlot>) -> CommandResult<Sent> {
    let _sending = Sending::start(&slot);
    // Settings decide, not the window: switching Tor off asks the owner.
    let over_tor = load_settings(&app).tor;
    nu8_pause(&app)?;
    let phrase = slot.opened.lock().map_err(|_| problem("the app is in an unknown state"))?.clone()
        .ok_or_else(|| problem("the lock closed; open it again to send"))?;
    let payment = slot.prepared.lock().map_err(|_| problem("the app is in an unknown state"))?.take()
        .ok_or_else(|| problem("work out the payment again"))?;
    if worked_out_too_long_ago(&app, &payment) {
        return Err(problem(lockit_node::rules::words::WORK_OUT_AGAIN));
    }
    ready_to_send(&app, &slot, &wallet(&app)?)?;
    let phrase = match signing_phrase(&app, &phrase) {
        Ok(phrase) => phrase,
        Err(error) => {
            if let Ok(mut prepared) = slot.prepared.lock() {
                *prepared = Some(payment);
            }
            return Err(error);
        }
    };
    let params = sapling_params(&app)?;
    let wallet = wallet(&app)?;
    step(&app, "Signing on this PC");
    let signed = tauri::async_runtime::spawn_blocking(move || -> (PreparedPayment, CommandResult<SignedPayment>) {
        let result = (|| -> CommandResult<SignedPayment> {
            let seed = lockit_wallet::phrase_to_seed(&phrase)?;
            // (`phrase` is already the signing words of the wallet on screen.)
            Ok(wallet.sign(&payment, &seed, &params)?)
        })();
        (payment, result)
    })
    .await
    .map_err(|e| problem(format!("signing stopped unexpectedly: {e}")))?;
    let signed = match signed {
        (_, Ok(signed)) => signed,
        (payment, Err(error)) => {
            // Nothing was signed: keep the payment so "Send" can be tried again.
            if let Ok(mut prepared) = slot.prepared.lock() {
                *prepared = Some(payment);
            }
            return Err(error);
        }
    };
    step(&app, if over_tor { "Connecting over Tor" } else { "Handing it to the network" });
    let sent = broadcast(&app, &slot, signed, over_tor).await;
    if sent.is_ok() {
        wallet_close_lock(slot.clone());
    }
    sent
}

/// A worked-out payment older than 20 blocks (about 8 minutes) is not
/// signed: its "valid until" block would be close, so it is worked out again.
pub(crate) fn worked_out_too_long_ago(app: &AppHandle, payment: &PreparedPayment) -> bool {
    network_heard(app) > payment.target_height().saturating_add(20)
}

/// Hands a signed payment that did not get through to the network again.
#[tauri::command]
pub async fn wallet_send_again(app: AppHandle, slot: State<'_, WalletSlot>) -> CommandResult<Sent> {
    let _sending = Sending::start(&slot);
    let over_tor = load_settings(&app).tor;
    nu8_pause(&app)?;
    nu8_phase1(&app).await?;
    restore_unsent(&app, &slot);
    let signed = slot.unsent.lock().map_err(|_| problem("the app is in an unknown state"))?.take()
        .ok_or_else(|| problem("there is no payment waiting"))?;
    if signed.expired_at(network_heard(&app)) {
        keep_unsent_on_disk(&app, None);
        return Err(problem(lockit_node::rules::words::waiting_payment_expired(&signed.short_name())));
    }
    broadcast(&app, &slot, signed, over_tor).await
}

/// Works out an internal move: "ironwood" (Orchard into Ironwood) or
/// "lock_in" (transparent Zcash into the lock). Nothing leaves the wallet.
#[tauri::command]
pub async fn wallet_plan_move(app: AppHandle, slot: State<'_, WalletSlot>, kind: String) -> CommandResult<Prepared> {
    nu8_pause(&app)?;
    nu8_phase1(&app).await?;
    check_waiting_payment(&app, &slot)?;
    let wallet = wallet(&app)?;
    ready_to_send(&app, &slot, &wallet)?;
    let payment = tauri::async_runtime::spawn_blocking(move || match kind.as_str() {
        "ironwood" => wallet.prepare_ironwood_move(),
        "lock_in" => wallet.prepare_lock_in(),
        _ => Err(lockit_wallet::Error::Other("unknown move".into())),
    })
    .await
    .map_err(|e| problem(e.to_string()))??;
    let view = Prepared { to: payment.to.clone(), amount: payment.amount, fee: payment.fee, total: payment.amount + payment.fee };
    *slot.prepared.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(payment);
    Ok(view)
}

/// Signs the worked-out internal move after the keys and hands it over.
/// The time lock does not apply: nothing leaves the wallet (as on Lock it
/// Mac), but the keys are still asked, because it is signed with the words.
#[tauri::command]
pub async fn wallet_do_move(app: AppHandle, window: WebviewWindow, slot: State<'_, WalletSlot>, typed: Typed) -> CommandResult<Sent> {
    nu8_pause(&app)?;
    let over_tor = load_settings(&app).tor;
    let payment = slot.prepared.lock().map_err(|_| problem("the app is in an unknown state"))?.take()
        .ok_or_else(|| problem("work out the move again"))?;
    if worked_out_too_long_ago(&app, &payment) {
        return Err(problem(lockit_node::rules::words::WORK_OUT_AGAIN));
    }
    ready_to_send(&app, &slot, &wallet(&app)?)?;
    let opened = match open_fully(&app, &window, typed).await {
        Ok(opened) => opened,
        Err(error) => {
            if let Ok(mut prepared) = slot.prepared.lock() {
                *prepared = Some(payment);
            }
            return Err(error);
        }
    };
    let params = sapling_params(&app)?;
    let wallet = wallet(&app)?;
    step(&app, "Signing on this PC");
    let phrase = signing_phrase(&app, &opened.phrase)?;
    let signed = tauri::async_runtime::spawn_blocking(move || -> CommandResult<SignedPayment> {
        let seed = lockit_wallet::phrase_to_seed(&phrase)?;
        Ok(wallet.sign(&payment, &seed, &params)?)
    })
    .await
    .map_err(|e| problem(format!("signing stopped unexpectedly: {e}")))??;
    step(&app, if over_tor { "Connecting over Tor" } else { "Handing it to the network" });
    broadcast(&app, &slot, signed, over_tor).await
}

/// Reads a payment request ("zcash:..."): address, amount and note.
#[tauri::command]
pub fn wallet_parse_request(text: String) -> CommandResult<lockit_wallet::PaymentRequest> {
    Ok(lockit_wallet::parse_payment_request(&text)?)
}

/// The last accepted price, kept across restarts: only a price per
/// currency and its time, nothing about a wallet (docs/PRICE.md).
const PRICE_FILE: &str = "price.json";

/// Sources that refused, skipped for an hour on this PC.
static PRICE_SKIPPED: std::sync::Mutex<Vec<(lockit_wallet::price::Source, i64)>> = std::sync::Mutex::new(Vec::new());

/// What the home screen and Settings › Display show.
#[derive(Serialize)]
pub struct PriceView {
    rates: std::collections::HashMap<String, f64>,
    /// "3 h ago" once older than an hour.
    age: Option<String>,
    /// "From CoinPaprika and Coinbase, over Tor, 10:42" (the time is the
    /// UI's to write in local time).
    sources: Vec<String>,
    over_tor: bool,
    at: i64,
}

fn price_view(accepted: &lockit_wallet::price::Accepted) -> PriceView {
    PriceView {
        rates: accepted.rates.clone(),
        age: lockit_wallet::price::age_text(accepted.at, now()),
        sources: accepted.sources.iter().map(|s| s.name().to_owned()).collect(),
        over_tor: accepted.over_tor,
        at: accepted.at,
    }
}

/// The last accepted price, without asking anyone (for a fast start).
#[tauri::command]
pub fn price_last(app: AppHandle) -> Option<PriceView> {
    let path = data_dir(&app).ok()?.join(PRICE_FILE);
    let accepted: lockit_wallet::price::Accepted = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    Some(price_view(&accepted))
}

/// One round of the price (docs/PRICE.md, as Lock it Mac build 17): two
/// sources picked at random among those offering `currency`, accepted only
/// when they agree within 2% (a third decides a disagreement). Only asked
/// when the owner chose a currency (Settings › Display). While Tor sending
/// is on, every request goes over Tor on a circuit of its own, never in the
/// clear. The last accepted price stays when a round accepts nothing.
#[tauri::command]
pub async fn price_get(app: AppHandle, currency: String) -> CommandResult<Option<PriceView>> {
    use lockit_wallet::price::{self, Source};
    let over_tor = load_settings(&app).tor;
    let gateway_app = app.clone();
    let path = data_dir(&app)?.join(PRICE_FILE);
    let accepted = tauri::async_runtime::spawn_blocking(move || -> Option<price::Accepted> {
        let now = now();
        let skipped: Vec<Source> = PRICE_SKIPPED
            .lock()
            .map(|mut list| {
                list.retain(|(_, until)| *until > now);
                list.iter().map(|(s, _)| *s).collect()
            })
            .unwrap_or_default();
        let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) | 1;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let order = price::pick(&currency, &|s| skipped.contains(&s), &mut random);
        // Over Tor: through Lock it's Tor (arti.exe), each source on a
        // circuit of its own (a SOCKS login per request). Never in the clear
        // by itself: no Tor, no price this round.
        if over_tor && gateway_app.state::<crate::onion_gateway::OnionGateway>().ensure(&gateway_app).is_err() {
            return None;
        }
        let mut ask = |source: Source| -> Option<std::collections::HashMap<String, f64>> {
            let mut agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(if over_tor { 60 } else { 20 }));
            if over_tor {
                let login = lockit_wallet::fresh_isolation("price");
                let proxy = ureq::Proxy::new(format!("socks5://{login}:x@127.0.0.1:{}", crate::onion_gateway::SOCKS_PORT)).ok()?;
                agent = agent.proxy(proxy);
            }
            let json = agent.build().get(source.url()).call().ok()?.into_json::<serde_json::Value>().ok()?;
            source.rates(&json)
        };
        let (found, refused) = price::round(&currency, &order, &mut ask);
        if let Ok(mut list) = PRICE_SKIPPED.lock() {
            list.extend(refused.into_iter().map(|s| (s, now + price::SKIP_SECONDS)));
        }
        found.map(|(sources, rates)| price::Accepted { rates, sources, at: now, over_tor })
    })
    .await
    .map_err(|e| problem(e.to_string()))?;
    match accepted {
        Some(accepted) => {
            if let Ok(bytes) = serde_json::to_vec(&accepted) {
                let _ = fs::write(&path, bytes);
            }
            Ok(Some(price_view(&accepted)))
        }
        None => Ok(price_last(app)),
    }
}

/// Looks for new blocks now.
#[tauri::command]
pub fn wallet_sync_now(slot: State<'_, WalletSlot>) {
    nudge(&slot);
}


// ---------- Settings ----------

/// Settings › Network: what is chosen now.
#[derive(Serialize)]
pub struct SettingsView {
    settings: Settings,
    /// Where Lock it reads from at this moment (may be Go Max).
    reading_from: String,
    version: String,
}

/// The owner's settings.
#[tauri::command]
pub fn settings_get(app: AppHandle) -> SettingsView {
    let settings = load_settings(&app);
    let reading_from = app.state::<WalletSlot>().sync.lock().map(|s| s.server.clone()).unwrap_or_default();
    SettingsView { settings, reading_from, version: app.package_info().version.to_string() }
}

/// Chooses the server to read from, after checking that it answers.
/// `host` `None` is the default, zec.rocks. Another server asks the owner
/// first (every key of the lock, and the code), as on Lock it Mac (WP2-06):
/// the server sees this PC's internet address and decides what the wallet
/// is shown, so nobody at the PC should quietly change it.
#[tauri::command]
pub async fn settings_set_server(
    app: AppHandle,
    window: WebviewWindow,
    slot: State<'_, WalletSlot>,
    host: Option<String>,
    port: Option<u16>,
    typed: Typed,
) -> CommandResult<String> {
    let choice = match host.map(|h| h.trim().to_owned()).filter(|h| !h.is_empty()) {
        None => None,
        Some(host) => {
            if !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c)) {
                return Err(problem("that is not a server address"));
            }
            Some((host.trim_matches(|c| c == '[' || c == ']').to_owned(), port.unwrap_or(443)))
        }
    };
    let server = server_for(&choice);
    let new_label = server.label();
    let old_label = chosen_server(&app).label();
    let changes = choice != load_settings(&app).server;
    let logged = if server.is_onion() { "an onion server".to_owned() } else if matches!(server, Server::Custom { .. }) { "your own server".to_owned() } else { new_label.clone() };
    if changes {
        drop(ask_the_keys(&app, &window, typed).await?);
    }
    // An onion server: start Lock it's Tor gateway first, and give Tor time
    // to find the service.
    let patience = if server.is_onion() {
        let gateway_app = app.clone();
        let started = tauri::async_runtime::spawn_blocking(move || {
            gateway_app.state::<crate::onion_gateway::OnionGateway>().ensure(&gateway_app)
        })
        .await
        .map_err(|e| problem(e.to_string()))?;
        if let Err(why) = started {
            nudge(&slot);
            return Err(problem(format!("{} ({why})", lockit_node::rules::words::could_not_connect(&new_label, &old_label))));
        }
        Duration::from_secs(150)
    } else {
        Duration::from_secs(20)
    };
    let answered = tauri::async_runtime::spawn_blocking(move || {
        runtime().block_on(async {
            let first = tokio::time::timeout(patience, Wallet::chain_tip(&server)).await;
            // A first connect to an onion over a fresh Tor is sometimes
            // reset (seen 10 Dec 2026, Cake's onion): try once more.
            if server.is_onion() && !matches!(first, Ok(Ok(_))) {
                tokio::time::sleep(Duration::from_secs(3)).await;
                return tokio::time::timeout(patience, Wallet::chain_tip(&server)).await;
            }
            first
        })
    })
    .await
    .map_err(|e| problem(e.to_string()))?;
    // Not answered in time, or refused: the old server stays the setting, and
    // the sync carries on with it (nothing was stopped).
    let tip = match answered {
        Ok(Ok(tip)) => tip,
        other => {
            // Say why for an onion server: Tor's answer is the useful part.
            let why = match other {
                Ok(Err(e)) if new_label.contains(".onion") => format!(" ({e})"),
                Err(_) if new_label.contains(".onion") => " (no answer over Tor within 150 seconds)".to_owned(),
                _ => String::new(),
            };
            if !chosen_server(&app).is_onion() && !load_settings(&app).tor {
                app.state::<crate::onion_gateway::OnionGateway>().stop();
            }
            nudge(&slot);
            return Err(problem(format!("{}{why}", lockit_node::rules::words::could_not_connect(&new_label, &old_label))));
        }
    };
    let mut settings = load_settings(&app);
    settings.server = choice;
    save_settings(&app, &settings)?;
    if changes {
        crate::rules::log(&app, format!("Server: {logged}"));
    }
    crate::rules::restart_removal_if_running(&app);
    nudge(&slot);
    Ok(format!("Connected. The network is at block {tip}."))
}

/// Sends payments over Tor, or not. Kept in the lock (audit WP5-01), so
/// every change asks every key of the lock, and the code. Without Tor, a
/// payment leaves from this PC's internet address (ENG-01); the window warns
/// first while a payment still waits.
#[tauri::command]
pub async fn settings_set_tor(app: AppHandle, window: WebviewWindow, on: bool, typed: Typed) -> CommandResult<()> {
    let mut settings = load_settings(&app);
    if on == settings.tor {
        return Ok(());
    }
    // Kept in the lock, so every change asks the keys (audit WP5-01).
    let mut opened = open_fully(&app, &window, typed).await?;
    opened.policy.send_over_tor = Some(on);
    reseal(&app, &opened)?;
    note_sealed_switches(&app, &opened.policy);
    crate::rules::log(&app, format!("Send payments over Tor: {}", if on { "on" } else { "off" }));
    settings.tor = on;
    save_settings(&app, &settings)
}

/// How long "Really open the lock?" waits. Kept in the lock (audit WP5-01),
/// so every change asks the keys.
#[tauri::command]
pub async fn settings_set_wait(app: AppHandle, window: WebviewWindow, seconds: u32, typed: Typed) -> CommandResult<()> {
    if !WAITS.contains(&seconds) {
        return Err(problem("choose 10, 5 or 3 seconds, or Don't ask"));
    }
    let mut settings = load_settings(&app);
    if seconds == settings.wait {
        return Ok(());
    }
    // Kept in the lock, so every change asks the keys (audit WP5-01).
    let mut opened = open_fully(&app, &window, typed).await?;
    opened.policy.open_wait = Some(seconds);
    reseal(&app, &opened)?;
    note_sealed_switches(&app, &opened.policy);
    crate::rules::log(&app, if seconds == 0 { "Really open the lock?: don't ask".into() } else { format!("Really open the lock?: {seconds} seconds") });
    settings.wait = seconds;
    save_settings(&app, &settings)
}

/// The 24 words, after every key of the lock was asked. Only for showing.
#[tauri::command]
pub async fn wallet_show_words(app: AppHandle, window: WebviewWindow, typed: Typed, id: Option<String>) -> CommandResult<Vec<String>> {
    crate::rules::may_reveal(&app, "the words")?;
    let main = ask_the_keys(&app, &window, typed).await?;
    // Out of screenshots and screen sharing before the words reach the
    // window; the window lets go once they are hidden (audit LW-02).
    hide_from_capture(&window);
    let id = id.or_else(|| load_settings(&app).current);
    let phrase = phrase_of(&app, &main, id.clone())?;
    let birthday = main_wallet(&app)?.for_account(id.as_deref()).balance().map(|b| b.birthday).unwrap_or(0);
    let mut words: Vec<String> = phrase.split(' ').map(str::to_owned).collect();
    words.push(birthday.to_string());
    Ok(words)
}

/// The viewing key, after every key of the lock was asked.
#[tauri::command]
pub async fn wallet_viewing_key(app: AppHandle, window: WebviewWindow, typed: Typed) -> CommandResult<(String, String)> {
    crate::rules::may_reveal(&app, "the viewing key")?;
    drop(ask_the_keys(&app, &window, typed).await?);
    hide_from_capture(&window);
    let wallet = wallet(&app)?;
    // As a QR code too, for a shop's device or an accountant's app; the
    // screen hides the window from screen capture while it shows.
    tauri::async_runtime::spawn_blocking(move || {
        let key = wallet.viewing_key()?;
        let qr = lockit_wallet::qr_svg(&key)?;
        Ok((key, qr))
    })
    .await
    .map_err(|e| problem(e.to_string()))?
}

/// Hides Lock it's window from screenshots and screen sharing (Windows'
/// display affinity) while a viewing key is shown; shown again after.
#[tauri::command]
pub fn window_hide_from_capture(window: WebviewWindow, hidden: bool) -> CommandResult<()> {
    window.set_content_protected(hidden).map_err(|e| problem(format!("could not hide the window from screen capture: {e}")))
}

/// Takes the window out of screen capture before a secret is handed to it.
pub(crate) fn hide_from_capture(window: &WebviewWindow) {
    let _ = window.set_content_protected(true);
}

/// Erases the wallet from this PC: the lock, the wallet's files, its
/// Windows Hello key and the settings. Go Max's node data stays. Asks
/// every key first.
#[tauri::command]
pub async fn wallet_erase(app: AppHandle, window: WebviewWindow, slot: State<'_, WalletSlot>, typed: Typed) -> CommandResult<()> {
    drop(ask_the_keys(&app, &window, typed).await?);
    let vault = read_lock(&app)?;
    wallet_close_lock(slot.clone());
    if let Ok(mut unsent) = slot.unsent.lock() {
        *unsent = None;
    }
    keep_unsent_on_disk(&app, None);
    let dir = data_dir(&app)?;
    // The lock goes first: without it the wallet's files are only history.
    fs::remove_file(dir.join(LOCK_FILE)).map_err(|e| problem(format!("the lock could not be removed: {e}")))?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || remove_wallet_files(&app2))
        .await
        .map_err(|e| problem(format!("the wallet's files could not be removed: {e}")))??;
    let _ = fs::remove_file(dir.join("settings.json"));
    let _ = fs::remove_file(dir.join("keyring.json"));
    // Which payments had a message: history of these wallets too.
    let _ = fs::remove_file(dir.join(ANNOUNCED_FILE));
    let _ = fs::remove_file(dir.join(PRICE_FILE));
    if let Ok(mut watch) = slot.arrivals.lock() {
        *watch = None;
    }
    if let Ok(mut queue) = slot.arrival_queue.lock() {
        queue.clear();
    }
    crate::firstrun::forget_tour(&app);
    crate::rules::erase(&app);
    #[cfg(windows)]
    if let Some(vault) = vault {
        let hello: Vec<_> = vault.keys.iter().filter(|key| key.kind == lockit_auth::KeyKind::DeviceHello).cloned().collect();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            for key in &hello {
                let _ = lockit_auth::keys::windows_hello::WindowsHelloKey::forget(key);
            }
        })
        .await;
    }
    #[cfg(not(windows))]
    let _ = vault;
    if let Ok(mut problems) = slot.problems.lock() {
        problems.clear();
    }
    Ok(())
}

/// Shows the wallet with this id (`None`: the main one).
pub(crate) fn select(app: &AppHandle, id: Option<String>) -> CommandResult<()> {
    let mut settings = load_settings(app);
    settings.current = id;
    save_settings(app, &settings)
}

/// The worked-out payment, taken for signing.
pub(crate) fn take_prepared(slot: &WalletSlot) -> CommandResult<PreparedPayment> {
    slot.prepared.lock().map_err(|_| problem("the app is in an unknown state"))?.take().ok_or_else(|| problem("work out the payment again"))
}

/// Shows another wallet of the key ring; `None` is the main one.
#[tauri::command]
pub async fn keyring_select(app: AppHandle, slot: State<'_, WalletSlot>, id: Option<String>) -> CommandResult<()> {
    let main = main_wallet(&app)?;
    let list = tauri::async_runtime::spawn_blocking(move || main.accounts()).await.map_err(|e| problem(e.to_string()))??;
    let id = match id {
        Some(id) if list.iter().any(|a| a.id == id && !a.main) => Some(id),
        Some(_) if !list.is_empty() => None,
        _ => None,
    };
    if let Ok(mut prepared) = slot.prepared.lock() {
        *prepared = None;
    }
    let mut settings = load_settings(&app);
    settings.current = id;
    save_settings(&app, &settings)
}

/// Adds the pending words (new or typed) as another wallet on the key ring.
/// Every key of the lock is asked: the words are sealed with the main ones.
#[tauri::command]
pub async fn keyring_add(
    app: AppHandle,
    window: WebviewWindow,
    slot: State<'_, WalletSlot>,
    name: String,
    made_in: Option<MadeIn>,
    typed: Typed,
) -> CommandResult<String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(problem("give the wallet a name of up to 40 letters"));
    }
    let phrase = slot.pending.lock().map_err(|_| problem("the app is in an unknown state"))?.clone()
        .ok_or_else(|| problem("the words are missing; start again"))?;
    let main = ask_the_keys(&app, &window, typed).await?;
    if main.as_str() == phrase.as_str() {
        return Err(problem("these are the main wallet's words"));
    }
    let main_wallet = main_wallet(&app)?;
    let server = birthday_server(&app);
    let app2 = app.clone();
    let id = tauri::async_runtime::spawn_blocking(move || -> CommandResult<String> {
        let main_seed = lockit_wallet::phrase_to_seed(&main)?;
        let sealed = lockit_auth::keyring::seal_words(main_seed.expose_secret(), &phrase)?;
        let seed = lockit_wallet::phrase_to_seed(&phrase)?;
        let birthday = match made_in {
            Some(made) => {
                let tip = runtime().block_on(Wallet::chain_tip(&server))?;
                Some(made.birthday(tip))
            }
            None => None,
        };
        let id = runtime().block_on(main_wallet.add_wallet(&name, &seed, birthday, &server))?;
        let mut ring = load_keyring(&app2);
        ring.retain(|entry| entry.id != id);
        ring.push(RingEntry { id: id.clone(), sealed });
        if let Err(error) = save_keyring(&app2, &ring) {
            let _ = main_wallet.for_account(Some(&id)).remove_account();
            return Err(error);
        }
        Ok(id)
    })
    .await
    .map_err(|e| problem(format!("adding the wallet stopped unexpectedly: {e}")))
    .and_then(|r| r);
    // Success or not, the sync carries on at once (as on the Mac).
    nudge(&slot);
    let id = id.map_err(adding_problem)?;
    wallet_forget_words(slot.clone());
    let mut settings = load_settings(&app);
    settings.current = Some(id.clone());
    save_settings(&app, &settings)?;
    nudge(&slot);
    Ok(id)
}

/// A wallet could not be added because the connection or the wallet's files
/// were not ready yet: said as on the Mac.
pub(crate) fn adding_problem(error: Problem) -> Problem {
    if still_connecting(&error.message) {
        return problem(lockit_node::rules::words::STILL_CONNECTING);
    }
    error
}

fn still_connecting(text: &str) -> bool {
    lockit_node::rules::words::still_connecting(text)
}

/// Gives a wallet of the key ring another name.
#[tauri::command]
pub fn keyring_rename(app: AppHandle, id: Option<String>, name: String) -> CommandResult<()> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(problem("give the wallet a name of up to 40 letters"));
    }
    let mut settings = load_settings(&app);
    let id = match id {
        Some(id) => id,
        None => main_wallet(&app)?.accounts()?.into_iter().find(|a| a.main).map(|a| a.id).ok_or_else(|| problem("there is no wallet"))?,
    };
    settings.names.insert(id, name);
    save_settings(&app, &settings)
}

/// The key ring's order and the wallets kept out of sight.
#[tauri::command]
pub fn keyring_layout(app: AppHandle, order: Vec<String>, hidden: Vec<String>) -> CommandResult<()> {
    let mut settings = load_settings(&app);
    settings.order = order.into_iter().take(64).collect();
    settings.hidden = hidden.into_iter().filter(|h| h != "main").take(64).collect();
    save_settings(&app, &settings)
}

/// Erases the main wallet only: the lock passes to the next wallet of the
/// key ring with words on this PC (first in the owner's order), as on Lock
/// it Mac. Every key is asked; the keys and the lock's rules stay.
#[tauri::command]
pub async fn keyring_erase_main(app: AppHandle, window: WebviewWindow, slot: State<'_, WalletSlot>, typed: Typed) -> CommandResult<String> {
    let mut ring = load_keyring(&app);
    let settings = load_settings(&app);
    let successor = settings
        .order
        .iter()
        .filter_map(|id| ring.iter().find(|e| &e.id == id))
        .chain(ring.iter())
        .next()
        .cloned()
        .ok_or_else(|| problem("this is the only wallet with its words on this PC; erase it with Erase everything in Settings › Security"))?;
    let opened = open_fully(&app, &window, typed).await?;
    let main_seed = lockit_wallet::phrase_to_seed(&opened.phrase)?;
    let words = lockit_auth::keyring::open_words(main_seed.expose_secret(), &successor.sealed)?;
    let new_seed = lockit_wallet::phrase_to_seed(&words)?;
    ring.retain(|e| e.id != successor.id);
    let mut moved = Vec::with_capacity(ring.len());
    for entry in &ring {
        let other = lockit_auth::keyring::open_words(main_seed.expose_secret(), &entry.sealed)?;
        moved.push(RingEntry { id: entry.id.clone(), sealed: lockit_auth::keyring::seal_words(new_seed.expose_secret(), &other)? });
    }
    let old_main = main_wallet(&app)?.accounts()?.into_iter().find(|a| a.main).map(|a| a.id);
    // Written down before the new seal, so a stop after it is finished at the
    // next opening (audit WP1-03).
    let handover = Handover { tag: handover_tag(&words)?, successor: successor.id.clone(), old_main, ring: moved };
    save_handover(&app, &handover)?;
    // The lock: from here on it holds the successor's words.
    reseal(&app, &OpenedLock { phrase: words, keys: opened.keys, policy: opened.policy })?;
    finish_handover(&app, handover).await?;
    wallet_close_lock(slot.clone());
    Ok(successor.id)
}

/// Removes another wallet from the key ring after every key of the lock.
/// Its words are gone from this PC; the main wallet goes with Erase.
#[tauri::command]
pub async fn keyring_remove(app: AppHandle, window: WebviewWindow, slot: State<'_, WalletSlot>, id: String, typed: Typed) -> CommandResult<()> {
    // Every kind asks the owner first, every key of the lock and the code
    // (audit WP1-01, as Lock it Mac 3f4b6c3): also a Seal it wallet, whose
    // keys stay on the signing device, and a watch wallet, which holds only a
    // viewing key. Nobody at the PC removes a wallet unasked.
    drop(ask_the_keys(&app, &window, typed).await?);
    let target = main_wallet(&app)?.for_account(Some(&id));
    tauri::async_runtime::spawn_blocking(move || target.remove_account()).await.map_err(|e| problem(e.to_string()))??;
    let mut ring = load_keyring(&app);
    ring.retain(|entry| entry.id != id);
    save_keyring(&app, &ring)?;
    let mut settings = load_settings(&app);
    settings.names.remove(&id);
    settings.order.retain(|o| o != &id);
    settings.hidden.retain(|o| o != &id);
    if settings.current.as_deref() == Some(id.as_str()) {
        settings.current = None;
        wallet_close_lock(slot.clone());
    }
    save_settings(&app, &settings)
}

#[cfg(test)]
mod tests {
    use super::parse_zec;


    #[test]
    fn amounts_are_read_exactly() {
        assert_eq!(parse_zec("1").ok(), Some(100_000_000));
        assert_eq!(parse_zec("0.001").ok(), Some(100_000));
        assert_eq!(parse_zec("1,5").ok(), Some(150_000_000));
        assert_eq!(parse_zec(".00000001").ok(), Some(1));
        assert!(parse_zec("0").is_err());
        assert!(parse_zec("1.000000001").is_err());
        assert!(parse_zec("abc").is_err());
        assert!(parse_zec("").is_err());
    }
}

