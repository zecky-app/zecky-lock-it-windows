//! Zecky Lock it for Windows: the app shell.
//!
//! It holds the wallet (`wallet`): the lock with one to three keys, the
//! sealed 24 words, sync, sending and the time lock (`rules`), and Go Max,
//! the owner's own pruned node (`go_max`).
//!
//! Rules this file keeps:
//!
//! * The window draws and asks. Secrets cross into it only to be shown:
//!   the 24 words (new, or "Show the words") and the viewing key, after the
//!   keys and the time lock, with the window hidden from screen capture.
//!   Everything else returns summaries, never a secret.
//! * System prompts (Windows Hello, "touch your security key") block, so
//!   they run on a worker thread and never freeze the window.

mod firstrun;
mod go_max;
mod machine;
mod onion_gateway;
mod rules;
mod sealit;
mod updates;
mod wallet;

use lockit_auth::{keys::passphrase::PassphraseKey, KeyKind, KeySource};
use serde::{Deserialize, Serialize};
use tauri::{Manager, WebviewWindow};

/// Which kinds of key this computer can use.
#[derive(Serialize)]
struct Availability {
    device_hello: bool,
    security_key: bool,
    passphrase: bool,
}

/// A key as the window shows it.
#[derive(Serialize)]
pub(crate) struct KeySummary {
    pub(crate) kind: KeyKind,
    pub(crate) label: String,
}

/// One key the owner chose while setting up.
#[derive(Deserialize)]
pub(crate) struct ChosenKey {
    pub(crate) kind: KeyKind,
    pub(crate) label: String,
    /// Only for a passphrase key.
    pub(crate) passphrase: Option<String>,
}

/// An error as the window shows it.
#[derive(Serialize)]
pub(crate) struct Problem {
    cancelled: bool,
    message: String,
    /// A payment was signed but not handed to the network yet; it can be
    /// handed over again without paying twice.
    unsent: bool,
}

impl From<lockit_auth::Error> for Problem {
    fn from(error: lockit_auth::Error) -> Self {
        Self {
            cancelled: matches!(error, lockit_auth::Error::Cancelled),
            message: error.to_string(),
            unsent: false,
        }
    }
}

pub(crate) fn problem(message: impl Into<String>) -> Problem {
    Problem { cancelled: false, message: message.into(), unsent: false }
}

impl From<lockit_wallet::Error> for Problem {
    fn from(error: lockit_wallet::Error) -> Self {
        problem(error.to_string())
    }
}

pub(crate) type CommandResult<T> = Result<T, Problem>;

/// The raw handle of the app window, so system prompts appear above it.
#[cfg(windows)]
pub(crate) fn raw_window_handle(window: &WebviewWindow) -> isize {
    window.hwnd().map(|hwnd| hwnd.0 as isize).unwrap_or(0)
}

/// Builds the source that answers for one kind of key.
pub(crate) fn source_for(
    kind: KeyKind,
    passphrase: Option<&str>,
    #[allow(unused_variables)] window_handle: isize,
) -> Result<Box<dyn KeySource>, lockit_auth::Error> {
    match kind {
        KeyKind::Passphrase => Ok(Box::new(PassphraseKey::new(passphrase.unwrap_or_default()))),
        // For a code key, `passphrase` carries the six digits.
        KeyKind::Code => Ok(Box::new(PassphraseKey::code(passphrase.unwrap_or_default()))),
        #[cfg(windows)]
        KeyKind::DeviceHello => Ok(Box::new(lockit_auth::keys::windows_hello::WindowsHelloKey::new())),
        #[cfg(windows)]
        KeyKind::SecurityKey => Ok(Box::new(lockit_auth::keys::security_key::SecurityKey::for_window(
            window_handle,
        ))),
        #[cfg(not(windows))]
        other => Err(lockit_auth::Error::Unavailable {
            kind: other,
            reason: "this kind of key works on Windows only".into(),
        }),
    }
}

/// Which keys this computer offers.
///
/// Runs on a worker thread: Windows refuses to wait for its answers on the
/// window's own thread, and would quietly report "not available".
#[tauri::command]
async fn availability() -> Availability {
    tauri::async_runtime::spawn_blocking(|| {
        #[cfg(windows)]
        {
            Availability {
                device_hello: lockit_auth::keys::windows_hello::WindowsHelloKey::is_available(),
                security_key: lockit_auth::keys::security_key::SecurityKey::is_available(),
                passphrase: true,
            }
        }
        #[cfg(not(windows))]
        {
            Availability { device_hello: false, security_key: false, passphrase: true }
        }
    })
    .await
    .unwrap_or(Availability { device_hello: false, security_key: false, passphrase: true })
}

/// Starts the app.
pub fn run() {
    let app = tauri::Builder::default()
        // One Lock it at a time: a second copy would fight the first over the
        // node, its ports and its database. Opening Lock it again just brings
        // the running window to the front.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        // The Save dialog for Export CSV… (used from Rust only, so no
        // permission is given to the page).
        .plugin(tauri_plugin_dialog::init())
        .manage(go_max::GoMaxSlot::default())
        .manage(machine::PowerSlot::default())
        .manage(wallet::WalletSlot::default())
        .manage(onion_gateway::OnionGateway::default())
        .manage(sealit::SealSlot::default())
        .setup(|app| {
            // A Tailscale address is used only while Tailscale runs (NEW-03).
            lockit_wallet::set_tailscale_check(lockit_node::process::tailscale_up);
            // The lock on the window and in the taskbar, set explicitly so
            // the taskbar never falls back to a generic icon.
            if let (Some(window), Some(icon)) = (app.get_webview_window("main"), app.default_window_icon().cloned()) {
                let _ = window.set_icon(icon);
            }
            // On a small screen (a 768-pixel laptop) the window would run past
            // the taskbar and hide the buttons at the bottom: fit it to the
            // screen's free area instead.
            if let Some(window) = app.get_webview_window("main") {
                if let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) {
                    let area = monitor.work_area();
                    let height = size.height.min(area.size.height);
                    let width = size.width.min(area.size.width);
                    if (width, height) != (size.width, size.height) {
                        let _ = window.set_size(tauri::PhysicalSize::new(width, height));
                        let _ = window.set_position(tauri::PhysicalPosition::new(
                            area.position.x + (area.size.width - width) as i32 / 2,
                            area.position.y + (area.size.height - height) as i32 / 2,
                        ));
                    }
                }
            }
            // Wallet files an erase could not remove go before the sync starts.
            let _ = wallet::clear_leftover_wallet(app.handle());
            wallet::start_syncing(app.handle().clone());
            machine::watch(app.handle().clone());
            machine::start_if_on(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            availability,
            wallet::wallet_overview,
            wallet::wallet_new_words,
            wallet::wallet_use_words,
            wallet::wallet_forget_words,
            wallet::wallet_create,
            wallet::wallet_receive,
            wallet::wallet_receive_transparent,
            wallet::wallet_all_addresses,
            wallet::wallet_request_qr,
            wallet::wallet_activity,
            wallet::wallet_take_arrival,
            wallet::wallet_export_csv,
            wallet::window_hide_from_capture,
            firstrun::camera_state,
            firstrun::open_camera_settings,
            sealit::watch_add,
            sealit::watch_scanned_key,
            wallet::wallet_prepare,
            wallet::wallet_open_lock,
            wallet::wallet_close_lock,
            wallet::wallet_send_screen,
            wallet::wallet_send,
            wallet::wallet_send_again,
            wallet::wallet_sync_now,
            wallet::wallet_show_words,
            wallet::wallet_viewing_key,
            wallet::keyring_select,
            wallet::keyring_add,
            wallet::keyring_remove,
            wallet::keyring_rename,
            firstrun::first_run,
            firstrun::terms_accept,
            firstrun::tour_seen,
            firstrun::open_page,
            wallet::keyring_layout,
            wallet::keyring_erase_main,
            sealit::sealit_scan_start,
            sealit::sealit_scan_push,
            sealit::sealit_pair,
            sealit::sealit_start,
            sealit::sealit_finish,
            sealit::sealit_cancel,
            wallet::wallet_erase,
            wallet::settings_get,
            wallet::settings_set_server,
            wallet::settings_set_tor,
            wallet::settings_set_wait,
            rules::lock_rules,
            rules::time_lock_choose,
            rules::time_lock_keep,
            rules::time_lock_request,
            rules::time_lock_cancel_request,
            rules::break_glass,
            rules::seen_broken,
            rules::code_set,
            rules::code_remove,
            rules::app_unlock,
            rules::set_ask_on_start,
            rules::lock_log,
            rules::seckey_add,
            rules::seckey_remove,
            rules::seckey_test,
            rules::seckey_removal_start,
            rules::seckey_removal_cancel,
            rules::contacts_add,
            rules::contacts_rename,
            rules::contacts_remove,
            rules::contacts_only_saved,
            wallet::wallet_parse_request,
            wallet::wallet_read_request,
            wallet::wallet_check_rows,
            wallet::wallet_rows_from_text,
            wallet::wallet_prepare_batch,
            wallet::wallet_paid_lines,
            wallet::wallet_plan_move,
            wallet::price_get,
            wallet::price_last,
            wallet::wallet_do_move,
            go_max::go_max_view,
            go_max::go_max_start,
            go_max::go_max_stop,
            go_max::go_max_try_again,
            go_max::go_max_remove_data,
            go_max::go_max_set_data_drive,
            go_max::go_max_choose_at_stop,
            go_max::go_max_break_choice,
            machine::go_max_check_computer,
            machine::go_max_drives,
            machine::go_max_prefs,
            machine::go_max_set_plugged_in_only,
            machine::go_max_set_stays_on_node,
            machine::go_max_checked,
            updates::check_for_updates
        ])
        .build(tauri::generate_context!())
        .expect("Zecky Lock it could not start");

    app.run(|handle, event| {
        // Never leave the node running after the window is gone, and give it
        // the chance to stop cleanly first.
        if let tauri::RunEvent::Exit = event {
            go_max::stop_on_exit(handle);
        }
    });
}
