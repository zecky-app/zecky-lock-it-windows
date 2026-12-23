//! The signing device on Windows (Cupcake or Keystone): pairing it and
//! sending with its signature, by QR codes both ways (the webcam reads the
//! device's codes).

use std::sync::Mutex;

use lockit_wallet::sealit::{ScanProgress, UrScan, UR_ACCOUNTS, UR_PCZT};
use lockit_wallet::Wallet;
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{
    problem,
    wallet::{self as w, MadeIn, Sent, WalletSlot},
    CommandResult,
};

/// Seal it's moving parts while a pairing or payment is under way.
#[derive(Default)]
pub struct SealSlot {
    scan: Mutex<Option<UrScan>>,
    /// The full PCZT and, once made, its proofs (made while the phone signs).
    proving: Mutex<Option<tauri::async_runtime::JoinHandle<CommandResult<Vec<u8>>>>>,
    /// For Cupcake: the full PCZT without proofs (Cupcake makes them).
    cupcake_full: Mutex<Option<Vec<u8>>>,
}

/// Starts reading the phone's codes: "accounts" (pairing) or "pczt" (the
/// signed payment).
#[tauri::command]
pub fn sealit_scan_start(seal: State<'_, SealSlot>, kind: String) -> CommandResult<()> {
    let expected = match kind.as_str() {
        "accounts" => UR_ACCOUNTS,
        "pczt" => UR_PCZT,
        "viewing_key" => lockit_wallet::sealit::VIEWING_KEY,
        _ => return Err(problem("unknown code")),
    };
    *seal.scan.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(UrScan::new(expected));
    Ok(())
}

/// The viewing key read by the webcam, for Watch a wallet.
#[tauri::command]
pub fn watch_scanned_key(seal: State<'_, SealSlot>) -> CommandResult<String> {
    let message = scanned(&seal)?;
    String::from_utf8(message).map_err(|_| problem("That is not a Zcash viewing key."))
}

/// Watch a wallet (as Lock it Mac): a wallet from its viewing key, view
/// only. `made_in`: since when it is used; None for "I don't know"
/// (Orchard's start). Selects it and returns its id.
#[tauri::command]
pub async fn watch_add(app: AppHandle, slot: State<'_, WalletSlot>, name: String, key: String, made_in: Option<MadeIn>) -> CommandResult<String> {
    // The Mac's words for a bad key or name, before the network is asked.
    lockit_wallet::watch_name(&name)?;
    lockit_wallet::clean_viewing_key(&key)?;
    let main = w::main_wallet(&app)?;
    let server = w::birthday_server(&app);
    let id = tauri::async_runtime::spawn_blocking(move || -> CommandResult<String> {
        let since = match made_in {
            Some(made) => Some(made.birthday(w::runtime().block_on(Wallet::chain_tip(&server))?)),
            None => None,
        };
        Ok(w::runtime().block_on(main.add_watch(&name, &key, since, &server))?)
    })
    .await
    .map_err(|e| problem(format!("adding stopped unexpectedly: {e}")))
    .and_then(|r| r);
    w::nudge_slot(&slot);
    let id = id.map_err(w::adding_problem)?;
    w::select(&app, Some(id.clone()))?;
    Ok(id)
}

/// One code read by the webcam (or pasted).
#[tauri::command]
pub fn sealit_scan_push(seal: State<'_, SealSlot>, text: String) -> CommandResult<ScanProgress> {
    let mut scan = seal.scan.lock().map_err(|_| problem("the app is in an unknown state"))?;
    let scan = scan.as_mut().ok_or_else(|| problem("start the scan again"))?;
    Ok(scan.receive(&text)?)
}

fn scanned(seal: &SealSlot) -> CommandResult<Vec<u8>> {
    seal.scan
        .lock()
        .map_err(|_| problem("the app is in an unknown state"))?
        .take()
        .and_then(|scan| scan.message().map(<[u8]>::to_vec))
        .ok_or_else(|| problem("the code was not read completely; scan it again"))
}

/// Pairs the phone whose account code was scanned. `made_in`: when its
/// words were made; none for a brand-new phone wallet (starts near now).
#[tauri::command]
pub async fn sealit_pair(app: AppHandle, slot: State<'_, WalletSlot>, seal: State<'_, SealSlot>, start: lockit_wallet::sealit::PairingStart) -> CommandResult<String> {
    let message = scanned(&seal)?;
    let export = lockit_wallet::sealit::parse_accounts(&message)?;
    let name = lockit_wallet::sealit::wallet_name(export.accounts[0].name.as_deref(), export.from_cupcake());
    let main = w::main_wallet(&app)?;
    let server = w::birthday_server(&app);
    let id = tauri::async_runtime::spawn_blocking(move || -> CommandResult<String> {
        // The owner's answer to "Is this a new wallet?" (as Lock it Mac).
        let tip = w::runtime().block_on(Wallet::chain_tip(&server))?;
        let birthday = start.height(export.from_cupcake(), tip, w::now());
        Ok(w::runtime().block_on(main.add_sealit(&name, &export, Some(birthday), &server))?)
    })
    .await
    .map_err(|e| problem(format!("pairing stopped unexpectedly: {e}")))
    .and_then(|r| r);
    // Success or not, the sync carries on at once (as on the Mac).
    w::nudge_slot(&slot);
    let id = id.map_err(w::adding_problem)?;
    w::select(&app, Some(id.clone()))?;
    Ok(id)
}

/// The payment, as QR codes for the phone.
#[derive(Serialize)]
pub struct Unsigned {
    /// One SVG per frame; more than one is an animated code.
    frames: Vec<String>,
    /// For Cupcake (its own words on the screen).
    cupcake: bool,
    /// For Keystone: larger than it may read (Keystone issue #2294), in KB.
    large_kb: Option<usize>,
}

/// Seal it, step 1: turns the worked-out payment into codes for the phone,
/// and starts the proofs here while the phone signs.
#[tauri::command]
pub async fn sealit_start(app: AppHandle, slot: State<'_, WalletSlot>, seal: State<'_, SealSlot>) -> CommandResult<Unsigned> {
    w::nu8_pause(&app)?;
    let payment = w::take_prepared(&slot)?;
    let wallet = w::wallet(&app)?;
    // Signing on the phone starts here: the same rules as signing on the PC.
    if w::worked_out_too_long_ago(&app, &payment) {
        return Err(crate::problem(lockit_node::rules::words::WORK_OUT_AGAIN));
    }
    w::ready_to_send(&app, &slot, &wallet)?;
    let (full, frames, cupcake, size) = tauri::async_runtime::spawn_blocking(move || -> CommandResult<(Vec<u8>, Vec<String>, bool, usize)> {
        let cupcake = wallet.is_cupcake()?;
        let (full, parts, size) = wallet.seal_start(&payment)?;
        let frames = parts.iter().map(|p| lockit_wallet::qr_svg(p)).collect::<Result<Vec<_>, _>>()?;
        Ok((full, frames, cupcake, size))
    })
    .await
    .map_err(|e| problem(format!("building the payment stopped unexpectedly: {e}")))??;
    if cupcake {
        // Cupcake signs and makes the proofs itself: nothing to prove here.
        if let Some(old) = seal.proving.lock().map_err(|_| problem("the app is in an unknown state"))?.take() {
            old.abort();
        }
        *seal.cupcake_full.lock().map_err(|_| problem("the app is in an unknown state"))? = Some(full);
        return Ok(Unsigned { frames, cupcake: true, large_kb: None });
    }
    *seal.cupcake_full.lock().map_err(|_| problem("the app is in an unknown state"))? = None;
    let proving = tauri::async_runtime::spawn_blocking(move || Ok(Wallet::seal_prove(&full)?));
    if let Some(old) = seal.proving.lock().map_err(|_| problem("the app is in an unknown state"))?.replace(proving) {
        old.abort();
    }
    let large_kb = lockit_wallet::sealit::keystone_may_not_read(size).then(|| size.div_ceil(1024));
    Ok(Unsigned { frames, cupcake: false, large_kb })
}

/// Seal it, step 3: the scanned signature and this PC's proofs together,
/// handed to the network.
#[tauri::command]
pub async fn sealit_finish(app: AppHandle, slot: State<'_, WalletSlot>, seal: State<'_, SealSlot>) -> CommandResult<Sent> {
    let over_tor = w::load_settings(&app).tor;
    w::nu8_pause(&app)?;
    let message = scanned(&seal)?;
    let cupcake_full = seal.cupcake_full.lock().map_err(|_| problem("the app is in an unknown state"))?.take();
    let proven = match cupcake_full {
        // Cupcake's reply carries its own proofs; they are checked on extract.
        Some(full) => full,
        None => {
            let proving = seal
                .proving
                .lock()
                .map_err(|_| problem("the app is in an unknown state"))?
                .take()
                .ok_or_else(|| problem("no payment is waiting for this signature; start again"))?;
            w::step(&app, "Finishing the proofs");
            proving.await.map_err(|e| problem(format!("the proofs stopped unexpectedly: {e}")))??
        }
    };
    let wallet = w::wallet(&app)?;
    let signed = tauri::async_runtime::spawn_blocking(move || wallet.seal_finish(&proven, &message))
        .await
        .map_err(|e| problem(e.to_string()))??;
    w::step(&app, if over_tor { "Connecting over Tor" } else { "Handing it to the network" });
    w::broadcast(&app, &slot, signed, over_tor).await
}

/// Stops a Seal it payment that was not finished.
#[tauri::command]
pub fn sealit_cancel(seal: State<'_, SealSlot>) {
    if let Ok(mut proving) = seal.proving.lock() {
        if let Some(job) = proving.take() {
            job.abort();
        }
    }
    if let Ok(mut scan) = seal.scan.lock() {
        *scan = None;
    }
    if let Ok(mut full) = seal.cupcake_full.lock() {
        *full = None;
    }
}
