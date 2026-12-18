# Zecky Lock it for Windows

The same calm, self-custody Zcash wallet as Lock it for Mac. Savings, Safety, Dignity, Quiet.

Two pieces are here so far: **the lock** (who may release funds) and **Go Max** (starting,
watching and stopping your own pruned node). There is no wallet yet.

## What is here

| Path | What it is |
|---|---|
| `crates/lockit-auth` | The lock: a vault sealed by Windows Hello (TPM) and/or a passphrase (with an optional six-digit code), and the kinds of key. A FIDO2 security key is an extra check the app enforces, not part of the seal (as on Lock it Mac). |
| `crates/lockit-node` | Go Max: writes the Zakura and Zaino configs, starts both, reads the node's status, and stops both cleanly (on Windows through a small Ctrl-C helper, see `process.rs`). |
| `crates/lockit-tor` | Go Max's own onion address (Arti, Tor in Rust): made on the first start, kept after that, forwarding only the wallet port. For reaching the node from a paired phone; off until phone pairing exists. |
| `src-tauri` | The app shell (Tauri 2, Rust). Commands for the *practice lock* and for Go Max. |
| `.github/workflows/windows.yml` | Builds the node for Windows, tests the clean stop on a real Windows runner, builds the unsigned installer. Runs once the repo is pushed. |
| `ui` | The window: plain HTML, CSS and JavaScript, no build step, no remote content. Newsreader and Inter are bundled. |

## Practice build

The app seals a random *practice secret*, not a wallet. It exists so the keys can be tried
on a real Windows PC without any risk: set up a lock, close the app, open it again, and
check that the same eight-character fingerprint comes back.

## Go Max

The node programs are not in this repository. CI builds them from pinned upstream
sources (see the workflow) and the installer carries them in `node\`. For a local build,
copy `zakurad.exe`, `zainod.exe`, `SHA256SUMS.txt` and `SOURCES.txt` into
`src-tauri/node/` and build with:

```
cargo tauri build --config src-tauri/tauri.gomax.conf.json
```

Phone access over Tor (an onion service with this install's own address, passing on only
the wallet port) is built but off since beta 2 (`PHONE_ACCESS` in `src-tauri/src/go_max.rs`),
until phone pairing exists. Nothing on the PC accepts connections from outside.

Go Max is private by default: the node listens on this computer only, so other nodes
cannot connect in, Windows never shows a firewall prompt, and the RPC and wallet ports
stay on `127.0.0.1`. The chain state lives in `%LOCALAPPDATA%`, never roaming.

To try the start and stop logic by itself:

```
cargo run --example go_max_smoke -p lockit-node -- zakurad.exe zainod.exe C:\go-max-test 20 3
```

## Status, honestly

- The vault, the passphrase key and the key policy are covered by tests that run anywhere:
  `cargo test -p lockit-auth`. Go Max's config writing: `cargo test -p lockit-node`.
- Go Max's start, status and clean stop have run against the real Zakura and Zaino:
  natively on Linux, and as Windows programs under Wine. Not yet on real Windows; the
  CI job `go-max-windows` does that once the repo is pushed.
- The onion address is made offline and kept across restarts (tested on Linux and under
  Wine). Publishing it on the Tor network has not been tried: no network where it was
  built. The pairing QR is not built yet; it must match Lock it Mac's format.
- The Windows Hello and security-key code type-checks for Windows, but has **never been run
  on a real Windows PC**. Do not protect funds with it until it has been tested on hardware
  and reviewed by someone independent.
- The lock artwork and app icon are placeholders drawn for this build, not the Lock it Mac
  assets.

## Running it

On Windows 11, with Rust (MSVC toolchain) and the Tauri CLI installed:

```
cargo install tauri-cli --version "^2" --locked
cargo tauri dev
```

On a Mac the same commands show the window; only the passphrase key works there.

## Rules of the house

- The window draws and asks. Secrets cross into it only to be shown: the 24 words and the viewing key, after the keys and the time lock, with the window hidden from screen capture.
- Every key the owner picked is asked to open the lock. There is no "any one of them".
- Network: sync reads from the chosen server (or Go Max); payments go over Tor when "Send payments over Tor" is on; prices from public sources; the update check only when pressed. No Zecky server.
- Fonts: Newsreader and Inter, SIL Open Font License (see `ui/fonts`).

## License and disclaimer

Zecky Lock it is free, open-source software under the Apache License 2.0 (see `LICENSE` and `NOTICE`).
It is provided **as is, without warranty of any kind**, and you use it at your own risk. It is
self-custody software: nobody can recover lost words, and payments are final. Beta: use small
amounts only. Full text for users: `packaging/LICENSE-AND-DISCLAIMER.txt` (shown by the installer).
