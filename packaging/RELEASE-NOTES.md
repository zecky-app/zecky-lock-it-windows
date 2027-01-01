# Zecky Lock it for Windows 0.6.1

A calm, self-custody Zcash wallet for Windows, with Go Max: your own pruned Zcash
node, optional, on your PC. Free and open source (Apache-2.0).

All Zecky apps (Lock it for Mac and Windows, Rock it for Umbrel and iPhone) share one
version number and are released and fixed together.

Install it over 0.6.0 or any beta from 15 on: your wallet and Go Max's data stay. From
beta 14 or older, **back up your wallet first**: on its first start the wallet file is
upgraded (since beta 15), and older versions can't open it afterwards (see beta 15 below).

## Downloads

| File | What |
|---|---|
| `ZeckyLockIt-0.6.1-setup.exe` | Installer. Per-user, no admin rights needed. |
| `ZeckyLockIt-0.6.1-portable.zip` | The same app as a folder: unzip and run `Zecky Lock it.exe`. |
| `SHA256SUMS.txt`, `SHA256SUMS.txt.asc` | Checksums, and my signature on them. |
| `zecky-release-key.asc` | My public signing key. Fingerprint: `5FAF 9FC6 6F04 5B5F 7148 4960 77EB 552B C4BF DDD8`. |
| `VERIFY.txt` | How to check the download, in two minutes. |

Not code-signed yet: Windows SmartScreen may ask you to confirm ("More info", then
"Run anyway"). Check the download first: see `VERIFY.txt`.

SHA-256 (the same as in `SHA256SUMS.txt`):

```
6f75fd85bef6fae910a67d7e04cba0c2eeb032f8cd023c2868888d04429fdeaa  ZeckyLockIt-0.6.1-setup.exe
7704dfb1a956cd6f79e2afa1fdc3f585f6338ade9e4b37a1b0f52bf057184a15  ZeckyLockIt-0.6.1-portable.zip
```

Node programs inside (Lock it checks these before it starts them; rebuild them byte for
byte with `scripts/repro-node-windows.sh`):

```
a2ca5601f875e57b841b04fb92835708916cccbf40c1c5c1ba6c6c5c907c96f4  node/zakurad.exe  (Zakura 1.11.1)
699506cd53535288c9d5cd05c4e4beffd687907a3604fd53db59dc7411450640  node/zainod.exe   (Zaino 0.12.0 + zaino-patches)
5803bb9ca6d4ced0de4e423c5c577fa26cac8932a1aac20de4ee1c7ad7931c26  node/arti.exe     (Arti 2.9.0)
```

This release's tag binds the source to a BLAKE3 digest (git-bolt): check it with
`git bolt verify tag '<tag>'` in a clone (git-bolt 6).

Needs Windows 10 (1903+) or 11, x64. Go Max needs about 30 GB free.

## What's new in 0.6.1

- **Go Max moves to Zakura 1.11.1** (stable, 1 Jan 2027), which follows the chain to
  block 3,773,636, about 11 Jan 2027 (1.11.0 stops at 3,752,904, about 4 Jan). Zaino
  0.12.0 with zaino-patches 0001-0004 and Arti 2.9.0 stay.
- **The node upgrades its database in place** (format 35.1.0) on its first start: no
  resync.
- **Sending through Go Max answers sooner.** The node now refuses a payment at once when
  one of its transparent coins is already spent, and gives up on a missing earlier
  payment after seven seconds instead of waiting long.
- **Zakura's new recovery trees stay off**, so the pruned node keeps its usual disk use.
- **The stop date no longer shows too late while the node catches up** (as Lock it for
  Mac). A node days behind counted from its own older blocks; the date now follows the
  network.

## What's new in 0.6.0 (the same fixes as Lock it for Mac, 21 Dec)

- **Tor and the "Really open the lock?" pause are kept inside the lock**, so another
  program on this PC can't change them. Every change of either asks your keys.
- **Wrong codes wait.** After 3 wrong codes or passphrases in a row, each try waits
  longer (30 seconds up to an hour), by the clock and by Zcash blocks.
- **The time lock counts blocks only from the built-in servers or Go Max.** On a server
  you added yourself, they count no faster than this PC's clock.
- **Over Tor, a payment never goes to the server Lock it reads from.**
- **"Stay on my node"** (Go Max): when the node pauses, stops or falls behind, the wallet
  waits for it instead of reading from a server. Without it, the status line names the
  server it reads from meanwhile.
- **A Tailscale address is used only while Tailscale runs on this PC**, so traffic to
  your node never crosses another network unencrypted.
- **Lock it's Tor for onion servers is used only while its own Arti holds the port.**
- **Handing the lock to another wallet** finishes on the next opening if it was
  interrupted.
- **What a server sees**, said plainly: this PC's internet address and your transparent
  address, never your words or your shielded Zcash.
- **Acknowledgements are complete:** THIRD-PARTY-NOTICES.txt lists all 931 Rust crates in
  the four programs, with their license texts.
- **Restoring or adding a wallet with Go Max chosen works.** The birthday is looked up on
  the public server: Go Max, a pruned node, no longer holds old blocks (it failed with
  "block not found").
- **Erase everything removes the wallet's files for real.** Before, the sync could keep them
  open, so a new wallet found "a wallet already exists here". Go Max's node data stays.
- **The window keeps responding during a long sync**, such as after restoring an old wallet:
  the lock's rules and Check for updates no longer wait on the window's own thread.
- **"Stay on my node" says it plainly:** blocks older than the node keeps still come from
  your server, as after a restore.
- **Check for updates** understands the new release tags.
- No more beta warnings: only the disclaimer.
- **Go Max moves to Zakura 1.11.0** (stable, 23 Dec), which follows the chain to block
  3,752,904, about 4 Jan 2027 (1.10.2 stopped at 3,728,739, about 29 Dec). Zaino 0.12.0
  with zaino-patches 0001-0004 and Arti 2.9.0 stay. 1.11.0 changes verbose transaction
  replies only for NU9 transactions, which mainnet does not have; Zaino reads them as
  before. Before block 3,752,904 Go Max needs the next Zakura: it comes in an update as
  soon as one is out.

## What's new in beta 17 (the same fixes as Lock it for Mac build 25)

- **Switching "Send payments over Tor" off asks your keys first.** While a payment still
  waits for Tor, a warning comes first. There is no per-payment Tor switch any more:
  Settings decide, as on the Mac.
- **Choosing another server asks your keys first.** Cancel, and the server you had is
  shown again.
- **Removing any wallet asks your keys**, also a Seal it wallet or a watch wallet.
- **Go Max after a long sleep:** while the node is more than 60 blocks behind, Lock it
  reads from your server, also after a restart or a long sleep, until the node is up to
  date.
- **A new wallet's starting block** is never above what the clock allows, so a server
  reporting a far-off height cannot start a wallet past its own payments.
- **Multi-part QR codes** (Keystone, Cupcake) whose parts cannot hold the message they
  announce are refused before reading.
- **The receipt** shows what stays locked, every digit.
- Go Max is unchanged: Zakura 1.10.2 (stop block 3,728,739; Zakura projects 29 Dec 2026),
  Zaino 0.12.0 with zaino-patches 0001-0004, Arti 2.9.0. Zakura 1.10.3 has the same stop
  block. Go Max needs a Zakura with a later stop block before then: it comes in an
  update as soon as one is out.

## What's new in beta 16 (security fixes from our own review)

We reviewed Lock it for Windows ourselves, the way an outside audit would, and fixed
what we found.

- **The time lock now also holds for "Show the words" and the viewing key.** Before,
  someone with your keys could show the 24 words without waiting. Breaking the glass
  still works, and is recorded.
- **Your 24 words stay out of screenshots, recordings and screen sharing** while they
  show, as the viewing key already did and as on Lock it for Mac.
- **An open lock closes by itself after 2 minutes** (up to 10 minutes on the Send screen,
  never while a payment is being sent), and after 2 minutes without mouse or keyboard,
  as on Lock it for Mac.
- **A payment that was signed but not delivered is kept after a restart**, so "Send
  again" is still there. It is removed once it gets through or expires.
- **Go Max on another drive:** only NTFS drives, and its folder is now open to you,
  SYSTEM and Administrators only, so other users of the PC can't change it. An existing
  folder is put right when Go Max starts.
- **Go Max's programs (and Lock it's Tor) are held** from their check until they have
  started, so they can't be swapped in between.
- **Lock it only reads from Go Max when the wallet port belongs to Go Max's own
  wallet service**, not to another program that took the port first.
- **"Copy a problem report" no longer names your own server**, an onion address or an
  IP address.
- The Tor setting now says it plainly: reading the chain does not go over Tor; read from
  Go Max or an onion server to keep that private too.
- The in-app Tor for phone access (not in use yet) is no longer built in, and an old
  test lock is gone: less code in the app.
- Library updates: serde_json 1.0.157, url 2.5.9, cookie 0.18.4.
- The uninstaller now says your wallet folder stays.
- **Go Max no longer trusts a node that is behind after a restart.** Until a server has
  answered, the node's own estimate of the newest block has to agree too, so new
  payments are read from your server while the node catches up.
- **Recent problems names the cause** in the engine's own words: one line, at most 240
  characters, with addresses, keys, onion names and transaction IDs left out. Kept in
  memory only.
- **Zakura 1.10.2** for Go Max (same stop block, 3,728,739; adds support for a possible
  shielded-pool freeze, with no freeze height set, so nothing changes in practice), and
  **Arti 2.9.0** for Tor. Zaino 0.12.0 with zaino-patches 0001-0004, unchanged. Both new
  programs are reproducible builds: see docs/REPRODUCIBLE-WINDOWS.md.

## What's new in beta 15 (bug fix: sending after NU8)

- Sending works again. Lock it's engine is on the official NU8 releases of the Zcash
  libraries (zcash_client_backend 0.26.0, zcash_client_sqlite 0.24.0, zcash_protocol
  0.12.1), the same as Lock it for Mac.
- **One-way wallet upgrade.** On its first start beta 15 upgrades the wallet file; beta
  14 and older can't open it afterwards. Before installing, copy the folder
  `%LOCALAPPDATA%\app.zecky.lockit\wallet` somewhere safe (not `go-max`: that is the
  node, about 30 GB). Your recovery words restore the wallet in any case.
- A received payment can be sent on once the blocks up to it are checked (a stricter
  rule in the new libraries). Usually a few minutes after Lock it is up to date.
- The NU8 safety net now treats NU8 as known. A server still on the old upgrade past
  block 3,685,000, or an upgrade Lock it doesn't know, stops syncing to stay safe.
- Sending over Tor now goes through the Tor program Lock it ships (node\arti.exe, Arti
  2.8.0), each server on a circuit of its own; prices over Tor too. The Tor inside the
  new Zcash libraries (Arti 0.44) stalls on Windows ("Connecting over Tor" never ended
  in a test build), while Lock it for Mac uses it without trouble.
- Activity: tap a payment to see its status, block, date, fee and transaction ID, with a
  button to copy the ID.
- Sync and Go Max now show the network upgrade: NU8, since block 3,685,000.
- Known: with "Send over Tor" off, a payment goes to Go Max, and in a test your own node
  accepted it but did not pass it on to the network. Keep "Send over Tor" on (the default).
- Go Max is unchanged: Zakura 1.10.0 and Zaino 0.12.0 with zaino-patches 0001-0004.

## What's new in beta 14 (bug fix: Go Max through NU8)

- Go Max's wallet service is updated to Zaino 0.12.0, which reads NU8 blocks. Go Max
  no longer takes a break at NU8: it keeps running on your own node, and Lock it moves
  back from the public server to Go Max by itself.
- On its first start Zaino 0.12.0 uses a new settings layout, written by Lock it. Go Max
  stores no index of its own, as before, so there is nothing to rebuild.
- Sending still pauses after NU8 with a plain message. NU8 sending comes in the next
  Zecky update, on the new wallet libraries. Syncing and receiving carry on. Your Zcash
  is safe.
- Go Max's node stays on Zakura 1.10.0 (next stop block 3,728,739, about 29 Dec).
- Zaino is built from its 0.12.0 tag with four small changes (zaino-patches/): Windows
  file I/O, skipping fork tips the node no longer serves (the same fix as on the Mac), and
  subtree roots without looking up old blocks a pruned node no longer has (without it,
  every wallet sync through Go Max failed: "no block at 558822, where a subtree completed").
  Our two earlier Zaino changes are gone.
  Built twice, byte-identical (docs/REPRODUCIBLE-WINDOWS.md).

## What's new in beta 13 (bug fix: node update)

- Go Max's node is updated to Zakura 1.10.0. Zakura 1.9.x stops at block 3,678,627
  (15 Dec); 1.10.0 follows the chain to block 3,728,739 (about 29 Dec).
- NU8 activates on Mainnet at block 3,685,000 (about 17 Dec). From that block sending
  pauses with a plain message until a Zecky update; syncing and receiving carry on.
  Your Zcash is safe.
- Go Max takes its short break at NU8: its wallet service doesn't know NU8 yet. Lock it
  asks first; with your OK it reads from a public server until the node update.
  Sending stays over Tor.

## What's new in beta 12

- Go Max's node is updated to Zakura 1.9.3: its security limits, and its database
  format 35. The first start updates Go Max's data in place (a few minutes, longer on
  an older PC; no new sync). Older Lock it versions can't open it afterwards.
  The stop stays at block 3,678,627, about 15 Dec: the version that moves it follows.
- NU8: if the network upgrades before Lock it knows NU8, syncing and receiving carry
  on and sending pauses with a plain message. Nothing is sent until a Zecky update.
- Onion servers: under Network › Other you can enter a .onion server. Lock it reads
  from it through its own Tor (Arti 2.8, started only for this, on this PC only).
  Tested with Cake Wallet's public onion. Go Max does not replace an onion you chose.

## What's new in beta 11 (bug fix)

- Go Max's node is updated to Zakura 1.9.1. It follows the chain up to block
  3,678,627, about 15 Dec. Same database as 1.9.0: no new sync, nothing to do.
- The short-break question for the 1.9.0 stop is gone. If the next Zakura is not out
  in time, the Go Max page asks again from block 3,671,715 (about 13 Dec).
- 1.9.1's new setting to refuse transactions from a shielded pool stays off.

## What's new in beta 10 (bug fix)

Go Max's node (Zakura 1.9.0) stops following the chain at block 3,660,343, about
10 Dec, until its next version is out. This update handles that calmly:

- The Go Max page says: "Node update follows. Zakura's next version is expected
  before 10 Dec; Lock it will update your node when it's out."
- About 48 hours before (from block 3,653,431) the Go Max page asks once: may Lock it
  read from a public server during the short break? Allow / Not now. Your answer is
  kept.
- About an hour before the stop (from block 3,660,199) the node rests. If you
  allowed it, Lock it reads from a public server and the status line says "Using a
  public server until your node update". If not, Go Max pauses with a plain
  message; your wallet stays viewable. Nothing switches without you.
- Reading from a public server does not go over Tor on Windows; sending stays over
  Tor.
- A PC that slept past that point, or Lock it started later, is handled at once:
  no node that refuses to start.
- Once a Lock it update brings the next node version and it has caught up, Lock it
  reads from your own node again by itself.
- Nothing changes for wallets without Go Max.

## What's new in beta 9

The same as Lock it for Mac (build 18):

- **Pay several recipients in one transaction.** Up to 50, all of them or none:
  Send › Several recipients, or Settings › Business › Pay several recipients. Type
  the rows, pick names from the address book, paste many addresses at once, set the
  same amount for each, or import a list (one payment per line: address, amount in
  ZEC, note). Every row is checked; the receipt shows each one, exact to the zat,
  before anything is sent. A ZIP-321 request for several recipients (address.2,
  amount.2, …), which beta 8 refused, now opens the same screen and is paid in full
  or not at all.
- **Activity:** such a payment is one line ("Sent to 3 recipients") that opens to
  every recipient with amount and note; the CSV export has a row for each, with the
  fee on the first.
- **Settings › Business** is a calm list: Pay several recipients, Watch a wallet,
  Viewing key, Bookkeeping, each on its own page.
- **The value of your balance, also over Tor** (as Lock it Mac build 17). CoinGecko
  alone often refused requests from Tor, so no value showed with Tor sending on.
  Now, about every 15 minutes, Lock it asks two of CoinPaprika, Kraken, Coinbase
  and CoinGecko, picked at random, each over its own Tor connection, and shows a
  price only when they agree within 2%; a third decides a disagreement. The last
  agreed price stays, also after a restart, with its age once it is older than an
  hour. Settings › Display says which two agreed and when.
- Fix: while Go Max catches up, its page says Lock it reads from zec.rocks, not
  Go Max's own 127.0.0.1 address.
- Fix: the viewing key's QR code shows above the key text, in view on a laptop
  screen.
- **Receive, as on Lock it Mac:** Request an amount (in ZEC, or in your chosen
  currency at the latest price; the QR code and Copy then carry a ZIP-321 request),
  and All addresses (every shielded address the wallet has handed out, with how
  often each was paid; click one to copy it). Once your address has been paid, a
  fresh one appears, so payers cannot be linked to each other by the address.
- **Send, as on Lock it Mac:** Max sends everything available, minus exactly the
  network fee, so nothing is left behind. Or tick "Include the network fee in this
  amount": the receiver gets the amount minus the fee.
- Fix: Go Max starts again by itself when Lock it opens, if you left it on (as on
  Lock it Mac). Switch it on once after this update; from then on it stays on.
- Fix: the QR codes on Receive sit in the middle.
- Fix: on a small laptop screen the window fits the screen, and the check before
  sending keeps the fee, the total and what stays locked in view: only the list of
  recipients scrolls, and the Send button always stays in view.
- Fix: the lock icon is set on the window itself, for the taskbar.
- Clearer message for a payment request Lock it cannot read.

Same node as beta 8: Zakura 1.9.0 and the NU7 build of Zaino. Your Zcash is not
affected.

## What's new in beta 8

- **Go Max's node: Zakura 1.9.0.** It follows the chain up to block 3,660,343
  (about 10 December); 1.8.9 stopped at 3,643,309 (about 5 December). Go Max keeps
  its private, legacy network setup, as before.
- **The Go Max page says up to which block** this node version follows the chain.
  The Go Max button stays quiet until then.
- A further node update for NU 7.1 follows in December.

## What's new in beta 7

The same as Lock it for Mac:

- **Signing devices: Keystone and Cupcake** (experimental). Pair one from the +
  next to your wallets; its keys stay on the device, and every payment is signed
  there. Pairing asks whether the wallet is new or already holds Zcash, so its
  older payments show up. The webcam now reads moving QR codes reliably.
- **"Up to date" means the newest blocks are checked.** Older blocks are checked
  after that; meanwhile the balance says it may still grow. Each wallet sends once
  its own blocks are checked.
- **A message when Zcash arrives,** once per payment.
- **Watch a wallet** from its viewing key, such as your shop's: balance, payments
  and memos, never able to spend.
- **Export a wallet's payments as CSV** (Activity), for your bookkeeping.
- **Settings › Business:** watch a wallet, share a viewing key (hidden from
  screenshots while it shows), export CSV.
- **Settings › Security › Camera:** whether Windows allows the camera, with a
  button to Windows' camera settings.
- **The Go Max button** shows the switch: the coin sits right while Go Max is on.
- Fix: a wallet with older blocks to check no longer gets stuck on Go Max ("put_blocks
  requires that the provided block range be sequential"). Go Max keeps only recent
  blocks, so Lock it reads the older ones from the public server and says so.

Same node as beta 6: Zakura 1.8.9 and the NU7 build of Zaino.

## What's new in beta 6

- **Lock it moves to your own node reliably.** Go Max now counts as up to date
  against real heights (the blocks its peers announce, and zec.rocks), not the
  node's own time-based guess. Since NU7's 25-second blocks that guess ran a few
  blocks ahead, so the move to your own node could take hours.
- **"Your own node (Go Max)" in Settings › Network.** Pick it once Go Max is up to
  date; no address to type. While Go Max is off or catching up, Lock it reads from
  zec.rocks and says so.
- **Sending waits until the wallet is up to date.** Right after starting, a payment
  could be built on an old view of the chain and refused as expired. Now Lock it
  says it is still catching up, with the block it is at. A payment that expired before it got
  through is named and dropped: it was never paid.
- Small: no "node not answering" flashing during a slow moment, the Go Max page no
  longer shows a network height below the node's, dates in English, "since Canopy"
  wording, and the licence field matches the LICENSE file (Apache 2.0).

Also in beta 6, the same as Lock it for Mac:

- **Receive › Transparent.** Your wallet's transparent (t1) address, for senders
  that cannot pay a shielded one, shown in a red PUBLIC frame. When Zcash arrives
  there, Lock it asks to lock it in, so it is private again.
- **Sign with Cupcake.** A Cupcake wallet can be your signing phone, like Seal it.
  "Seal it phone" is now called "signing phone".
- **TEX payments** show in Activity as "TEX payment" and "TEX payment · forwarding fee".
  If only part of a payment gets through, Lock it says which part.
- **Wallet name on Receive and Send.** With several wallets, the one you are using
  is named under the title.
- **The time lock counts blocks as well as time,** so moving the PC's clock does
  not open it sooner.
- **Prices over Tor** when Tor is on for sending.
- Fix: after switching wallets, Receive › Transparent could show the previous
  wallet's address.
- Safety: payment QR codes with impossible lengths are refused.

Same node as beta 5: Zakura 1.8.9 and the NU7 build of Zaino.

## What's new in beta 5

- **Fix: Lock it now moves to your own node once Go Max is up to date.** In beta 4
  the node synced fine, but its wallet service (Zaino) did not know the NU7 network
  upgrade (block 3,543,405) and stopped there, so Lock it stayed on zec.rocks. Beta 5
  ships the same Zaino as Lock it for Mac (the NU7 build). Nothing else changed: same
  node (Zakura 1.8.9), same data, no new sync.

## New in beta 4

- **Fix: Go Max no longer stops at block 2,713,001.** In beta 3 the node stopped for
  good there, at the first old-style (Sprout) transaction it had to check: since
  Zakura 1.8.8, checking those is a build option, and beta 3's node was built
  without it. Beta 4's node has it. Your node's data is fine (Zakura retries such a
  block instead of marking it bad): install beta 4 and Go Max carries on from where
  it stopped.
- **Node updated to Zakura 1.8.9** (was 1.8.8): less CPU at the tip and during sync,
  quicker reconnects after a restart, stricter limits on oversized blocks and on the
  node's local counters. It still follows the chain up to block 3,643,309 (about
  5 December).
- **One way only:** the first start of beta 4 upgrades Go Max's data to Zakura's
  new database format, in place, without a new first check ("Upgrading the chain
  state" while it starts). After that, beta 3 or earlier can no longer open it. Stay
  on beta 4 or later.

## New in beta 3

- **Expected finish.** While the first check runs, the Go Max page shows when it
  should be done. The speed is measured on this PC, and the 2022-23 spam years
  (blocks 1,710,000 to 2,100,000), the slowest stretch, are counted in. A line under
  the status says whether the spam years are still ahead, under way or done.
- **Data overview** on the Go Max page: downloaded, kept on this PC, removed after
  check, and uploaded. Every block is checked on this PC first, then old block data
  is removed. Counted on this PC from the node's own counters; nothing is sent.
- **Data in "Before you start Go Max":** the first sync downloads about 350 GB. If
  Windows marks the connection as metered, Lock it says so. It never stops you
  starting.
- **Choose where the node is kept.** "Before you start Go Max" lists this PC's
  internal drives with their free space and whether each is an SSD or a hard drive,
  and recommends one: an SSD with room to spare. Change it later from "Check this
  computer and drive" while Go Max is off: move the node's data (copied and checked,
  then the old copy is removed) or start fresh on the new drive.
- **Battery, like Lock it Mac.** "Only sync while plugged in" now pauses only while
  the node is catching up, and only after about a minute on battery, so a short
  unplug changes nothing. Up to date, the node keeps running on battery.
- **Go Max is private, and says why.** Your node connects to other Zcash nodes but
  accepts no connections, so this PC is never announced as a Zcash node. "What is
  this?" under the switch explains it, and where to help the network more: Zecky
  Rock it, a full node on an Umbrel at home.
- **Node updated to Zakura 1.8.8** (was 1.8.5): finds other nodes even when the DNS
  seeds fail, and reads stored blocks faster. Your synced node data carries over; no
  new first check.

## Good to know

- **The first check can take days on an older laptop, and downloads about 350 GB.**
  A recent PC with an SSD needs about 14 hours; an older laptop or a hard drive
  several days. Use a connection without a data limit. Your wallet works meanwhile,
  from its server.
- **The node follows the chain up to block 3,643,309** (about 5 December), as before:
  Zakura has not yet released a node that goes further. Lock it says so two weeks
  ahead.
- Help for common problems: `READ-ME-FIRST.txt`, next to the app.

## Disclaimer

Self-custody: nobody can recover lost words, and payments are final. Zecky Lock it
is provided as is, without warranty of any kind; you use it at your own risk. See
`LICENSE-AND-DISCLAIMER.txt` (shown by the installer) and `LICENSE`.
