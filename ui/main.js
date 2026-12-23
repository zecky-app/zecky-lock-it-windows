// Zecky Lock it: the window. It draws and asks; it never holds a key.
// The 24 words pass through here once, to be written down (or typed in for a
// restore), and a passphrase on its way to the Rust side. Fields are cleared
// as soon as they are sent. The lock's words stay on the Rust side.

"use strict";

const invoke = window.__TAURI__.core.invoke;
const listen = window.__TAURI__.event ? window.__TAURI__.event.listen : null;

const KEY_NAMES = { device_hello: "This PC", security_key: "Security key", passphrase: "Passphrase", code: "Zecky code" };
const MIN_PASSPHRASE = 12;
/// "Really open the lock?" waits this long by default, as Lock it Mac.
let OPEN_WAIT = 10;
const NU7_HEIGHT = 3_543_405;
const NU8_HEIGHT = 3_685_000;

const $ = (id) => document.getElementById(id);

function say(element, text, calm = false) {
  element.textContent = text;
  element.classList.toggle("calm", calm);
}

function describe(problem) {
  if (problem && typeof problem === "object" && "message" in problem) return problem.cancelled ? "" : problem.message;
  return String(problem);
}

// ---------- Amounts, the Mac's way (Amount.swift) ----------

const prefs = {
  get unit() { return localStorageGet("amount.unit") === "zats" ? "zats" : "ZEC"; },
  set unit(v) { localStorageSet("amount.unit", v); },
  get hidden() { return localStorageGet("amount.hidden") === "1"; },
  set hidden(v) { localStorageSet("amount.hidden", v ? "1" : "0"); },
};

function localStorageGet(key) { try { return localStorage.getItem(key); } catch { return null; } }
function localStorageSet(key, value) { try { localStorage.setItem(key, value); } catch { /* not kept */ } }

const HIDDEN = "••••••";

// ---------- Appearance and value (Theme.swift, PriceFeed.swift) ----------

const themeMedia = window.matchMedia("(prefers-color-scheme: light)");
function themeChoice() { return localStorageGet("theme.mode") || "dark"; }
function applyTheme() {
  const choice = themeChoice();
  const light = choice === "light" || (choice === "auto" && themeMedia.matches);
  document.documentElement.dataset.theme = light ? "light" : "dark";
  const gold = light ? [169, 121, 43] : [212, 166, 87];
  const medallion = document.getElementById("medallion");
  if (medallion && typeof Lockart !== "undefined") Lockart.drawMedallion(medallion, gold);
}
themeMedia.addEventListener("change", applyTheme);

function currency() { return localStorageGet("value.currency") || "none"; }
// The price (docs/PRICE.md, as Lock it Mac build 17): two sources that
// agree, about every 15 minutes with a random spread; the last accepted price
// stays, with its age once older than an hour. No error texts.
let price = null;
let priceTimer = null;
async function fetchPrice() {
  const c = currency();
  if (c === "none") return;
  try {
    const got = await invoke("price_get", { currency: c });
    if (got) price = got;
  } catch { /* keep the last price */ }
  if (typeof overview !== "undefined" && overview) renderHome();
  if (typeof renderPriceSources === "function") renderPriceSources();
  clearTimeout(priceTimer);
  priceTimer = setTimeout(fetchPrice, (13 + Math.random() * 4) * 60 * 1000);
}
async function restartPrice() {
  clearTimeout(priceTimer);
  if (currency() === "none") return;
  try { price = (await invoke("price_last")) || price; } catch { /* none yet */ }
  if (typeof overview !== "undefined" && overview) renderHome();
  fetchPrice();
}
/// "From CoinPaprika and Coinbase, over Tor, 10:42" in Settings › Display.
function renderPriceSources() {
  const line = $("price-sources");
  if (!line) return;
  const on = currency() !== "none" && price && price.sources && price.sources.length === 2;
  line.hidden = !on;
  if (!on) return;
  const time = new Date(price.at * 1000).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  line.textContent = `From ${price.sources[0]} and ${price.sources[1]}${price.over_tor ? ", over Tor" : ""}, ${time}.`;
}
/// "≈ $34.12", "≈ €31.50", "≈ 0.00031200 BTC" (with "· 3 h ago" once older
/// than an hour), or null when off or before the first accepted price.
function valueOf(zats) {
  const c = currency();
  const rate = price && price.rates && price.rates[c];
  if (c === "none" || !rate) return null;
  const amount = (zats / 1e8) * rate;
  const age = price.age ? ` · ${price.age}` : "";
  if (c === "btc") return `≈ ${amount.toLocaleString("en-US", { minimumFractionDigits: 8, maximumFractionDigits: 8 })} BTC${age}`;
  const symbol = c === "usd" ? "$" : "€";
  if (amount > 0 && amount < 0.01) return `≈ <${symbol}0.01${age}`;
  return `≈ ${symbol}${amount.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}${age}`;
}

function group(digits) { return digits.replace(/\B(?=(\d{3})+(?!\d))/g, ","); }

/// "1,234.567", or "<0.001" for a tiny non-zero amount.
function zecNumber(zats) {
  const sign = zats < 0 ? "-" : "";
  const abs = Math.abs(zats);
  const thousandths = Math.floor(abs / 100_000);
  if (thousandths === 0 && abs > 0) return "<0.001";
  return sign + group(String(Math.floor(thousandths / 1000))) + "." + String(thousandths % 1000).padStart(3, "0");
}

function number(zats, unit = prefs.unit) {
  return unit === "ZEC" ? zecNumber(zats) : (zats < 0 ? "-" : "") + group(String(Math.abs(zats)));
}

function amountText(zats, unit = prefs.unit) { return `${number(zats, unit)} ${unit}`; }

/// Every digit, for a payment's details: at least three decimals.
function exact(zats) {
  const abs = Math.abs(zats);
  let fraction = String(abs % 1e8).padStart(8, "0");
  while (fraction.length > 3 && fraction.endsWith("0")) fraction = fraction.slice(0, -1);
  return (zats < 0 ? "-" : "") + group(String(Math.floor(abs / 1e8))) + "." + fraction + " ZEC";
}

const numbers = new Intl.NumberFormat("en-US");

// ---------- Getting started ----------

const onboarding = document.querySelector(".onboarding");
const views = {
  loading: $("view-loading"), welcome: $("view-welcome"), words: $("view-words"),
  check: $("view-check"), restore: $("view-restore"), setup: $("view-setup"), terms: $("view-terms"),
};

let busy = false;

function showView(name) {
  onboarding.hidden = name === "home";
  $("view-home").hidden = name !== "home";
  $("eye").hidden = name !== "home";
  for (const [key, element] of Object.entries(views)) element.hidden = key !== name;
  if (name === "home") startHome();
  else stopHome();
  onboarding.scrollTo(0, 0);
  guardCapture();
}

/// Words or a viewing key on screen: the window stays out of screenshots,
/// recordings and screen sharing (as Lock it Mac). Rust hides it before it
/// hands a secret over; this lets go once nothing secret shows (audit LW-02).
function secretOnScreen() {
  const onboardingSecret = !onboarding.hidden && (!views.words.hidden || !views.check.hidden || !views.restore.hidden);
  const ringWords = !$("sheet-layer").hidden && !$("sheet-words").hidden;
  const viewKey = !$("viewkey-text").hidden || !$("biz-viewkey-text").hidden;
  return onboardingSecret || !$("phrase-shown").hidden || ringWords || viewKey;
}

function guardCapture() {
  invoke("window_hide_from_capture", { hidden: secretOnScreen() }).catch(() => {});
}

Lockart.padlock(document.querySelector('[data-padlock="small"]'), { size: 150 });
Lockart.padlock(document.querySelector('[data-padlock="terms"]'), { size: 64 });

let words = [];
let madeIn = null;

function listWords() {
  const list = $("words-list");
  list.textContent = "";
  for (const word of words) {
    const item = document.createElement("li");
    item.textContent = word;
    list.append(item);
  }
}

$("welcome-create").addEventListener("click", async () => {
  try {
    words = await invoke("wallet_new_words");
    madeIn = null;
    listWords();
    showView("words");
  } catch (problem) {
    alert(describe(problem));
  }
});

function forgetWords() {
  words = [];
  $("words-list").textContent = "";
  $("check-form").textContent = "";
  $("restore-words").value = "";
  invoke("wallet_forget_words");
}

$("words-back").addEventListener("click", () => { forgetWords(); leaveOnboarding(); });

$("words-done").addEventListener("click", () => {
  const positions = new Set();
  while (positions.size < 3) positions.add(Math.floor(Math.random() * 24));
  const form = $("check-form");
  form.textContent = "";
  for (const position of [...positions].sort((a, b) => a - b)) {
    const label = document.createElement("label");
    label.className = "field";
    const span = document.createElement("span");
    span.textContent = `Word ${position + 1}`;
    const input = document.createElement("input");
    input.className = "input";
    input.spellcheck = false;
    input.autocomplete = "off";
    input.dataset.position = position;
    label.append(span, input);
    form.append(label);
  }
  $("words-list").textContent = "";
  say($("check-message"), "");
  showView("check");
  form.querySelector("input").focus();
});

$("check-back").addEventListener("click", () => { listWords(); showView("words"); });

$("check-submit").addEventListener("click", () => {
  const inputs = [...$("check-form").querySelectorAll("input")];
  if (!inputs.every((input) => input.value.trim().toLowerCase() === words[Number(input.dataset.position)])) {
    say($("check-message"), "Not quite. Look at your paper again.");
    return;
  }
  for (const input of inputs) input.value = "";
  words = [];
  if (adding) finishAdding();
  else openSetup();
});

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
(function fillDates() {
  const month = $("restore-month");
  MONTHS.forEach((name, index) => month.append(new Option(name, index + 1)));
  const year = $("restore-year");
  const now = new Date();
  for (let y = now.getFullYear(); y >= 2018; y -= 1) year.append(new Option(String(y), y));
  month.value = String(now.getMonth() + 1);
})();

$("welcome-restore").addEventListener("click", () => {
  $("restore-words").value = "";
  $("restore-block").value = "";
  say($("restore-message"), "");
  showView("restore");
  $("restore-words").focus();
});
$("restore-back").addEventListener("click", () => { forgetWords(); leaveOnboarding(); });
/// The typed birthday block: null when empty; throws when it is not a block.
function restoreBlock() {
  const text = $("restore-block").value.replace(/[\s,.']/g, "");
  if (!text) return null;
  const block = Number(text);
  if (!/^\d+$/.test(text) || block < 419200 || block > 99999999) {
    throw new Error("The birthday block is a number from 419,200 up. Leave it empty if you are not sure.");
  }
  return block;
}

$("restore-submit").addEventListener("click", async () => {
  try {
    restoreBlock();
    await invoke("wallet_use_words", { words: $("restore-words").value });
    $("restore-words").value = "";
    madeIn = { year: Number($("restore-year").value), month: Number($("restore-month").value), block: restoreBlock() };
    if (adding) finishAdding();
    else openSetup();
  } catch (problem) {
    say($("restore-message"), describe(problem));
  }
});

const setupForm = $("setup-form");
const setupSubmit = $("setup-submit");
const setupMessage = $("setup-message");
const newPassphrase = $("new-passphrase");
const newPassphraseAgain = $("new-passphrase-again");

function chosenKinds() {
  return [...setupForm.querySelectorAll('input[name="kind"]:checked')].map((box) => box.value);
}

function refreshSetup() {
  const kinds = chosenKinds();
  $("setup-passphrase").hidden = !kinds.includes("passphrase");
  // A security key checks that it is you but gives no secret (as on Lock it
  // Mac): a lock also needs Windows Hello or a passphrase.
  const onlyCheck = kinds.length > 0 && kinds.every((kind) => kind === "security_key");
  setupSubmit.disabled = busy || kinds.length === 0 || onlyCheck;
  setupSubmit.title = onlyCheck ? "Add Windows Hello or a passphrase too" : "";
}

async function openSetup() {
  setupForm.reset();
  say(setupMessage, "");
  const available = await invoke("availability");
  const reasons = { device_hello: "Needs Windows Hello set up on this PC", security_key: "Needs Windows 10 version 1903 or later" };
  for (const row of setupForm.querySelectorAll(".key")) {
    const kind = row.dataset.kind;
    row.querySelector("input").disabled = !available[kind];
    if (!available[kind]) row.querySelector("[data-note]").textContent = reasons[kind] || "Not available here";
  }
  refreshSetup();
  showView("setup");
}

setupForm.addEventListener("change", refreshSetup);
$("setup-back").addEventListener("click", () => { forgetWords(); showView("welcome"); });

setupForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (busy) return;
  const kinds = chosenKinds();
  let passphrase = null;
  if (kinds.includes("passphrase")) {
    if ([...newPassphrase.value].length < MIN_PASSPHRASE) return say(setupMessage, `The passphrase needs at least ${MIN_PASSPHRASE} characters.`);
    if (newPassphrase.value !== newPassphraseAgain.value) return say(setupMessage, "The two passphrases are not the same.");
    passphrase = newPassphrase.value;
  }
  const keys = kinds.map((kind) => ({ kind, label: KEY_NAMES[kind], passphrase: kind === "passphrase" ? passphrase : null }));
  busy = true;
  refreshSetup();
  say(setupMessage, "Asking the network where to start, then each key in turn. Follow the prompts from Windows.", true);
  try {
    await invoke("wallet_create", { keys, madeIn });
    newPassphrase.value = "";
    newPassphraseAgain.value = "";
    madeIn = null;
    say(setupMessage, "");
    showView("home");
  } catch (problem) {
    say(setupMessage, describe(problem) || "Nothing was set up.");
  } finally {
    passphrase = null;
    busy = false;
    refreshSetup();
  }
});

// ---------- Home: the lock ----------

const padlockHost = $("padlock");
Lockart.padlock(padlockHost, { size: 212, plate: "LOCKED" });
applyTheme();
restartPrice();
Lockart.padlock(document.querySelector('[data-padlock="prompt"]'), { size: 62 });
Lockart.padlock(document.querySelector('[data-padlock="timelock"]'), { size: 62 });
Lockart.padlock(document.querySelector('[data-padlock="applock"]'), { size: 150, plate: "LOCKED" });

let overview = null;
let rules = null;
let activity = [];
let homeTimer = null;
let lockOpen = false;
let shownHeight = 0;
let beats = 0;
let beatToken = 0;

function startHome() {
  if (homeTimer) return;
  maybeShowTour();
  refreshHome();
  homeTimer = setInterval(refreshHome, 4000);
}

function stopHome() {
  clearInterval(homeTimer);
  homeTimer = null;
}

async function refreshHome() {
  try {
    overview = await invoke("wallet_overview");
  } catch (problem) {
    $("status-text").textContent = describe(problem);
    return;
  }
  if (!overview.exists) return start();
  activity = await invoke("wallet_activity").catch(() => activity);
  rules = await invoke("lock_rules").catch(() => rules);
  lockOpen = overview.lock_open;
  renderHome();
  if (!$("sheet-sync").hidden) renderSync();
  if (!$("sheet-activity").hidden) renderActivity();
  if (!$("sheet-holding").hidden) renderHolding();
  nextArrival();
}

// ---------- Zcash arrived (as Lock it Mac's ArrivalToast) ----------

const ARRIVAL_SHOWN_MS = 4500;
let arrivalShown = null;

/// Waits while a sheet or a question is open, or Lock it is locked.
function arrivalFree() {
  return layer.hidden && !appLocked && ![...document.querySelectorAll(".scrim")].some((s) => !s.hidden);
}

function arrivalWallet(arrival) {
  return ((overview && overview.wallets) || []).find((w) => w.id === arrival.account) || null;
}

/// The wallet's name in the title: Lock it holds several wallets.
function arrivalTitle(arrival) {
  const w = arrivalWallet(arrival);
  const name = w ? walletName(w) : "your wallet";
  // A watch-only wallet only sees the payment: nothing was locked in here.
  if (w && w.view_only) return "Received · " + name;
  return (arrival.kind === "shielded" ? "Locked in ✓ · " : "Locked in · ") + name;
}

function arrivalDetail(arrival) {
  if (arrival.kind === "shielded") return "Your transparent Zcash is shielded now";
  return prefs.hidden ? "Amount hidden" : amountText(arrival.amount);
}

/// Export CSV… (as Lock it Mac): the selected wallet's payments, with each
/// payment's local offset (summer time included) for its date.
async function exportCsv(buttonId = "export-csv", noteId = "export-note") {
  const button = $(buttonId);
  const note = $(noteId);
  button.disabled = true;
  button.textContent = "Exporting…";
  note.textContent = "";
  try {
    const offsets = {};
    for (const item of activity) if (item.time) offsets[String(item.time)] = -new Date(item.time * 1000).getTimezoneOffset();
    const w = currentWallet();
    const saved = await invoke("wallet_export_csv", { name: w ? walletName(w) : "wallet", offsets, todayOffset: -new Date().getTimezoneOffset() });
    if (saved) {
      const [name, mayMiss] = saved;
      note.textContent = `Saved ${name}` + (mayMiss ? ". Older blocks are still being checked; this file may miss payments." : "");
    }
  } catch (problem) {
    note.textContent = describe(problem);
  } finally {
    button.textContent = "Export CSV…";
    button.disabled = activity.length === 0;
  }
}

$("export-csv").addEventListener("click", () => exportCsv());

/// Shows the next waiting message, one at a time.
async function nextArrival() {
  if (arrivalShown || !arrivalFree()) return;
  let arrival = null;
  try {
    arrival = await invoke("wallet_take_arrival");
  } catch {
    return;
  }
  if (!arrival || arrivalShown) return;
  arrivalShown = arrival;
  const box = $("arrival");
  $("arrival-title").textContent = arrivalTitle(arrival);
  $("arrival-detail").textContent = arrivalDetail(arrival);
  box.setAttribute("aria-label", `${arrivalTitle(arrival)}. ${arrivalDetail(arrival)}`);
  box.title = "Opens Activity";
  box.hidden = false;
  requestAnimationFrame(() => box.classList.add("in"));
  setTimeout(() => { if (arrivalShown === arrival) dismissArrival(); }, ARRIVAL_SHOWN_MS);
}

function dismissArrival() {
  const box = $("arrival");
  box.classList.remove("in");
  setTimeout(() => {
    box.hidden = true;
    arrivalShown = null;
    nextArrival();
  }, 300);
}

/// A click opens Activity for that wallet.
$("arrival").addEventListener("click", async () => {
  const arrival = arrivalShown;
  if (!arrival) return;
  dismissArrival();
  const w = arrivalWallet(arrival);
  const current = currentWallet();
  if (w && (!current || current.id !== w.id)) await chooseWallet(w);
  renderActivity();
  openSheet("activity");
});

/// Days the Zcash has been in the lock; null while unknown (as Lock it Mac).
function heldDays() {
  const b = overview && overview.balance;
  if (!b || b.total <= 0) return null;
  const confirmed = activity.filter((a) => a.height && !a.expired).map((a) => ({ height: a.height, time: a.time || 0, change: a.change }));
  const pendingIn = activity.filter((a) => !a.height && !a.expired && a.change > 0).reduce((s, a) => s + a.change, 0);
  if (!Holding.historyComplete(confirmed, pendingIn, b.total)) return null;
  const since = Holding.since(confirmed);
  return since === null ? null : Holding.days(since);
}

function renderHome() {
  renderKeyRing();
  const b = overview.balance || { total: 0, spendable: 0, pending: 0, chain_tip: 0 };
  const hidden = prefs.hidden;
  $("eye").classList.toggle("on", hidden);
  $("eye").title = hidden ? "Show amounts" : "Hide amounts";

  const text = hidden ? HIDDEN : number(b.total);
  const numberEl = $("balance-number");
  numberEl.textContent = text;
  numberEl.style.fontSize = `${text.length <= 8 ? 60 : text.length <= 11 ? 48 : text.length <= 14 ? 38 : 30}px`;
  $("balance-unit").textContent = prefs.unit;
  $("balance").title = hidden ? "" : `Click to show in ${prefs.unit === "ZEC" ? "zats" : "ZEC"}`;

  const value = hidden ? null : valueOf(b.total);
  $("value-line").hidden = !value;
  $("value-line").textContent = value || "";
  const days = heldDays();
  $("held-line").textContent = b.total > 0 ? (days === null ? "Locked on this PC" : `Locked ${Holding.heldFor(days)} ›`) : "";
  $("held-line").disabled = days === null;
  $("held-line").title = days === null ? "" : "Milestones and highlights";
  // Moves inside the wallet, as on the Mac: only once up to date.
  const upToDate = overview.sync.state === "up_to_date";
  const ironwood = $("move-ironwood");
  const lockin = $("move-lockin");
  // Both moves are signed with this PC's keys: not for a wallet without
  // keys here (they would ask for the keys, then fail).
  const sealed = sealedWallet();
  const keyless = keylessWallet();
  ironwood.hidden = keyless || !(upToDate && b.orchard > 0);
  lockin.hidden = keyless || !(upToDate && b.transparent > 0);
  if (!ironwood.hidden) ironwood.innerHTML = `${hidden ? "Part of your Zcash is in the old Orchard pool" : `${amountText(b.orchard)} in the old Orchard pool`} · <strong>Move it to Ironwood ›</strong>`;
  if (!lockin.hidden) lockin.innerHTML = `${hidden ? "Zcash waiting outside the lock" : `+${amountText(b.transparent)} waiting outside the lock`} · <strong>Lock it in ›</strong>`;
  checkOutside();
  const ring = $("milestone");
  Lockart.milestone(ring, Holding.progress(days ?? 0), days !== null && Holding.reachedToday(days));
  ring.classList.toggle("dim", days === null);
  const engraved = days === null ? 0 : Holding.engraved(days);
  if (engraved !== renderHome.engraved) {
    Lockart.drawEngraved($("engraved"), engraved, days !== null && Holding.engravedToday(days));
    renderHome.engraved = engraved;
  }

  // The lock and its plate.
  Lockart.setOpen(padlockHost, lockOpen);
  Lockart.setPlate(padlockHost, lockOpen ? "OPEN" : "LOCKED");
  padlockHost.title = lockOpen ? "" : "Open the lock";
  $("home-seal-send").hidden = !sealed;
  if (sealed && b.total > 0 && days === null) $("held-line").textContent = "Keys on your signing device";
  padlockHost.title = sealed ? "Send with your signing device" : padlockHost.title;
  // Watch only: nothing on this PC can spend from it.
  if (viewOnlyWallet()) {
    $("held-line").textContent = "Watch only · Lock it can never spend from it";
    padlockHost.title = "Watch only: Lock it can never spend from it";
  }
  $("actions-locked").hidden = lockOpen;
  $("actions-open").hidden = !lockOpen;

  // A calm payment line while one waits for its block.
  const waiting = activity.find((a) => !a.height && !a.expired);
  const line = $("payment-line");
  let lineText = null;
  if (overview.unsent) lineText = hidden ? "Not sent yet" : "A signed payment is not sent yet";
  else if (waiting) {
    const what = waiting.change > 0 ? "Receiving" : "Sending";
    lineText = hidden ? what : `${what} ${waiting.change > 0 ? "+" : "−"}${amountText(Math.abs(waiting.change))}`;
  }
  line.textContent = lineText ? `${lineText} ›` : " ";
  line.classList.toggle("shown", !!lineText);
  line.classList.toggle("attention", !!overview.unsent);
  line.disabled = !lineText;

  // The chain's heartbeat.
  heartbeat(b.chain_tip, overview.sync.state === "up_to_date");
  // The newest blocks are checked, this wallet's own older ones not yet:
  // its balance is not final (as Lock it Mac).
  const pace = overview.pace || {};
  $("older-line").hidden = !(pace.newest_checked && pace.own_checked === false);

  // The status line.
  const sync = overview.sync;
  const dot = $("status-dot");
  const status = $("status-text");
  dot.className = "dot";
  status.classList.remove("attention");
  const behind = b.chain_tip > 0 ? b.chain_tip - b.scanned_height : null;
  const nearly = behind !== null && behind <= 3;
  if (sync.state === "waiting_update") {
    dot.classList.add("gold");
    status.textContent = "Go Max is paused until its update · no new blocks";
    status.title = "Open Go Max";
  } else if (sync.state === "waiting_node") {
    dot.classList.add("gold");
    status.textContent = "Waiting for your node · no new blocks";
    status.title = "Open Go Max";
  } else if (sync.on_break && (sync.state === "up_to_date" || nearly)) {
    dot.classList.add("green");
    status.textContent = "Using a public server until your node update";
    status.title = "Sync details";
  } else if (sync.state === "problem" && !nearly) {
    dot.classList.add("red");
    status.classList.add("attention");
    status.textContent = `Can't reach ${sync.server || "the server"}`;
    status.title = sync.problem || "";
  } else if (sync.state === "up_to_date" || nearly) {
    dot.classList.add("green");
    const older = sync.state === "up_to_date" && sync.older ? " · checking older blocks" : "";
    const fallback = sync.fell_back && sync.server ? ` · ${sync.server} while your node is not ready` : (sync.server ? " · " + sync.server : "");
    status.textContent = `Up to date${older}${fallback}`;
    status.title = "Sync details";
  } else {
    const percent = syncPercent();
    status.textContent = percent === null ? "Connecting…" : `Checking blocks · ${percent.toFixed(1)}%${sync.server ? " · " + sync.server : ""}`;
    status.title = "Sync details";
  }
  renderTimeLockLine();
  refreshCoin();
}

const dateTime = (seconds) => new Date(seconds * 1000).toLocaleString("en-GB", { weekday: "long", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

function renderTimeLockLine() {
  const line = $("timelock-line");
  const notice = $("glass-notice");
  if (!rules) { line.hidden = true; notice.hidden = true; return; }
  notice.hidden = !(rules.broken_notice && rules.last_broken);
  if (!notice.hidden) $("glass-notice-text").textContent = `Glass broken on ${dateTime(rules.last_broken)}. The time lock is off now.`;
  const p = rules.phase;
  line.hidden = !(p.phase === "waiting" || p.phase === "ready");
  line.classList.toggle("ready", p.phase === "ready");
  if (p.phase === "waiting") line.textContent = `◷ The lock can be opened from ${dateTime(p.until)}`;
  if (p.phase === "ready") line.textContent = `◷ The lock can be opened until ${dateTime(p.until)}`;
}

$("glass-seen").addEventListener("click", async () => { await invoke("seen_broken").catch(() => {}); if (rules) rules.broken_notice = false; renderTimeLockLine(); });

// ---------- Time lock: ask, or wait (TimeLockPrompt) ----------

function hoursLabel(h) { return h === 0 ? "Off" : h === 24 ? "24 hours" : h % 24 === 0 ? `${h / 24} days` : `${h} hours`; }

/// A wallet as a small gold capsule. The prompts show the wallet the lock
/// opens for when the lock holds more than one wallet; Receive and Send
/// always name the wallet they work on, under the title (as on Lock it Mac).
function showWalletTag(id, w = payingWallet()) {
  const tag = $(id);
  tag.hidden = !w;
  tag.textContent = "";
  if (!w) return;
  tag.innerHTML = walletIcon(w);
  const name = document.createElement("span");
  name.textContent = walletName(w);
  tag.append(name);
  tag.setAttribute("aria-label", `Wallet: ${walletName(w)}`);
}

function showTimeLock() {
  showWalletTag("tl-wallet");
  const p = rules.phase;
  $("tl-label").textContent = `TIME LOCK · ${hoursLabel(rules.hours).toUpperCase()}`;
  $("tl-asking").hidden = false;
  $("tl-glass").hidden = true;
  $("tl-sentence").value = "";
  say($("tl-message"), "");
  if (p.phase === "waiting") {
    $("tl-title").textContent = "The lock is waiting";
    $("tl-text").textContent = `It can be opened from ${dateTime(p.until)}, for 24 hours. Nothing can leave before then, whoever asks.`;
    $("tl-ask").textContent = "Cancel the request";
  } else {
    const ready = Date.now() / 1000 + rules.hours * 3600;
    $("tl-title").textContent = "Ask to open the lock";
    $("tl-text").textContent = `Your time lock asks for ${hoursLabel(rules.hours)} first. Start the wait now, and the lock can be opened from ${dateTime(ready)} (once the matching Zcash blocks are there too), for 24 hours. Nobody legitimate will ever rush you.`;
    $("tl-ask").textContent = "Start the wait";
  }
  $("timelock-prompt").hidden = false;
  $("tl-keep").focus();
}

function hideTimeLock() { $("timelock-prompt").hidden = true; $("tl-sentence").value = ""; }

$("tl-keep").addEventListener("click", hideTimeLock);
$("tl-glass-keep").addEventListener("click", hideTimeLock);
$("tl-ask").addEventListener("click", async () => {
  const waiting = rules.phase.phase === "waiting";
  await invoke(waiting ? "time_lock_cancel_request" : "time_lock_request").catch(() => {});
  rules = await invoke("lock_rules").catch(() => rules);
  hideTimeLock();
  renderHome();
});
$("tl-break").addEventListener("click", () => { $("tl-asking").hidden = true; $("tl-glass").hidden = false; $("tl-sentence").focus(); });
$("tl-sentence").addEventListener("input", () => {
  const ok = $("tl-sentence").value.trim().replace(/[.!]+$/, "").toLowerCase() === "i am breaking the glass myself";
  $("tl-glass-go").disabled = !ok;
});
$("tl-glass-go").addEventListener("click", async () => {
  const sentence = $("tl-sentence").value;
  hideTimeLock();
  try {
    const typed = await askKeys("Break the glass", "Your keys, then the lock opens straight away and the time lock turns off.", { danger: true, action: "Break the glass" });
    await invoke("break_glass", { sentence, typed: typedOnly(typed) });
    lockOpen = true;
    rules = await invoke("lock_rules").catch(() => rules);
    renderHome();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") $("open-note").textContent = describe(problem) || "Not confirmed, so the lock stayed closed.";
  }
});

// ---------- Lock it is locked: asked when it opens, and after 5 minutes away ----------

let appLocked = false;
let lastActive = Date.now();
let lastTick = Date.now();
const AWAY = 5 * 60 * 1000;

function showAppLocked() {
  appLocked = true;
  // Locking puts the wallets kept out of sight away again (as on the Mac).
  if (showHidden) { showHidden = false; leaveIfOutOfSight(); renderKeyRing(); }
  if (lockOpen) closeLock();
  closeSheet();
  keepLocked();
  hideTimeLock();
  $("confirm").hidden = true;
  const hello = rules && rules.start_with_hello;
  $("app-locked-passphrase-field").hidden = hello || !needsPassphrase();
  $("app-locked-code-field").hidden = hello || !needsCode();
  $("app-locked-lead").textContent = hello ? "Windows Hello opens it: face, fingerprint or PIN." : "Your keys open it.";
  say($("app-locked-message"), "");
  $("eye").hidden = true;
  $("app-locked").hidden = false;
  $("app-unlock").focus();
}

$("app-unlock").addEventListener("click", async () => {
  const typed = { passphrase: $("app-locked-passphrase").value || null, code: $("app-locked-code").value || null };
  $("app-locked-passphrase").value = "";
  $("app-locked-code").value = "";
  $("app-unlock").disabled = true;
  say($("app-locked-message"), "Follow the prompt from Windows.", true);
  try {
    await invoke("app_unlock", { typed });
    appLocked = false;
    lastActive = Date.now();
    $("app-locked").hidden = true;
    $("eye").hidden = false;
    refreshHome();
    maybeShowTour();
  } catch (problem) {
    say($("app-locked-message"), describe(problem) || "Not confirmed, so Lock it stayed locked.");
  } finally {
    $("app-unlock").disabled = false;
  }
});

for (const type of ["mousemove", "mousedown", "keydown", "wheel"]) document.addEventListener(type, () => { lastActive = Date.now(); }, { passive: true });

setInterval(() => {
  const now = Date.now();
  const slept = now - lastTick > 2 * 60 * 1000;
  lastTick = now;
  // No mouse or keyboard for 2 minutes: an open lock closes, also on the
  // Send screen (as Lock it Mac).
  if (lockOpen && !sending && (slept || now - lastActive > 2 * 60 * 1000)) closeLock();
  if (appLocked || sending || !overview || !overview.exists || !(rules && rules.ask_on_start)) return;
  if (slept || now - lastActive > AWAY) showAppLocked();
}, 15000);

function blocksStillToCheck(n) {
  return `${numbers.format(n)} ${n === 1 ? "block" : "blocks"} still to check`;
}

/// Older blocks still to check below this wallet's start (for another
/// wallet, just added): where they start and the share done, as Lock it
/// Mac's SyncMath.older. The start is the lowest seen, so the share grows
/// as they are checked. null when there are none.
const olderLowest = new Map();
function olderBlocks(toScan, birthday) {
  const below = toScan.map(([a, e]) => [a, Math.min(e, birthday)]).filter(([a, e]) => a < e);
  if (!below.length || !birthday) return null;
  const lowest = Math.min(...below.map(([a]) => a));
  olderLowest.set(birthday, Math.min(olderLowest.get(birthday) ?? lowest, lowest));
  const start = olderLowest.get(birthday);
  if (birthday <= start) return null;
  const open = below.reduce((sum, [a, e]) => sum + (e - a), 0);
  return { start, share: Math.max(0, Math.min(1, 1 - open / (birthday - start))) };
}

/// Where the shared scan starts: the earliest start of all wallets here
/// (one scan checks them all). The selected wallet's own birthday if the
/// app is older than this field.
function scanFrom(b) {
  return (b && (b.scan_from || b.birthday)) || 0;
}

/// How much of [scan start, tip) is checked, as the Mac's sync ring.
function checkedShare() {
  const b = overview && overview.balance;
  const from = scanFrom(b);
  if (!b || !b.chain_tip || !from) return null;
  const span = b.chain_tip - from;
  if (span <= 0) return 1;
  const parts = b.to_scan.map(([a, e]) => [Math.max(a, from), Math.min(e, b.chain_tip)]).filter(([a, e]) => e > a).sort((x, y) => x[0] - y[0]);
  let open = 0;
  let reach = from;
  for (const [a, e] of parts) {
    const start = Math.max(a, reach);
    if (e > start) open += e - start;
    reach = Math.max(reach, e);
  }
  return Math.max(0, Math.min(1, (span - open) / span));
}

function syncPercent() {
  const share = checkedShare();
  if (share === null) return null;
  if (overview.sync.state === "up_to_date" && !overview.sync.older) return 100;
  return Math.min(99.9, Math.floor(share * 1000) / 10);
}

function heartbeat(height, active) {
  if (!active || height <= 0 || height === shownHeight) {
    if (height > 0 && !shownHeight) shownHeight = height;
    return;
  }
  shownHeight = height;
  const token = ++beatToken;
  beats += 1;
  const arm = $("beat-arm");
  const label = $("beat-label");
  label.textContent = `BLOCK ${numbers.format(height)}`;
  label.classList.add("on");
  arm.style.transform = `rotate(${beats * 360 - 27}deg)`;
  arm.classList.add("lit");
  setTimeout(() => { if (token === beatToken) arm.classList.remove("lit"); }, 2300);
  setTimeout(() => { if (token === beatToken) label.classList.remove("on"); }, 4500);
}

$("eye").addEventListener("click", () => { prefs.hidden = !prefs.hidden; renderHome(); });
$("balance").addEventListener("click", () => {
  if (prefs.hidden) return;
  prefs.unit = prefs.unit === "ZEC" ? "zats" : "ZEC";
  renderHome();
});

// ---------- Really open the lock? (OpenLockPrompt) ----------

let countdown = 0;
let countdownTimer = null;

function needsPassphrase() { return overview && overview.keys.some((key) => key.kind === "passphrase"); }
function needsCode() { return overview && overview.keys.some((key) => key.kind === "code"); }

async function openWithoutPause() {
  try {
    const typed = needsPassphrase() || needsCode() ? await askKeys("Open the lock", "Your keys open the lock.", { action: "Open the lock" }) : {};
    await invoke("wallet_open_lock", { typed });
    lockOpen = true;
    renderHome();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") $("open-note").textContent = describe(problem) || "Not confirmed, so the lock stayed closed.";
  }
}

function askToOpen() {
  if (lockOpen || !overview) return;
  if (viewOnlyWallet()) return;
  if (sealedWallet()) return openSeal("send");
  if (rules && (rules.phase.phase === "not_asked" || rules.phase.phase === "waiting")) return showTimeLock();
  OPEN_WAIT = overview.settings ? overview.settings.wait : 10;
  showWalletTag("prompt-wallet");
  if (OPEN_WAIT === 0) return openWithoutPause();
  const days = heldDays();
  const held = days === null ? "" : days < 1 ? "This Zcash was locked today. " : `This Zcash has been locked ${Holding.heldFor(days)}. `;
  $("prompt-intro").textContent = held + "Nobody legitimate will ever rush you, ask for your 24 words, or tell you to move your Zcash to keep it safe.";
  $("prompt-agree").checked = false;
  $("prompt-passphrase").value = "";
  $("prompt-code").value = "";
  $("prompt-passphrase-field").hidden = !needsPassphrase();
  $("prompt-code-field").hidden = !needsCode();
  say($("prompt-message"), "");
  countdown = OPEN_WAIT;
  $("open-prompt").hidden = false;
  tickPrompt();
  clearInterval(countdownTimer);
  countdownTimer = setInterval(() => { if (countdown > 0) countdown -= 1; tickPrompt(); }, 1000);
  $("prompt-keep").focus();
}

function tickPrompt() {
  $("prompt-fill").setAttribute("stroke-dasharray", `${((OPEN_WAIT - countdown) / OPEN_WAIT) * 100} 100`);
  $("prompt-count").textContent = countdown > 0 ? String(countdown) : "";
  const ready = countdown === 0 && $("prompt-agree").checked && !busy;
  const open = $("prompt-open");
  open.textContent = busy ? "Opening…" : countdown > 0 ? `Open in ${countdown} s` : "Open the lock";
  open.disabled = !ready;
}

function keepLocked() {
  clearInterval(countdownTimer);
  $("prompt-passphrase").value = "";
  $("prompt-code").value = "";
  $("open-prompt").hidden = true;
}

$("prompt-agree").addEventListener("change", tickPrompt);
$("prompt-keep").addEventListener("click", keepLocked);
$("prompt-open").addEventListener("click", async () => {
  if (busy || countdown > 0 || !$("prompt-agree").checked) return;
  const typed = { passphrase: needsPassphrase() ? $("prompt-passphrase").value : null, code: needsCode() ? $("prompt-code").value : null };
  $("prompt-passphrase").value = "";
  $("prompt-code").value = "";
  busy = true;
  tickPrompt();
  say($("prompt-message"), "Follow the prompts from Windows.", true);
  try {
    await invoke("wallet_open_lock", { typed });
    lockOpen = true;
    keepLocked();
    $("open-note").textContent = "";
    renderHome();
  } catch (problem) {
    say($("prompt-message"), describe(problem) || "Not confirmed, so the lock stayed closed.", !describe(problem));
  } finally {
    busy = false;
    tickPrompt();
  }
});

padlockHost.addEventListener("click", askToOpen);

async function closeLock() {
  await invoke("wallet_close_lock");
  lockOpen = false;
  if (overview) renderHome();
}

$("home-close").addEventListener("click", closeLock);

// Hidden or minimised: the open lock closes, as on the Mac.
document.addEventListener("visibilitychange", () => {
  if (document.hidden && lockOpen && !sending) closeLock();
});

// Lock it closed the lock by itself: 2 minutes open, or 10 on the Send
// screen (see wallet.rs, close_by_itself).
if (listen) listen("lock-closed", () => {
  if (!lockOpen) return;
  lockOpen = false;
  if (!$("sheet-send").hidden && !sending) closeSheet();
  if (overview) renderHome();
});

// ---------- Wallets: the key ring (as Lock it Mac) ----------

/// The wallet being added (its name) while the words are shown or typed.
let adding = null;
const viewTitles = {
  words: views.words.querySelector(".title").textContent,
  restore: views.restore.querySelector(".title").textContent,
};

function walletName(w) {
  return w.main && w.name === "Lock it" ? "This PC" : w.name;
}

function currentWallet() {
  const list = (overview && overview.wallets) || [];
  const id = overview && overview.settings && overview.settings.current;
  return list.find((w) => (id ? w.id === id : w.main)) || list[0] || null;
}

const keyOf = (w) => (w.main ? "main" : w.id);
let showHidden = false;

function ringLayout() {
  const s = (overview && overview.settings) || {};
  return { order: s.order || [], hidden: s.hidden || [] };
}

/// The wallets in the owner's order: This PC first unless moved.
function orderedWallets() {
  const list = (overview && overview.wallets) || [];
  const { order } = ringLayout();
  const rank = (w) => {
    const i = order.indexOf(keyOf(w));
    return i === -1 ? (w.main ? -1 : 1000 + list.indexOf(w)) : i;
  };
  return [...list].sort((a, b) => rank(a) - rank(b));
}

function shownWallets() {
  const { hidden } = ringLayout();
  return orderedWallets().filter((w) => showHidden || w.main || !hidden.includes(w.id));
}

const LOCK_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 10V8a5 5 0 0 1 10 0v2h1a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1zm2 0h6V8a3 3 0 0 0-6 0z"/></svg>';
const EYE_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5c5 0 9 4.5 10 7-1 2.5-5 7-10 7S3 14.5 2 12c1-2.5 5-7 10-7zm0 3.2a3.8 3.8 0 1 0 0 7.6 3.8 3.8 0 0 0 0-7.6zm0 2a1.8 1.8 0 1 1 0 3.6 1.8 1.8 0 0 1 0-3.6z"/></svg>';

/// A wallet's icon: an eye for watch only, an envelope for a signing
/// device's, a lock for one with its words here (as Lock it Mac).
function walletIcon(w) {
  return w.view_only ? EYE_ICON : w.watch_only ? ENVELOPE_ICON : LOCK_ICON;
}

const ENVELOPE_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 5h18a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zm9 7.2L4.5 7v.2l7.5 5.2 7.5-5.2V7z"/></svg>';

function renderKeyRing() {
  const ring = $("key-ring");
  ring.textContent = "";
  const current = currentWallet();
  const { hidden } = ringLayout();
  for (const w of shownWallets()) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "ring-chip";
    chip.classList.toggle("on", Boolean(current && current.id === w.id));
    chip.classList.toggle("out", hidden.includes(w.id));
    chip.disabled = lockOpen;
    chip.title = lockOpen ? "Close the lock to switch wallets"
      : w.view_only ? "Watch only: Lock it can never spend from it"
      : w.watch_only ? "Signed on your signing device (Cupcake or Keystone)" : "";
    chip.innerHTML = walletIcon(w);
    const label = document.createElement("span");
    label.textContent = walletName(w);
    chip.append(label);
    chip.addEventListener("click", () => chooseWallet(w));
    chip.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      if (!lockOpen) openRingMenu(event, w);
    });
    ring.append(chip);
  }
  if (orderedWallets().some((w) => !w.main && hidden.includes(w.id))) {
    const star = document.createElement("button");
    star.type = "button";
    star.className = "ring-round";
    star.textContent = showHidden ? "★" : "☆";
    star.title = showHidden ? "Put them out of sight again" : "Show the wallets kept out of sight";
    star.disabled = lockOpen;
    star.addEventListener("click", () => { showHidden = !showHidden; leaveIfOutOfSight(); renderKeyRing(); });
    ring.append(star);
  }
  const plus = document.createElement("button");
  plus.type = "button";
  plus.className = "ring-round plus";
  plus.textContent = "+";
  plus.title = "Add a wallet to the key ring";
  plus.disabled = lockOpen;
  plus.addEventListener("click", (event) => openPlusMenu(event));
  ring.append(plus);
}

function leaveIfOutOfSight() {
  const w = currentWallet();
  if (!showHidden && w && !w.main && ringLayout().hidden.includes(w.id)) chooseWallet(orderedWallets().find((x) => x.main));
}

async function chooseWallet(w) {
  if (!w || lockOpen) return;
  try {
    await invoke("keyring_select", { id: w.main ? null : w.id });
    activity = [];
    await refreshHome();
  } catch (problem) {
    alert(describe(problem));
  }
}

// The small menus: right-click on a chip, and "+".
const ringMenu = $("ring-menu");

function showMenu(event, items) {
  ringMenu.textContent = "";
  for (const item of items) {
    if (item === "-") { ringMenu.append(document.createElement("hr")); continue; }
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = item.label;
    if (item.danger) button.className = "danger-text";
    button.disabled = Boolean(item.disabled);
    button.addEventListener("click", () => { closeRingMenu(); item.run(); });
    ringMenu.append(button);
  }
  ringMenu.hidden = false;
  const rect = ringMenu.getBoundingClientRect();
  ringMenu.style.left = `${Math.min(event.clientX, window.innerWidth - rect.width - 8)}px`;
  ringMenu.style.top = `${Math.min(event.clientY + 4, window.innerHeight - rect.height - 8)}px`;
  setTimeout(() => document.addEventListener("click", closeRingMenu, { once: true }), 0);
}

function closeRingMenu() { ringMenu.hidden = true; }
document.addEventListener("keydown", (event) => { if (event.key === "Escape") closeRingMenu(); });

function openPlusMenu(event) {
  showMenu(event, [
    { label: "Pair a signing device (Cupcake or Keystone) · experimental", run: () => openSeal("pair") },
    { label: "Watch a wallet", run: () => openWatch() },
    "-",
    { label: "New wallet on this PC", run: () => openAdd("new") },
    { label: "Restore a wallet with 24 words", run: () => openAdd("restore") },
  ]);
}

function openRingMenu(event, w) {
  const shown = shownWallets();
  const index = shown.indexOf(w);
  const items = [{ label: "Rename…", run: () => openRename(w) }];
  if (!w.main && !w.watch_only && !w.view_only) items.push({ label: "Show its words…", run: () => showItsWords(w) });
  items.push("-",
    { label: "Move left", disabled: index <= 0, run: () => moveWallet(w, -1) },
    { label: "Move right", disabled: index >= shown.length - 1, run: () => moveWallet(w, 1) });
  if (!w.main) {
    const out = ringLayout().hidden.includes(w.id);
    items.push({ label: out ? "Keep in sight" : "Keep out of sight", run: () => hideWallet(w, !out) });
  }
  items.push("-", w.watch_only
    ? { label: "Remove from Lock it…", danger: true, run: () => removeWallet(w) }
    : { label: "Erase this wallet…", danger: true, run: () => (w.main ? eraseMain(w) : removeWallet(w)) });
  showMenu(event, items);
}

async function saveLayout(order, hidden) {
  try {
    await invoke("keyring_layout", { order, hidden });
    overview.settings.order = order;
    overview.settings.hidden = hidden;
    renderKeyRing();
  } catch (problem) {
    alert(describe(problem));
  }
}

function moveWallet(w, step) {
  const all = orderedWallets().map(keyOf);
  const shown = shownWallets().map(keyOf);
  const at = shown.indexOf(keyOf(w));
  const neighbour = shown[at + step];
  if (neighbour === undefined) return;
  const from = all.indexOf(keyOf(w));
  const to = all.indexOf(neighbour);
  all.splice(from, 1);
  all.splice(to, 0, keyOf(w));
  saveLayout(all, ringLayout().hidden);
}

function hideWallet(w, out) {
  const hidden = ringLayout().hidden.filter((id) => id !== w.id);
  if (out) hidden.push(w.id);
  saveLayout(orderedWallets().map(keyOf), hidden).then(leaveIfOutOfSight);
}

// Adding and renaming share a small sheet.
let walletSheet = null;

function openAdd(mode) {
  walletSheet = { mode };
  $("wallet-sheet-title").textContent = mode === "new" ? "New wallet on this PC" : "Restore a wallet";
  $("wallet-sheet-sub").textContent = mode === "new"
    ? "It sits behind the same lock and the same keys, with its own 24 words. Write those down too."
    : "Type its 24 words next. It goes behind the same lock and the same keys.";
  $("wallet-name").value = "";
  $("wallet-go").textContent = "Continue";
  say($("wallet-message"), "");
  openSheet("wallets");
  $("wallet-name").focus();
}

function openRename(w) {
  walletSheet = { mode: "rename", wallet: w };
  $("wallet-sheet-title").textContent = "Rename wallet";
  $("wallet-sheet-sub").textContent = "The name is only shown on this PC.";
  $("wallet-name").value = walletName(w);
  $("wallet-go").textContent = "Rename";
  say($("wallet-message"), "");
  openSheet("wallets");
  $("wallet-name").select();
}

$("wallet-name").addEventListener("keydown", (event) => { if (event.key === "Enter") $("wallet-go").click(); });

$("wallet-go").addEventListener("click", async () => {
  const name = $("wallet-name").value.trim();
  if (!name) return say($("wallet-message"), "Give the wallet a name first.");
  const sheet = walletSheet || { mode: "new" };
  try {
    if (sheet.mode === "rename") {
      await invoke("keyring_rename", { id: sheet.wallet.main ? null : sheet.wallet.id, name });
      closeSheet();
      return refreshHome();
    }
    adding = name;
    if (sheet.mode === "new") {
      words = await invoke("wallet_new_words");
      madeIn = null;
      views.words.querySelector(".title").textContent = `Words for ${name}`;
      listWords();
      closeSheet();
      showView("words");
    } else {
      views.restore.querySelector(".title").textContent = `Restore ${name}`;
      $("restore-words").value = "";
      $("restore-block").value = "";
      say($("restore-message"), "");
      closeSheet();
      showView("restore");
      $("restore-words").focus();
    }
  } catch (problem) {
    say($("wallet-message"), describe(problem));
  }
});

let ringWordsTimer = null;
async function showItsWords(w) {
  try {
    const typed = await askKeys("Confirm it's you", `${walletName(w)}'s 24 words are that wallet. Make sure nobody can see your screen.`, { action: "Show the words" });
    const list = await invoke("wallet_show_words", { typed: typedOnly(typed), id: w.id });
    const birthday = list.pop();
    const ol = $("ring-words");
    ol.textContent = "";
    for (const word of list) {
      const li = document.createElement("li");
      li.textContent = word;
      ol.append(li);
    }
    $("words-sheet-title").textContent = `${walletName(w)}: its words`;
    $("ring-birthday").textContent = Number(birthday) ? `Birthday block ${numbers.format(Number(birthday))}: with the words, it tells any Zcash wallet where to start looking.` : "";
    openSheet("words");
    clearTimeout(ringWordsTimer);
    ringWordsTimer = setTimeout(() => { $("ring-words").textContent = ""; if (!$("sheet-words").hidden) closeSheet(); }, 120000);
  } catch (problem) {
    const text = describe(problem);
    if (text && text !== "cancelled") alert(text);
  }
}

async function removeWallet(w) {
  try {
    if (w.watch_only || w.view_only) {
      const why = w.view_only
        ? "Only its viewing key is removed from this PC. Nothing is spent or moved; you can add it again at any time."
        : "Its keys and Zcash stay on your signing device: you can pair it again at any time.";
      const ok = await askKeys(`Remove ${walletName(w)} from Lock it?`, `${why} Your keys are asked first.`, { danger: true, action: "Remove" });
      await invoke("keyring_remove", { id: w.id, typed: typedOnly(ok) });
    } else {
      const typed = await askKeys(`Erase ${walletName(w)}?`, "Its words leave this PC. Make sure you have them on paper: without them, its Zcash cannot be taken out anywhere.", { danger: true, action: "Erase" });
      await invoke("keyring_remove", { id: w.id, typed: typedOnly(typed) });
    }
    activity = [];
    await refreshHome();
  } catch (problem) {
    const text = describe(problem);
    if (text && text !== "cancelled") alert(text);
  }
}

async function eraseMain(w) {
  const next = orderedWallets().find((x) => !x.main && !x.watch_only);
  if (!next) {
    alert("This is the only wallet with its words on this PC. To erase it, use Erase everything in Settings › Security.");
    return;
  }
  try {
    const title = walletName(w) === "This PC" ? "this PC's wallet" : walletName(w);
    const typed = await askKeys(`Erase ${title}?`, `Its words leave this PC: make sure you have them on paper. The lock passes to ${walletName(next)}, with the same keys and rules.`, { danger: true, action: "Erase" });
    await invoke("keyring_erase_main", { typed: typedOnly(typed) });
    activity = [];
    await refreshHome();
  } catch (problem) {
    const text = describe(problem);
    if (text && text !== "cancelled") alert(text);
  }
}

function leaveOnboarding() {
  if (adding) {
    adding = null;
    views.words.querySelector(".title").textContent = viewTitles.words;
    views.restore.querySelector(".title").textContent = viewTitles.restore;
    showView("home");
  } else {
    showView("welcome");
  }
}

async function finishAdding() {
  const name = adding;
  const message = views.check.hidden ? $("restore-message") : $("check-message");
  try {
    const typed = await askKeys(`Add ${name}`, "Your keys are asked once: the new words are sealed with your main words, behind the same lock.", { action: "Add the wallet" });
    say(message, "Adding the wallet. This takes a moment.");
    await invoke("keyring_add", { name, madeIn, typed: typedOnly(typed) });
    say(message, "");
    forgetWords();
    leaveOnboarding();
    activity = [];
    await refreshHome();
  } catch (problem) {
    const text = describe(problem);
    say(message, text || "Not confirmed, so nothing was added.");
  }
}

// ---------- Problem reports ----------

// The report goes into a public GitHub issue: which kind of server only,
// never its name (an own server, a home node or an onion address stays
// private; audit LW-10).
const PUBLIC_HOSTS = ["zec.rocks", "eu.zec.rocks", "na.zec.rocks", "sa.zec.rocks", "ap.zec.rocks"];

function serverKind(server) {
  if (!server) return "?";
  if (/go max/i.test(server)) return "Go Max";
  return PUBLIC_HOSTS.some((h) => server === h || server.startsWith(`${h}:`)) ? server : "own server (name left out)";
}

function scrubHosts(text) {
  return String(text || "")
    .replace(/\b[a-z2-7]{56}\.onion\b/gi, "[onion]")
    .replace(/\b\d{1,3}(\.\d{1,3}){3}(:\d+)?\b/g, "[address]")
    .replace(/\b(?:[a-z0-9-]+\.)+[a-z]{2,}(:\d+)?\b/gi, (host) => (PUBLIC_HOSTS.includes(host.replace(/:\d+$/, "")) || /\.(db|json|rs|log|toml|exe|dll|bin|txt|csv)$/i.test(host) ? host : "[server]"));
}

$("report-copy").addEventListener("click", async () => {
  const o = overview || {};
  const b = o.balance || {};
  const s = o.sync || {};
  let version = "";
  try { version = (await invoke("settings_get")).version; } catch (_) { /* not needed */ }
  const lines = [
    "Zecky Lock it for Windows: problem report",
    `Version: ${version}`,
    `Windows: ${navigator.userAgent}`,
    `Sync: ${s.state || "?"} via ${serverKind(s.server)}${s.problem ? ` (${scrubHosts(s.problem)})` : ""}`,
    `Scanned to block ${b.scanned_height || "?"} of ${b.chain_tip || "?"}`,
    `Wallets: ${(o.wallets || []).length} (signing device: ${(o.wallets || []).filter((w) => w.watch_only).length})`,
    `Keys: ${(o.keys || []).map((k) => k.kind).join(", ")}`,
    `Tor for sending: ${o.settings && o.settings.tor ? "on" : "off"}`,
    "Recent problems:",
    ...((o.problems || []).map((p) => `  ${new Date(p.at * 1000).toISOString()}  ${scrubHosts(p.message)}`)),
    "",
    "What happened (in your words):",
    "",
  ];
  try {
    await navigator.clipboard.writeText(lines.join("\n"));
    say($("report-message"), "Copied. Paste it in a new issue on the GitHub page and add what you did.", true);
  } catch (_) {
    say($("report-message"), "Copying did not work. Take a screenshot of this page instead.");
  }
});

// ---------- Seal it ----------

function sealedWallet() {
  const w = currentWallet();
  return Boolean(w && w.watch_only);
}

/// Watch only, from a viewing key: Lock it can never spend from it.
function viewOnlyWallet() {
  const w = currentWallet();
  return Boolean(w && w.view_only);
}

/// No keys on this PC: a signing device's wallet or a watch wallet.
function keylessWallet() {
  return sealedWallet() || viewOnlyWallet();
}

const seal = { mode: null, frames: [], frameTimer: null, stream: null, scanTimer: null, kind: null };

(function fillSealDates() {
  const month = $("seal-month");
  MONTHS.forEach((name, index) => month.append(new Option(name, index + 1)));
  const year = $("seal-year");
  const now = new Date();
  for (let y = now.getFullYear(); y >= 2018; y -= 1) year.append(new Option(String(y), y));
  month.value = String(now.getMonth() + 1);
})();

function sealStage(name) {
  for (const stage of document.querySelectorAll("#sheet-seal .seal-stage")) stage.hidden = stage.dataset.seal !== name;
  if (name !== "show") stopFrames();
  if (name !== "scan") stopCamera();
  say($("seal-message"), "");
}

function openSeal(mode) {
  seal.mode = mode;
  closeSheet();
  openSheet("seal");
  if (mode === "watchscan") {
    $("seal-title").textContent = "Watch a wallet";
    $("seal-sub").textContent = "Show the viewing key's QR code to the camera. In Lock it: Settings › Viewing key.";
    startScan("viewing_key", "Hold the viewing key's QR code up to the camera.");
  } else if (mode === "pair") {
    $("seal-title").textContent = "Pair a signing device";
    $("seal-sub").textContent = "The keys stay on your Cupcake or Keystone. This PC only sees the balance and builds payments.";
    startScan("accounts", "Show the QR code for connecting a wallet and hold it up to the camera. On a Keystone: Connect Software Wallet › Zodl.");
  } else {
    const w = currentWallet();
    $("seal-title").textContent = `Send from ${w ? walletName(w) : "your signing device"}`;
    $("seal-sub").textContent = "Your signing device signs it. Nothing that can spend is on this PC.";
    for (const id of ["seal-to", "seal-amount", "seal-memo"]) $(id).value = "";
    $("seal-summary").hidden = true;
    $("seal-show").hidden = true;
    $("seal-work").hidden = false;
    sealStage("form");
    $("seal-to").focus();
  }
}

function closeSeal() {
  stopFrames();
  stopCamera();
  invoke("sealit_cancel").catch(() => {});
  closeSheet();
}
$("seal-close").addEventListener("click", closeSeal);
$("home-seal-send").addEventListener("click", () => openSeal("send"));
$("seal-done").addEventListener("click", closeSeal);

for (const id of ["seal-to", "seal-amount", "seal-memo"]) {
  $(id).addEventListener("input", () => { $("seal-summary").hidden = true; $("seal-show").hidden = true; $("seal-work").hidden = false; });
}

$("seal-work").addEventListener("click", async () => {
  say($("seal-message"), "");
  try {
    const p = await invoke("wallet_prepare", { to: $("seal-to").value.trim(), amount: $("seal-amount").value, memo: $("seal-memo").value || null });
    const box = $("seal-summary");
    box.textContent = "";
    for (const [label, value] of [["To", p.to], ["Amount", amountText(p.amount)], ["Fee", amountText(p.fee)], ["Total", amountText(p.total)]]) {
      const line = document.createElement("p");
      line.className = label === "To" ? "mono small" : "";
      line.textContent = `${label}: ${value}`;
      box.append(line);
    }
    box.hidden = false;
    $("seal-work").hidden = true;
    $("seal-show").hidden = false;
  } catch (problem) {
    say($("seal-message"), describe(problem));
  }
});

$("seal-show").addEventListener("click", async () => {
  say($("seal-message"), "Building the payment…", true);
  $("seal-show").disabled = true;
  try {
    const unsigned = await invoke("sealit_start");
    $("seal-show-text").textContent = unsigned.cupcake
      ? "In Cupcake, scan this code. Check the amount and the address on the phone, then sign. Cupcake makes the proofs; this can take a minute on the phone."
      : "On your Keystone, scan this code. Check the amount and the address on the Keystone, then sign. This PC makes the proofs meanwhile.";
    // Keystone issue #2294: payments over 14 KB may not be read.
    $("seal-large").hidden = !unsigned.large_kb;
    $("seal-large").textContent = unsigned.large_kb
      ? `This payment is large (${unsigned.large_kb} KB). Keystone may not read codes over 14 KB. If it can't, cancel and send a smaller amount: it uses fewer of the small payments this wallet holds.`
      : "";
    seal.frames = unsigned.frames.map((svg) => "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg));
    sealStage("show");
    let index = 0;
    const show = () => {
      $("seal-qr").src = seal.frames[index % seal.frames.length];
      $("seal-frame").textContent = seal.frames.length > 1 ? "A moving code: keep the device on it until it is read." : "";
      index += 1;
    };
    show();
    if (seal.frames.length > 1) seal.frameTimer = setInterval(show, 250);
  } catch (problem) {
    say($("seal-message"), describe(problem));
  } finally {
    $("seal-show").disabled = false;
  }
});

function stopFrames() {
  clearInterval(seal.frameTimer);
  seal.frameTimer = null;
}

$("seal-signed").addEventListener("click", () => startScan("pczt", "Now hold the signed code up to the camera."));

async function startScan(kind, hint) {
  seal.kind = kind;
  sealStage("scan");
  document.querySelector("#sheet-seal .camera").hidden = false;
  $("seal-progress").textContent = hint;
  $("seal-paste").value = "";
  $("seal-paste").placeholder = kind === "accounts" ? "ur:zcash-accounts/… or zcash-wallet:?…" : kind === "viewing_key" ? "uview1…" : "ur:zcash-pczt/…";
  try {
    await invoke("sealit_scan_start", { kind });
  } catch (problem) {
    return say($("seal-message"), describe(problem));
  }
  if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) return noCamera("This PC has no camera that Lock it can use.");
  try {
    seal.stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: "user", width: { ideal: 1280 }, height: { ideal: 720 } }, audio: false });
  } catch (error) {
    const name = error && error.name;
    return noCamera(name === "NotAllowedError"
      ? "Lock it was not allowed to use the camera. Allow it in Windows Settings › Privacy › Camera, then try again."
      : name === "NotFoundError" || name === "OverconstrainedError"
        ? "No webcam was found. Pairing and signing with a signing device read its codes with a webcam; everything else in Lock it works without one."
        : "The camera could not start. Close other apps that use it, then try again.");
  }
  const video = $("seal-video");
  video.srcObject = seal.stream;
  await video.play().catch(() => {});
  const canvas = document.createElement("canvas");
  const context = canvas.getContext("2d", { willReadFrequently: true });
  let last = "";
  let busy = false;
  // The whole camera picture, not a smaller copy: a code held at arm's
  // length is only a few hundred pixels wide.
  seal.scanTimer = setInterval(async () => {
    if (busy || !video.videoWidth) return;
    busy = true;
    try {
      canvas.width = video.videoWidth;
      canvas.height = video.videoHeight;
      context.drawImage(video, 0, 0, canvas.width, canvas.height);
      const text = await readQR(context.getImageData(0, 0, canvas.width, canvas.height));
      if (!text || text === last || !seal.scanTimer) return;
      last = text;
      await pushScanned(text);
    } finally {
      busy = false;
    }
  }, 80);
}

/// The QR reader: ZXing (WebAssembly, shipped with Lock it; it never loads
/// anything from the internet). jsQR only if ZXing cannot start. Measured
/// on filmed moving codes (24 Nov): ZXing read every frame of Keystone's
/// codes, jsQR none.
let zxingStart = null;
function zxingReady() {
  if (!zxingStart) {
    zxingStart = (async () => {
      if (!window.ZXingWASM) return false;
      await window.ZXingWASM.prepareZXingModule({
        overrides: { locateFile: (path, prefix) => (path.endsWith(".wasm") ? "vendor/zxing_reader.wasm" : prefix + path) },
        fireImmediately: true,
      });
      return true;
    })().catch(() => false);
  }
  return zxingStart;
}

const ZXING_OPTIONS = { formats: ["QRCode"], tryHarder: true, maxNumberOfSymbols: 1 };

async function readQR(image) {
  if (await zxingReady()) {
    try {
      const found = await window.ZXingWASM.readBarcodes(image, ZXING_OPTIONS);
      return found.length && found[0].isValid ? found[0].text : null;
    } catch {
      return null;
    }
  }
  const found = jsQR(image.data, image.width, image.height, { inversionAttempts: "attemptBoth" });
  return found && found.data ? found.data : null;
}

function noCamera(text) {
  document.querySelector("#sheet-seal .camera").hidden = true;
  $("seal-progress").textContent = text;
  $("seal-paste-box").open = true;
}

function stopCamera() {
  clearInterval(seal.scanTimer);
  seal.scanTimer = null;
  if (seal.stream) for (const track of seal.stream.getTracks()) track.stop();
  seal.stream = null;
  const video = $("seal-video");
  if (video) video.srcObject = null;
}

let pushing = false;
async function pushScanned(text) {
  if (pushing) return;
  pushing = true;
  try {
    const progress = await invoke("sealit_scan_push", { text });
    if (!progress.done) {
      $("seal-progress").textContent = progress.of > 1 ? `Reading the moving code: ${Math.min(99, Math.round((progress.seen / progress.of) * 100))}%` : "Reading…";
      return;
    }
    stopCamera();
    // Watch a wallet: back to its form, with the key read.
    if (seal.kind === "viewing_key") return openWatch(await invoke("watch_scanned_key"), true);
    // Cupcake or Keystone: "Is this a new wallet?" (as Lock it Mac).
    if (seal.kind === "accounts") showPairingStart();
    else await finishSeal();
  } catch (problem) {
    say($("seal-message"), describe(problem));
  } finally {
    pushing = false;
  }
}

$("seal-paste-go").addEventListener("click", async () => {
  const lines = $("seal-paste").value.split(/\s+/).filter(Boolean);
  for (const line of lines) await pushScanned(line);
});

/// "Is this a new wallet?" first; "It already holds Zcash" then asks since
/// when (a month, or "I don't know": where the device added Zcash).
function showPairingStart() {
  $("seal-age-ask").hidden = false;
  $("seal-age-since").hidden = true;
  $("seal-unknown").checked = false;
  pairingSinceNote();
  sealStage("age");
}

function pairingSinceNote() {
  const unknown = $("seal-unknown").checked;
  document.querySelector("#seal-age-since .seal-dates").setAttribute("aria-disabled", String(unknown));
  $("seal-since-note").textContent = unknown
    ? "Lock it checks from when your device added Zcash: Keystone in December 2024, Cupcake at the NU7 upgrade. Your other wallets stay usable meanwhile."
    : "Lock it checks from a little before then. Your other wallets stay usable; this one shows \u201Cmay grow\u201D until its older blocks are done.";
}

$("seal-used").addEventListener("click", () => {
  $("seal-age-ask").hidden = true;
  $("seal-age-since").hidden = false;
});
$("seal-unknown").addEventListener("change", pairingSinceNote);
$("seal-age-cancel").addEventListener("click", () => closeSheet());

/// `start`: {kind: "new"}, {kind: "since", year, month} or {kind: "unknown"}.
async function pair(start) {
  say($("seal-message"), "Pairing. This takes a moment.", true);
  try {
    await invoke("sealit_pair", { start });
    activity = [];
    await refreshHome();
    sealStage("done");
    $("seal-done-text").textContent = "Paired. Lock it now follows this wallet's balance; payments from it are signed on your signing device.";
  } catch (problem) {
    say($("seal-message"), describe(problem));
  }
}
$("seal-new").addEventListener("click", () => pair({ kind: "new" }));

// ---------- Watch a wallet: from its viewing key, view only (as Lock it Mac) ----------

(function fillWatchDates() {
  const month = $("watch-month");
  MONTHS.forEach((name, index) => month.append(new Option(name, index + 1)));
  const year = $("watch-year");
  const now = new Date();
  for (let y = now.getFullYear(); y >= 2022; y -= 1) year.append(new Option(String(y), y));
  month.value = String(now.getMonth() + 1);
})();

function watchSinceNote() {
  const unknown = $("watch-unknown").checked;
  document.querySelector("#sheet-watch .seal-dates").setAttribute("aria-disabled", String(unknown));
  $("watch-since-note").textContent = unknown
    ? "Lock it checks from Orchard's start (2022). The newest payments show first; older ones fill in, which can take hours the first time."
    : "Lock it checks from a little before then. The newest payments show first; older ones fill in.";
}

/// `keepForm`: back from scanning, the name and the date stay.
function openWatch(key = "", keepForm = false) {
  if (!keepForm) {
    $("watch-name").value = "";
    $("watch-unknown").checked = false;
  }
  $("watch-key").value = key;
  say($("watch-message"), "");
  watchSinceNote();
  closeSheet();
  openSheet("watch");
  (key ? $("watch-name") : $("watch-key")).focus();
}

$("watch-unknown").addEventListener("change", watchSinceNote);
$("watch-scan").addEventListener("click", () => openSeal("watchscan"));
$("watch-paste").addEventListener("click", async () => {
  try {
    $("watch-key").value = (await navigator.clipboard.readText()).trim();
  } catch {
    say($("watch-message"), "Lock it could not read the clipboard. Click in the box and press Ctrl+V.");
  }
});
$("watch-go").addEventListener("click", async () => {
  const button = $("watch-go");
  button.disabled = true;
  button.textContent = "Adding…";
  say($("watch-message"), "");
  const madeIn = $("watch-unknown").checked ? null : { year: Number($("watch-year").value), month: Number($("watch-month").value) };
  try {
    await invoke("watch_add", { name: $("watch-name").value, key: $("watch-key").value, madeIn });
    activity = [];
    closeSheet();
    await refreshHome();
  } catch (problem) {
    say($("watch-message"), describe(problem));
  } finally {
    button.disabled = false;
    button.textContent = "Watch this wallet";
  }
});
$("seal-old").addEventListener("click", () => pair($("seal-unknown").checked
  ? { kind: "unknown" }
  : { kind: "since", year: Number($("seal-year").value), month: Number($("seal-month").value) }));

async function finishSeal() {
  sealStage("done");
  $("seal-done-text").textContent = "Finishing the proofs and sending…";
  $("seal-done").hidden = true;
  try {
    const sent = await invoke("sealit_finish");
    $("seal-done-text").textContent = `Sent. ${sent.accepted_by.length ? "The network has it." : ""}`.trim();
    activity = [];
    await refreshHome();
  } catch (problem) {
    $("seal-done-text").textContent = describe(problem) || "It did not go through.";
  } finally {
    $("seal-done").hidden = false;
  }
}

// ---------- Sheets ----------

const layer = $("sheet-layer");

function openSheet(name) {
  for (const sheet of layer.querySelectorAll(".sheet")) sheet.hidden = sheet.id !== `sheet-${name}`;
  layer.hidden = false;
  if (name === "gomax") startWatching();
  else stopWatching();
  invoke("wallet_send_screen", { open: name === "send" }).catch(() => {});
  guardCapture();
}

function closeSheet() {
  layer.hidden = true;
  for (const sheet of layer.querySelectorAll(".sheet")) sheet.hidden = true;
  stopWatching();
  invoke("wallet_send_screen", { open: false }).catch(() => {});
  guardCapture();
}

for (const button of layer.querySelectorAll("[data-close]")) button.addEventListener("click", closeSheet);
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (!$("confirm").hidden) $("confirm-cancel").click();
  else if (!$("timelock-prompt").hidden) hideTimeLock();
  else if (!$("open-prompt").hidden) keepLocked();
  else if (!layer.hidden && !sending) ($("sheet-send").hidden ? closeSheet() : closeSend());
});

// Receive: Shielded | Transparent, as on Lock it iPhone and Mac.
function showReceiveTab(transparent) {
  $("receive-tab-shielded").classList.toggle("on", !transparent);
  $("receive-tab-transparent").classList.toggle("on", transparent);
  $("receive-shielded").hidden = transparent;
  $("receive-transparent").hidden = !transparent;
  $("receive-all-pane").hidden = true;
  setRequestMode(false);
  const head = $("sheet-receive");
  head.querySelector(".sheet-title").textContent = transparent ? "Transparent address" : "Receive";
  head.querySelector(".sheet-sub").textContent = transparent
    ? "Visible to everyone, like Bitcoin. Only for senders that cannot pay a shielded address."
    : viewOnlyWallet()
      ? "Payments to this shielded address show in this watch-only wallet. Lock it cannot spend them."
      : "Your shielded address. Payments to it stay private.";
  say($("receive-message"), "", true);
}

$("home-receive").addEventListener("click", async () => {
  // Each wallet has its own addresses: never keep the last wallet's.
  for (const id of ["receive-address", "receive-t-address"]) $(id).textContent = "";
  for (const id of ["receive-qr", "receive-t-qr"]) $(id).removeAttribute("src");
  receiveQr = "";
  showWalletTag("receive-wallet", currentWallet());
  // A signing device's wallet: shielded only. Locking in what arrives on
  // a transparent address is signed with this PC's keys (as Lock it Mac).
  document.querySelector(".receive-tabs").hidden = keylessWallet();
  openSheet("receive");
  showReceiveTab(false);
  try {
    const receive = await invoke("wallet_receive");
    $("receive-address").textContent = receive.address;
    receiveQr = receive.qr;
    $("receive-qr").src = svgSrc(receive.qr);
  } catch (problem) {
    say($("receive-message"), describe(problem));
  }
});

$("receive-tab-shielded").addEventListener("click", () => showReceiveTab(false));
$("receive-t-back").addEventListener("click", () => showReceiveTab(false));
$("receive-tab-transparent").addEventListener("click", async () => {
  showReceiveTab(true);
  if ($("receive-t-address").textContent) return;
  try {
    const receive = await invoke("wallet_receive_transparent");
    $("receive-t-address").textContent = receive.address;
    $("receive-t-qr").src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(receive.qr);
  } catch (problem) {
    showReceiveTab(false);
    say($("receive-message"), `No transparent address could be shown. ${describe(problem)}`);
  }
});

async function copyAddress(id) {
  try {
    await navigator.clipboard.writeText($(id).textContent);
    say($("receive-message"), "Copied.", true);
  } catch {
    say($("receive-message"), "Select the address and copy it by hand.");
  }
}
$("receive-copy").addEventListener("click", async () => {
  const request = requestUri();
  if (!request) return copyAddress("receive-address");
  try {
    await navigator.clipboard.writeText(request);
    say($("receive-message"), "Copied the request.", true);
  } catch {
    say($("receive-message"), "Select the address and copy it by hand.");
  }
});

// Receive › Request an amount and All addresses (as Lock it Mac).
let receiveQr = "";
let requestMode = false;
let requestFiat = false;
function svgSrc(svg) { return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg); }
function fiatRate() {
  const c = currency();
  return c !== "none" && price && price.rates && price.rates[c] > 0 ? price.rates[c] : null;
}
/// The ZEC amount asked for, as text with at most 8 decimals, or null.
function requestZec() {
  const text = $("receive-amount").value.trim().replace(",", ".");
  if (requestFiat) {
    const rate = fiatRate();
    const value = Number(text);
    if (!rate || !/^\d+(\.\d+)?$/.test(text) || !(value > 0)) return null;
    const zats = Math.round((value / rate) * 1e8);
    if (zats < 1) return null;
    return (zats / 1e8).toFixed(8).replace(/0+$/, "").replace(/\.$/, "");
  }
  if (!/^\d+(\.\d{1,8})?$/.test(text) || !(Number(text) > 0) || Number(text) >= 21e6) return null;
  return text.replace(/^0+(?=\d)/, "");
}
/// ZIP 321: "zcash:<address>?amount=0.5", or null without a valid amount.
function requestUri() {
  const address = $("receive-address").textContent;
  const zec = requestMode && address ? requestZec() : null;
  return zec ? `zcash:${address}?amount=${zec}` : null;
}
let requestTurn = 0;
async function renderRequest() {
  const request = requestUri();
  const note = $("receive-ask-note");
  const zec = requestMode ? requestZec() : null;
  note.hidden = !(requestFiat && zec);
  if (requestFiat && zec) note.textContent = `The request asks for ${zec} ZEC, at the latest price.`;
  $("receive-copy").textContent = request ? "Copy request" : "Copy address";
  const turn = ++requestTurn;
  if (!request) {
    if (receiveQr) $("receive-qr").src = svgSrc(receiveQr);
    return;
  }
  try {
    const svg = await invoke("wallet_request_qr", { request });
    if (turn === requestTurn) $("receive-qr").src = svgSrc(svg);
  } catch (problem) {
    say($("receive-message"), describe(problem));
  }
}
function setRequestMode(on) {
  requestMode = on;
  requestFiat = false;
  $("receive-ask").hidden = !on;
  $("receive-amount").value = "";
  $("receive-request").textContent = on ? "Just the address" : "Request an amount";
  const rate = fiatRate();
  const fiat = $("receive-unit-fiat");
  fiat.hidden = !rate;
  fiat.textContent = currency().toUpperCase();
  $("receive-unit-zec").hidden = !rate;
  showUnit();
  renderRequest();
  if (on) $("receive-amount").focus();
}
function showUnit() {
  $("receive-unit-zec").classList.toggle("on", !requestFiat);
  $("receive-unit-fiat").classList.toggle("on", requestFiat);
  $("receive-amount").placeholder = requestFiat ? "0.00" : "0.000";
}
$("receive-request").addEventListener("click", () => setRequestMode(!requestMode));
$("receive-amount").addEventListener("input", renderRequest);
for (const [id, fiat] of [["receive-unit-zec", false], ["receive-unit-fiat", true]]) {
  $(id).addEventListener("click", () => {
    requestFiat = fiat;
    $("receive-amount").value = "";
    showUnit();
    renderRequest();
  });
}

/// "u1ab cdef ghij … wxyz 1234": a short line in groups of four.
function shortGrouped(address) {
  const grouped = (a) => a.match(/.{1,4}/g).join(" ");
  return address.length > 24 ? `${grouped(address.slice(0, 12))} … ${grouped(address.slice(-8))}` : grouped(address);
}
$("receive-all").addEventListener("click", async () => {
  $("receive-shielded").hidden = true;
  $("receive-all-pane").hidden = false;
  document.querySelector(".receive-tabs").hidden = true;
  const head = $("sheet-receive");
  head.querySelector(".sheet-title").textContent = "All addresses";
  head.querySelector(".sheet-sub").textContent = "Every shielded address this wallet has handed out.";
  const list = $("receive-all-list");
  list.replaceChildren();
  try {
    const all = await invoke("wallet_all_addresses");
    for (const { address, paid } of all) {
      const row = document.createElement("button");
      row.type = "button";
      row.className = "all-row";
      row.title = address;
      const code = document.createElement("code");
      code.textContent = shortGrouped(address);
      const state = document.createElement("span");
      const usage = paid === 0 ? "Not paid yet" : `Paid ${paid}×`;
      state.textContent = usage;
      row.append(code, state);
      row.addEventListener("click", async () => {
        try {
          await navigator.clipboard.writeText(address);
          state.textContent = "Copied ✓";
          state.classList.add("copied");
          setTimeout(() => { state.textContent = usage; state.classList.remove("copied"); }, 2000);
        } catch {
          say($("receive-message"), "This address could not be copied.");
        }
      });
      list.append(row);
    }
  } catch (problem) {
    say($("receive-message"), describe(problem));
  }
});
$("receive-all-back").addEventListener("click", () => {
  document.querySelector(".receive-tabs").hidden = keylessWallet();
  showReceiveTab(false);
});
$("receive-t-copy").addEventListener("click", () => copyAddress("receive-t-address"));

// Zcash that arrived on the transparent address: asked once per new amount,
// only when up to date and nothing else is open; after it is locked in (the
// amount goes down), the next arrival is news again (as on Lock it Mac).
const OutsideNotice = {
  key: "outside.lastAsked",
  get lastAsked() { return Number(localStorageGet(this.key)) || 0; },
  set lastAsked(v) { localStorageSet(this.key, String(v)); },
  shouldAsk(amount, upToDate, busy, lastAsked) { return amount > 0 && amount > lastAsked && upToDate && !busy; },
};

function checkOutside() {
  if (!overview || !overview.balance || keylessWallet()) return;
  const amount = overview.balance.transparent || 0;
  const upToDate = overview.sync.state === "up_to_date";
  const busy = !layer.hidden || [...document.querySelectorAll(".scrim")].some((s) => !s.hidden);
  if (OutsideNotice.shouldAsk(amount, upToDate, busy, OutsideNotice.lastAsked)) {
    OutsideNotice.lastAsked = amount;
    $("outside-text").textContent = `${prefs.hidden ? "It" : amountText(amount)} is visible to everyone on the blockchain until you lock it in. Locking it in moves it into your private lock.`;
    $("outside-prompt").hidden = false;
  } else if (amount < OutsideNotice.lastAsked) {
    OutsideNotice.lastAsked = amount;
  }
}
$("outside-later").addEventListener("click", () => { $("outside-prompt").hidden = true; });
$("outside-lockin").addEventListener("click", () => { $("outside-prompt").hidden = true; openMove("lock_in"); });

// Activity
/// Payments whose details are open: kept across redraws (the list is
/// redrawn on every refresh, which closed them).
const openDetails = new Set();
function renderActivity() {
  // Export the payments, not the lock's log; nothing to export when empty.
  $("export-row").hidden = activityTab !== "payments";
  $("export-csv").disabled = activity.length === 0;
  $("tab-payments").classList.toggle("on", activityTab === "payments");
  $("tab-lock").classList.toggle("on", activityTab === "lock");
  if (activityTab === "lock") return renderLockLog();
  const list = $("activity-list");
  list.textContent = "";
  if (activity.length === 0) {
    const empty = document.createElement("li");
    empty.className = "empty";
    empty.textContent = "Nothing yet. Payments in and out show here.";
    list.append(empty);
    return;
  }
  for (const item of activity) {
    const line = document.createElement("li");
    const what = document.createElement("span");
    what.className = "what";
    what.textContent = item.title || (item.change > 0 ? "Locked" : "Released");
    const amount = document.createElement("span");
    amount.className = `amount ${item.change > 0 ? "in" : "out"}`;
    amount.textContent = prefs.hidden ? HIDDEN : `${item.change > 0 ? "+" : "−"}${exact(Math.abs(item.change))}`;
    const when = document.createElement("span");
    when.className = "when";
    const tex = item.tex_receiver ? `${item.tex_step === 2 ? "Forwarded to" : "To"} ${shortAddress(item.tex_receiver)} · ` : "";
    if (item.tex_step === 2 && !prefs.hidden) amount.textContent = `Fee only · −${exact(Math.abs(item.change))}`;
    when.textContent = tex + (item.expired ? "Did not go through; nothing left the lock"
      : item.height ? `${new Date((item.time || 0) * 1000).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" })} · block ${numbers.format(item.height)}`
      : "Waiting for a block");
    line.append(what, amount, when);
    // Tap a payment: its details, with the transaction ID to copy (as on
    // Lock it Mac's Activity). Tap again to close.
    line.classList.add("tappable");
    line.tabIndex = 0;
    line.setAttribute("role", "button");
    line.setAttribute("aria-expanded", "false");
    const details = activityDetails(item);
    details.hidden = !openDetails.has(item.txid);
    line.setAttribute("aria-expanded", String(!details.hidden));
    const toggle = (event) => {
      if (event.target.closest("button, .paid-lines")) return;
      if (event.target.closest(".activity-details") && event.type === "click") return;
      details.hidden = !details.hidden;
      if (details.hidden) openDetails.delete(item.txid); else openDetails.add(item.txid);
      line.setAttribute("aria-expanded", String(!details.hidden));
    };
    line.addEventListener("click", toggle);
    line.addEventListener("keydown", (event) => {
      if (event.key === "Enter" || event.key === " ") { event.preventDefault(); toggle(event); }
    });
    // A payment to several recipients: "N recipients · Show" opens to each
    // (their order may differ: shielded outputs are shuffled on purpose).
    if (item.recipients > 1 && item.change < 0) {
      const show = document.createElement("button");
      show.type = "button";
      show.className = "show-recipients";
      show.textContent = `${item.recipients} recipients · Show`;
      const lines = document.createElement("ul");
      lines.className = "paid-lines";
      lines.hidden = true;
      show.addEventListener("click", async (event) => {
        event.stopPropagation();
        if (!lines.hidden) { lines.hidden = true; show.textContent = `${item.recipients} recipients · Show`; return; }
        if (!lines.children.length) {
          let paid = [];
          try { paid = await invoke("wallet_paid_lines", { txid: item.txid }); } catch { paid = []; }
          for (const p of paid) {
            const li = document.createElement("li");
            const who = document.createElement("span");
            who.className = "who mono";
            who.textContent = (p.to === p.address ? shortAddress(p.address) : `${p.to} · ${shortAddress(p.address)}`) + (p.note ? ` · ${p.note}` : "");
            const amt = document.createElement("span");
            amt.textContent = prefs.hidden ? HIDDEN : exact(p.amount);
            li.append(who, amt);
            lines.append(li);
          }
        }
        lines.hidden = false;
        show.textContent = `${item.recipients} recipients · Hide`;
      });
      line.append(show, lines);
    }
    line.append(details);
    list.append(line);
  }
}

/// The details under a tapped Activity line: status, block, date, fee and
/// the transaction ID with a Copy button.
function activityDetails(item) {
  const box = document.createElement("div");
  box.className = "activity-details";
  const rows = [
    ["Status", item.expired ? "Did not go through (expired)" : item.height ? "Confirmed" : "Waiting for a block"],
  ];
  if (item.height) {
    rows.push(["Block", numbers.format(item.height)]);
    if (item.time) rows.push(["Date", new Date(item.time * 1000).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" })]);
  }
  if (item.change < 0 && item.fee != null) rows.push(["Network fee", prefs.hidden ? HIDDEN : exact(item.fee)]);
  for (const [label, value] of rows) {
    const row = document.createElement("div");
    row.className = "detail-row";
    const l = document.createElement("span");
    l.textContent = label;
    const v = document.createElement("span");
    v.textContent = value;
    row.append(l, v);
    box.append(row);
  }
  const idLabel = document.createElement("div");
  idLabel.className = "detail-label";
  idLabel.textContent = "Transaction ID";
  const id = document.createElement("div");
  id.className = "txid mono";
  id.textContent = item.txid;
  const copy = document.createElement("button");
  copy.type = "button";
  copy.className = "copy-txid";
  copy.textContent = "Copy transaction ID";
  copy.addEventListener("click", async (event) => {
    event.stopPropagation();
    try {
      await navigator.clipboard.writeText(item.txid);
      copy.textContent = "Copied";
    } catch {
      copy.textContent = "Select the ID and copy it by hand";
    }
    setTimeout(() => { copy.textContent = "Copy transaction ID"; }, 2500);
  });
  box.append(idLabel, id, copy);
  return box;
}

$("open-activity").addEventListener("click", () => { renderActivity(); openSheet("activity"); });
$("payment-line").addEventListener("click", () => {
  if (overview && overview.unsent) return openSend();
  renderActivity();
  openSheet("activity");
});

// Sync details (SyncView.swift)
function renderSync() {
  if (!overview) return;
  const b = overview.balance || {};
  const sync = overview.sync;
  const network = b.chain_tip || 0;
  const upToDate = sync.state === "up_to_date";
  const older = upToDate && sync.older;
  const pace = overview.pace || {};
  const share = checkedShare();
  const percent = syncPercent();
  $("sync-sub").textContent = upToDate ? (older ? "Up to date · checking older blocks" : "Up to date") : sync.state === "problem" ? "Having trouble, see below" : network ? "Checking blocks" : "Connecting…";
  $("sync-percent").textContent = percent === null ? "…" : `${percent === 100 ? "100" : percent.toFixed(1)}%`;
  $("sync-ring-word").textContent = upToDate && !older ? "up to date" : "checked";
  $("sync-ring-fill").setAttribute("stroke-dasharray", `${percent ?? 0} 100`);
  const from = scanFrom(b);
  // Blocks still to check, in all ranges (any wallet), from the app.
  const open = pace.open || 0;
  const since = `since block ${numbers.format(from)}`;
  $("sync-ring-note").textContent = percent === null ? "Waiting for the network block"
    : upToDate && !older ? `Every block ${since}, for all wallets on this PC`
    : open > 0 ? `Of all blocks ${since}. ${blocksStillToCheck(open)}.`
    : `Of all blocks ${since}`;
  $("sync-network").textContent = network ? numbers.format(network) : "…";
  $("sync-wallet").textContent = b.scanned_height ? numbers.format(b.scanned_height) : "…";
  // Time left from blocks checked per minute (all ranges), so it holds
  // while older blocks are checked and the gap-free height hardly moves.
  let behindText = "…";
  if (network && b.scanned_height) {
    behindText = open === 0 || (upToDate && !older) ? "Nothing"
      : `${blocksStillToCheck(open)}${pace.minutes ? `, about ${pace.minutes} min` : ""}`;
  }
  $("sync-behind").textContent = behindText;
  const below = olderBlocks(b.to_scan || [], b.birthday || 0);
  $("sync-older-line").hidden = !below;
  if (below) {
    $("sync-older").textContent = `${Math.floor(below.share * 100)}% checked · from ${numbers.format(below.start)}`
      + (pace.newest_checked && pace.minutes ? ` · about ${pace.minutes} min` : "");
  }
  $("sync-upgrade").textContent = network === 0 ? "…" : network >= NU8_HEIGHT ? `NU8, since block ${numbers.format(NU8_HEIGHT)}` : network >= NU7_HEIGHT ? "NU7" : "Before NU7";
  $("sync-blocktime").textContent = network === 0 ? "…" : network >= NU7_HEIGHT ? "25 seconds" : "75 seconds";
  $("sync-birthday").textContent = from ? `Block ${numbers.format(from)}` : "…";
  $("sync-bar").style.width = `${Math.max(share > 0 ? 1.5 : 0, (share ?? 0) * 100)}%`;
  $("sync-bar-from").textContent = from ? numbers.format(from) : "…";
  $("sync-bar-to").textContent = network ? numbers.format(network) : "…";
  const own = (sync.server || "").startsWith("your own node");
  $("sync-server").textContent = sync.server || "…";
  const onion = /\.onion(:\d+)?$/i.test(sync.server || "");
  $("sync-connection").textContent = own ? "Direct, to your own node" : onion ? "Tor, onion service" : "Encrypted (TLS)";
  const problems = $("sync-problems");
  problems.textContent = "";
  if (!overview.problems.length) {
    const none = document.createElement("p");
    none.className = "quiet";
    none.classList.add("none-yet");
    none.textContent = "None since Lock it opened.";
    problems.append(none);
  } else {
    for (const p of overview.problems) {
      const row = document.createElement("div");
      row.className = "problem";
      const time = document.createElement("time");
      time.textContent = new Date(p.at * 1000).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
      const text = document.createElement("span");
      text.textContent = p.message;
      row.append(time, text);
      problems.append(row);
    }
  }
}

$("status-text").addEventListener("click", () => {
  if (overview && overview.sync.state === "problem") invoke("wallet_sync_now");
  renderSync();
  openSheet("sync");
});

// ---------- Moves inside the wallet (IronwoodSheet) ----------

let moveKind = null;
let moving = false;

async function openMove(kind) {
  moveKind = kind;
  const b = overview.balance;
  const iw = kind === "ironwood";
  $("move-title").textContent = iw ? "Move to Ironwood" : "Lock it in";
  $("move-sub").textContent = iw ? "Once, inside your own wallet." : "From the transparent address into the lock.";
  $("move-text").textContent = iw
    ? "Since the Ironwood upgrade (28 July 2026) the Orchard pool only lets Zcash out; new Zcash goes to Ironwood. Part of yours is still in Orchard. Move it once to Ironwood, in this same wallet, and it stays as private as before. Your other Zcash is not touched."
    : "Zcash on a transparent address is visible to everyone, like Bitcoin. Lock it in moves it into your shielded pool, in this same wallet, where it is private like the rest.";
  $("move-held-label").textContent = iw ? "In Orchard now" : "Outside the lock";
  $("move-arrives-label").textContent = iw ? "Arrives in Ironwood" : "Locked in";
  $("move-go").textContent = iw ? "Move to Ironwood" : "Lock it in";
  $("move-receipt").hidden = true;
  $("move-progress").hidden = true;
  $("move-buttons").hidden = false;
  $("move-go").disabled = true;
  $("move-close").hidden = false;
  say($("move-message"), "Working it out…", true);
  openSheet("move");
  try {
    const plan = await invoke("wallet_plan_move", { kind: iw ? "ironwood" : "lock_in" });
    $("move-held").textContent = exact(iw ? b.orchard : b.transparent);
    $("move-fee").textContent = exact(plan.fee);
    $("move-arrives").textContent = exact(plan.amount);
    $("move-receipt").hidden = false;
    $("move-go").disabled = false;
    say($("move-message"), "Your keys are asked to sign. Nothing leaves your wallet.", true);
  } catch (problem) {
    say($("move-message"), describe(problem));
  }
}

function closeMove() { if (!moving) closeSheet(); }

$("move-ironwood").addEventListener("click", () => openMove("ironwood"));
$("move-lockin").addEventListener("click", () => openMove("lock_in"));
$("move-close").addEventListener("click", closeMove);
$("move-cancel").addEventListener("click", closeMove);
$("move-go").addEventListener("click", async () => {
  if (moving) return;
  const iw = moveKind === "ironwood";
  let typed = {};
  try {
    if (needsPassphrase() || needsCode()) typed = await askKeys("Confirm it's you", iw ? "Your keys sign the move to Ironwood." : "Your keys sign locking it in.", { action: "Continue" });
  } catch {
    return;
  }
  moving = true;
  $("move-buttons").hidden = true;
  $("move-close").hidden = true;
  $("move-progress").hidden = false;
  $("move-step").textContent = "Follow the prompts from Windows";
  say($("move-message"), "");
  try {
    await invoke("wallet_do_move", { typed: typedOnly(typed) });
    $("move-progress").hidden = true;
    say($("move-message"), iw ? "Moved. It shows in Ironwood once it is in a block, and stays locked." : "Locking in. Once it is in a block it is locked in ✓, shielded like the rest.", true);
    $("move-close").hidden = false;
    $("move-close").textContent = "Done";
    refreshHome();
  } catch (problem) {
    $("move-progress").hidden = true;
    $("move-close").hidden = false;
    if (problem && problem.unsent) {
      say($("move-message"), `${describe(problem)}. Open Send to try again; it is the same move, so nothing is paid twice.`);
    } else {
      $("move-buttons").hidden = false;
      say($("move-message"), describe(problem) || (iw ? "Nothing was moved." : "Nothing was locked in."));
    }
  } finally {
    moving = false;
  }
});

// ---------- Send (SendView.swift) ----------

let sendStage = "compose"; // compose, check, sending, done, unsent
let sending = false;

function sendLayout() {
  const stage = sendStage;
  for (const input of $("send-form").querySelectorAll("input")) input.disabled = stage !== "compose";
  $("send-form").hidden = batchMode || stage === "sending" || stage === "done" || stage === "unsent";
  $("send-receipt").hidden = batchMode || stage !== "check";
  $("send-batch").hidden = !batchMode || stage !== "compose";
  $("batch-receipt").hidden = !batchMode || stage !== "check";
  $("send-progress").hidden = stage !== "sending";
  const titles = { compose: "Send Zcash", check: "Check before sending", sending: "Sending", done: "Sent", unsent: "Not delivered yet" };
  const subs = {
    compose: "Taken out of the lock. Everything else stays locked.",
    check: "Nothing has left the lock yet.",
    sending: torOn() ? "Signing on this PC and sending it over Tor. This can take a minute." : "Signing on this PC and handing it to the network.",
    done: "The lock closes again.",
    unsent: "Made, but not delivered yet.",
  };
  $("send-title").textContent = batchMode && stage === "compose" ? "Send to several" : titles[stage];
  $("send-sub").textContent = subs[stage];
  $("send-close").hidden = stage === "sending";
  $("send-close").textContent = stage === "done" ? "Done" : "Cancel";
  $("send-buttons").hidden = stage === "sending";
  $("send-back").hidden = stage !== "check";
  const next = $("send-next");
  next.textContent = { compose: "Check before sending", check: "Send", done: "Done", unsent: torOn() ? "Try again over Tor" : "Try again" }[stage] || "";
  if (stage === "check" && overview && batchMode && plan) {
    next.textContent = `Send to ${plan.lines.length} recipients`;
  } else if (stage === "check" && overview) {
    const payer = payingWallet();
    next.textContent = (prefs.hidden ? "Send" : `Send ${exact(plan.amount)}`) + (payer ? ` from ${walletName(payer)}` : "");
  }
  $("send-saved").hidden = stage !== "compose";
  next.hidden = stage === "sending";
}

let plan = null;

/// The wallet that pays, named on the screen and the receipt when the lock
/// holds more than one wallet (with one there is nothing to mix up).
function payingWallet() {
  const list = (overview && overview.wallets) || [];
  return list.length > 1 ? currentWallet() : null;
}

/// "0.0224 ZEC available in Donations" under the amount.
function renderSendWallet() {
  const b = overview && overview.balance;
  const payer = payingWallet();
  if (!b || prefs.hidden) { $("send-available").textContent = ""; return; }
  $("send-available").textContent = `${exact(b.spendable)} available` + (payer ? ` in ${walletName(payer)}` : "");
}

// Max and Fee included, as Lock it Mac.
let sendMax = false;
function setSendMax(on) {
  sendMax = on;
  const amount = $("send-amount");
  const b = overview && overview.balance;
  $("send-max").classList.toggle("on", on);
  $("send-max").setAttribute("aria-pressed", String(on));
  amount.readOnly = on;
  amount.value = on && b ? exact(b.spendable).replace(/ ZEC$/, "") : "";
  $("send-max-note").hidden = !on;
  $("send-fee-row").hidden = on;
  if (!on) amount.focus();
}
function renderFeeIncluded() {
  const on = $("send-fee-included").checked;
  $("send-fee-row").classList.toggle("on", on);
  $("send-fee-text").textContent = on ? "Fee included: the receiver gets this minus the fee" : "Include the network fee in this amount";
}
$("send-max").addEventListener("click", () => setSendMax(!sendMax));
$("send-fee-included").addEventListener("change", renderFeeIncluded);

function openSend(several = false) {
  if (!lockOpen && !(overview && overview.unsent)) return askToOpen();
  $("send-form").reset();
  setSendMax(false);
  renderFeeIncluded();
  batchMode = false;
  closeBatchPanels();
  plan = null;
  sendStage = overview && overview.unsent ? "unsent" : "compose";
  renderSendSaved();
  renderSendWallet();
  showWalletTag("send-wallet", currentWallet());
  say($("send-message"), sendStage === "unsent" ? "A signed payment did not reach a server. It is the same payment each time, so nothing is paid twice." : "");
  sendLayout();
  openSheet("send");
  if (sendStage === "compose" && several) return enterBatch([]);
  if (sendStage === "compose") $("send-to").focus();
}

function closeSend() {
  if (sending) return;
  closeSheet();
  if (sendStage === "done") closeLock();
}

$("home-send").addEventListener("click", () => openSend());
$("send-close").addEventListener("click", closeSend);
$("send-back").addEventListener("click", () => { sendStage = "compose"; say($("send-message"), ""); sendLayout(); });

/// Whether payments go over Tor: Settings decide (switching it off asks the
/// owner), as on Lock it Mac. No per-payment switch.
function torOn() { return !overview || !overview.settings || overview.settings.tor !== false; }

if (listen) {
  listen("send-step", (event) => {
    if (moving) $("move-step").textContent = event.payload;
    $("send-step").textContent = event.payload;
    $("send-step-note").textContent = event.payload === "Connecting over Tor"
      ? "The first time, Tor needs a minute or two to find its way. Keep Lock it open."
      : "This can take a minute. Keep Lock it open.";
  });
}

function sent(result) {
  sendStage = "done";
  sendLayout();
  const via = result.accepted_by.length ? ` Accepted by ${result.accepted_by.join(" and ")}.` : "";
  say($("send-message"), `On its way.${via} It shows as confirmed once it is in a block. The rest stays locked.`, true);
  refreshHome();
}

function notSent(problem) {
  if (problem && problem.unsent) {
    sendStage = "unsent";
    sendLayout();
    const text = describe(problem);
    const tor = /tor\b|onion|circuit|3 minutes/i.test(text)
      ? " Some networks (offices, schools, public Wi-Fi) block Tor: try again without Tor, or on another network."
      : "";
    say($("send-message"), `${text}. It is the same payment each time, so do not pay again.${tor}`);
  } else {
    say($("send-message"), describe(problem) || "Nothing was sent.");
  }
}

async function sendAgain() {
  const overTor = torOn();
  if (sending) return;
  sending = true;
  sendStage = "sending";
  $("send-step").textContent = overTor ? "Connecting over Tor" : "Handing it to the network";
  sendLayout();
  try {
    sent(await invoke("wallet_send_again"));
  } catch (problem) {
    notSent(problem);
  } finally {
    sending = false;
  }
}

$("send-next").addEventListener("click", async () => {
  if (sending) return;
  if (sendStage === "done") return closeSend();
  if (sendStage === "unsent") return sendAgain();
  if (sendStage === "compose" && batchMode) {
    say($("send-message"), "Working it out…", true);
    try {
      plan = await invoke("wallet_prepare_batch", { rows: batchRows.map(rowData) });
      showBatchReceipt(plan);
      sendStage = "check";
      say($("send-message"), "");
      sendLayout();
    } catch (problem) {
      say($("send-message"), describe(problem));
    }
    return;
  }
  if (sendStage === "compose") {
    say($("send-message"), "Working it out…", true);
    try {
      plan = await invoke("wallet_prepare", {
        to: $("send-to").value,
        amount: sendMax ? "0" : $("send-amount").value,
        memo: $("send-memo").value || null,
        max: sendMax,
        feeIncluded: !sendMax && $("send-fee-included").checked,
      });
      const payer = payingWallet();
      $("plan-from-row").hidden = !payer;
      $("plan-from").textContent = payer ? walletName(payer) : "";
      $("plan-amount").textContent = exact(plan.amount);
      $("plan-fee").textContent = exact(plan.fee);
      $("plan-total").textContent = exact(plan.total);
      // What stays, every digit (Lock it Mac WP7-02), as on the multi-recipient receipt.
      const held = overview && overview.balance;
      $("plan-stays").textContent = held ? exact(Math.max(0, held.spendable - plan.total)) : "";
      const saved = rules && rules.contacts.find((c) => c.address === plan.to);
      $("plan-to").textContent = (saved ? `${saved.name} · ` : "") + grouped(plan.to);
      $("plan-to").classList.add("grouped");
      sendStage = "check";
      say($("send-message"), "");
      sendLayout();
    } catch (problem) {
      say($("send-message"), describe(problem));
    }
    return;
  }
  if (sendStage === "check") {
    sending = true;
    sendStage = "sending";
    $("send-step").textContent = "Signing on this PC";
    say($("send-message"), "");
    sendLayout();
    try {
      sent(await invoke("wallet_send"));
    } catch (problem) {
      if (!(problem && problem.unsent)) {
        sendStage = "check";
        sendLayout();
      }
      notSent(problem);
    } finally {
      sending = false;
    }
  }
});

// ---------- Several recipients (Lock it Mac build 18) ----------

var batchMode = false; // var: read by sendLayout, whatever runs first
var batchRows = [];
var batchChecking = null;

function blankRow() { return { to: "", amount: "", note: "", note_bytes: null, showNote: false }; }
function rowData(r) { return { to: r.to, amount: r.amount, note: r.note, note_bytes: r.note_bytes || null }; }
function rowIsEmpty(r) { return !r.to.trim() && !r.amount.trim() && !r.note; }

/// Opens the several-recipients screen with these rows (at least two shown).
function enterBatch(rows) {
  batchMode = true;
  batchRows = (rows || []).map((r) => ({ ...blankRow(), ...r, showNote: !!r.note }));
  // Anything already typed in the one-recipient form becomes row 1.
  if (!batchRows.length) {
    const first = { ...blankRow(), to: $("send-to").value.trim(), amount: sendMax ? "" : $("send-amount").value.trim(), note: $("send-memo").value };
    first.showNote = !!first.note;
    batchRows.push(first);
  }
  while (batchRows.length < 2) batchRows.push(blankRow());
  closeBatchPanels();
  renderBatch();
  sendLayout();
  checkBatchRows();
}

function leaveBatch() {
  const first = batchRows.find((r) => !rowIsEmpty(r));
  batchMode = false;
  setSendMax(false);
  $("send-to").value = first ? first.to : "";
  $("send-amount").value = first ? first.amount : "";
  $("send-memo").value = first ? first.note : "";
  closeBatchPanels();
  say($("send-message"), "");
  sendLayout();
  noteSaved();
}

function closeBatchPanels() {
  for (const id of ["batch-book-panel", "batch-same-panel", "batch-import-panel"]) $(id).hidden = true;
}

function renderBatch() {
  const list = $("batch-rows");
  list.textContent = "";
  batchRows.forEach((row, i) => {
    const li = document.createElement("li");
    li.className = "batch-row";
    const num = document.createElement("span");
    num.className = "num";
    num.textContent = String(i + 1);
    const to = document.createElement("input");
    to.className = "input mono";
    to.spellcheck = false;
    to.placeholder = "Address or saved name";
    to.value = row.to;
    to.setAttribute("aria-label", `Recipient ${i + 1}`);
    to.addEventListener("input", () => { row.to = to.value; checkBatchRows(); });
    to.addEventListener("paste", (event) => pasteIntoRow(event, i));
    const amount = document.createElement("input");
    amount.className = "input";
    amount.inputMode = "decimal";
    amount.placeholder = "0.000 ZEC";
    amount.value = row.amount;
    amount.setAttribute("aria-label", `Amount ${i + 1}`);
    amount.addEventListener("input", () => { row.amount = amount.value; checkBatchRows(); });
    const noteButton = document.createElement("button");
    noteButton.type = "button";
    noteButton.className = "row-button";
    noteButton.textContent = "Note";
    noteButton.title = "Add a private note";
    noteButton.hidden = row.showNote;
    noteButton.addEventListener("click", () => { row.showNote = true; renderBatch(); });
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "row-button";
    remove.textContent = "✕";
    remove.title = "Remove this row";
    remove.setAttribute("aria-label", `Remove recipient ${i + 1}`);
    remove.addEventListener("click", () => {
      batchRows.splice(i, 1);
      if (!batchRows.length) batchRows.push(blankRow());
      renderBatch();
      checkBatchRows();
    });
    li.append(num, to, amount, noteButton, remove);
    if (row.showNote) {
      const note = document.createElement("input");
      note.className = "input note-input";
      note.maxLength = 512;
      note.placeholder = "Private note (only the receiver can read it)";
      note.value = row.note;
      note.addEventListener("input", () => { row.note = note.value; checkBatchRows(); });
      li.append(note);
    }
    const problem = document.createElement("p");
    problem.className = "row-problem";
    problem.hidden = true;
    li.append(problem);
    list.append(li);
  });
  renderBatchAvailable();
}

/// The red marks: only on a row whose address and amount are both filled.
function markBatchRows(problems) {
  const items = [...$("batch-rows").children];
  items.forEach((li, i) => {
    const row = batchRows[i];
    const problem = row && row.to.trim() && row.amount.trim() ? problems[i] : null;
    li.classList.toggle("bad", !!problem);
    const line = li.querySelector(".row-problem");
    line.hidden = !problem;
    line.textContent = problem || "";
  });
}

function checkBatchRows() {
  renderBatchAvailable();
  clearTimeout(batchChecking);
  batchChecking = setTimeout(async () => {
    try { markBatchRows(await invoke("wallet_check_rows", { rows: batchRows.map(rowData) })); } catch { /* checked again on Check before sending */ }
  }, 250);
}

function renderBatchAvailable() {
  const b = overview && overview.balance;
  const filled = batchRows.filter((r) => !rowIsEmpty(r)).length;
  const payer = payingWallet();
  const parts = [`${filled} of at most 50 recipients`];
  if (b && !prefs.hidden) parts.push(`${exact(b.spendable)} available` + (payer ? ` in ${walletName(payer)}` : ""));
  $("batch-available").textContent = parts.join(" · ");
}

/// Several addresses pasted into one row's address field: a row each. An
/// amount typed in that row before pasting goes to every pasted row.
async function pasteIntoRow(event, index) {
  const text = (event.clipboardData && event.clipboardData.getData("text")) || "";
  if (!/[\s,;]/.test(text.trim()) && !/^zcash:/i.test(text.trim())) return;
  event.preventDefault();
  try {
    let rows = null;
    if (/^zcash:/i.test(text.trim())) {
      const read = await invoke("wallet_read_request", { text });
      rows = read.rows || (read.single ? [{ to: read.single.address, amount: read.single.amount ? zecText(read.single.amount) : "", note: read.single.memo || "" }] : null);
    } else {
      rows = await invoke("wallet_rows_from_text", { text, list: false });
    }
    if (!rows) {
      batchRows[index].to = text.trim();
    } else {
      const amount = batchRows[index].amount;
      const added = rows.map((r) => ({ ...blankRow(), ...r, amount: r.amount || amount, showNote: !!r.note }));
      batchRows.splice(index, 1, ...added);
    }
    say($("send-message"), "");
  } catch (problem) {
    say($("send-message"), describe(problem));
  }
  renderBatch();
  checkBatchRows();
}

function zecText(zats) { return (zats / 1e8).toFixed(8).replace(/0+$/, "").replace(/\.$/, ""); }

/// New rows go in place of empty ones, then after the last.
function addRows(rows) {
  const kept = batchRows.filter((r) => !rowIsEmpty(r));
  const added = rows.map((r) => ({ ...blankRow(), ...r, showNote: !!r.note }));
  const all = kept.concat(added);
  if (all.length > 50) {
    say($("send-message"), `That is ${all.length} recipients; Lock it pays at most 50 in one go. Nothing was added.`);
    return false;
  }
  batchRows = all;
  if (batchRows.length < 2) batchRows.push(blankRow());
  renderBatch();
  checkBatchRows();
  say($("send-message"), "");
  return true;
}

function showBatchReceipt(p) {
  const list = $("batch-lines");
  list.textContent = "";
  p.lines.forEach((line, i) => {
    const li = document.createElement("li");
    const num = document.createElement("span");
    num.className = "num";
    num.textContent = String(i + 1);
    const who = document.createElement("span");
    who.className = "who mono";
    who.textContent = line.to === line.address ? grouped(line.address) : `${line.to} · ${shortAddress(line.address)}`;
    const amount = document.createElement("strong");
    amount.textContent = exact(line.amount);
    li.append(num, who, amount);
    if (line.note) {
      const note = document.createElement("span");
      note.className = "note";
      note.textContent = `Note: ${line.note}`;
      li.append(note);
    }
    list.append(li);
  });
  const payer = payingWallet();
  $("batch-from-row").hidden = !payer;
  $("batch-from").textContent = payer ? walletName(payer) : "";
  $("batch-count").textContent = `${p.lines.length}, in one transaction`;
  $("batch-amount").textContent = exact(p.amount);
  $("batch-fee").textContent = exact(p.fee);
  $("batch-total").textContent = exact(p.total);
  const b = overview && overview.balance;
  $("batch-stays").textContent = b ? exact(Math.max(0, b.spendable - p.total)) : "";
}

$("send-several").addEventListener("click", () => enterBatch([]));
$("batch-one").addEventListener("click", leaveBatch);
$("batch-add").addEventListener("click", () => { batchRows.push(blankRow()); renderBatch(); $("batch-rows").lastElementChild.querySelector("input").focus(); });

$("batch-book").addEventListener("click", () => {
  const open = $("batch-book-panel").hidden;
  closeBatchPanels();
  if (!open) return;
  const list = $("batch-book-list");
  list.textContent = "";
  const contacts = (rules && rules.contacts) || [];
  $("batch-book-none").textContent = contacts.length ? "" : "No saved addresses yet. Add them in Settings › Address book.";
  $("batch-book-all").checked = false;
  for (const c of contacts) {
    const label = document.createElement("label");
    label.className = "check";
    const box = document.createElement("input");
    box.type = "checkbox";
    box.value = c.name;
    label.append(box, ` ${c.name}`);
    list.append(label);
  }
  $("batch-book-panel").hidden = false;
});
$("batch-book-all").addEventListener("change", () => {
  for (const box of $("batch-book-list").querySelectorAll("input")) box.checked = $("batch-book-all").checked;
});
$("batch-book-add").addEventListener("click", () => {
  const names = [...$("batch-book-list").querySelectorAll("input:checked")].map((b) => b.value);
  if (!names.length) return;
  if (addRows(names.map((name) => ({ to: name })))) closeBatchPanels();
});

$("batch-same").addEventListener("click", () => {
  const open = $("batch-same-panel").hidden;
  closeBatchPanels();
  $("batch-same-panel").hidden = !open;
  if (open) $("batch-same-amount").focus();
});
$("batch-same-apply").addEventListener("click", () => {
  const amount = $("batch-same-amount").value.trim();
  if (!amount) return;
  for (const row of batchRows) if (!rowIsEmpty(row) || batchRows.length <= 2) row.amount = amount;
  closeBatchPanels();
  renderBatch();
  checkBatchRows();
});

$("batch-import").addEventListener("click", () => {
  const open = $("batch-import-panel").hidden;
  closeBatchPanels();
  $("batch-import-panel").hidden = !open;
  if (open) $("batch-import-text").focus();
});
$("batch-import-file-button").addEventListener("click", () => $("batch-import-file").click());
$("batch-import-file").addEventListener("change", () => {
  const file = $("batch-import-file").files[0];
  if (!file) return;
  const reader = new FileReader();
  reader.onload = () => { $("batch-import-text").value = String(reader.result || ""); };
  reader.readAsText(file);
  $("batch-import-file").value = "";
});
$("batch-import-add").addEventListener("click", async () => {
  const text = $("batch-import-text").value;
  if (!text.trim()) return;
  try {
    const rows = await invoke("wallet_rows_from_text", { text, list: true });
    if (addRows(rows)) {
      $("batch-import-text").value = "";
      closeBatchPanels();
    }
  } catch (problem) {
    say($("send-message"), describe(problem));
  }
});

// ---------- Confirm it's you (before the words, the viewing key, erasing) ----------

/// Shows the dialog; resolves with the passphrase (or null when the lock has
/// no passphrase key) on Continue, rejects on Cancel. The keys themselves
/// (Windows Hello, security key) are asked by Windows right after.
function askKeys(title, intro, { danger = false, action = "Continue", cancel = "Cancel", newCode = false, keys = true } = {}) {
  return new Promise((resolve, reject) => {
    $("confirm-title").textContent = title;
    $("confirm-intro").textContent = intro;
    for (const id of ["confirm-passphrase", "confirm-code", "confirm-new-code", "confirm-new-code-again"]) $(id).value = "";
    $("confirm-passphrase-field").hidden = !(keys && needsPassphrase());
    $("confirm-code-field").hidden = !(keys && needsCode());
    $("confirm-new-code-field").hidden = !newCode;
    $("confirm-new-code-again-field").hidden = !newCode;
    say($("confirm-message"), "");
    const go = $("confirm-go");
    go.textContent = action;
    $("confirm-cancel").textContent = cancel;
    go.classList.toggle("danger", danger);
    $("confirm").hidden = false;
    const first = [...$("confirm").querySelectorAll(".field:not([hidden]) input")][0];
    (first || $("confirm-cancel")).focus();
    const clear = () => { for (const id of ["confirm-passphrase", "confirm-code", "confirm-new-code", "confirm-new-code-again"]) $(id).value = ""; };
    const finish = (ok) => {
      if (ok && newCode) {
        const code = $("confirm-new-code").value;
        if (!/^\d{6}$/.test(code)) return say($("confirm-message"), "A Zecky code is six digits.");
        if (code !== $("confirm-new-code-again").value) return say($("confirm-message"), "The two codes are not the same.");
      }
      $("confirm").hidden = true;
      go.onclick = null;
      $("confirm-cancel").onclick = null;
      const typed = {
        passphrase: keys && needsPassphrase() ? $("confirm-passphrase").value : null,
        code: keys && needsCode() ? $("confirm-code").value : null,
        newCode: newCode ? $("confirm-new-code").value : null,
      };
      clear();
      if (ok) resolve(typed);
      else reject(new Error("cancelled"));
    };
    go.onclick = () => finish(true);
    $("confirm-cancel").onclick = () => finish(false);
  });
}

function typedOnly(t) { return { passphrase: t.passphrase, code: t.code }; }

// ---------- Holding: "Locked for ..." (HoldingSheet) ----------

function confirmedEntries() {
  return activity.filter((a) => a.height && !a.expired).map((a) => ({ height: a.height, time: a.time || 0, change: a.change }));
}

function shortDate(seconds) {
  return new Date(seconds * 1000).toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" });
}

let holdingAll = false;

function renderHolding() {
  const h = Holding.summary(confirmedEntries());
  const amount = (z) => (prefs.hidden ? "••••" : amountText(z));
  $("holding-title").textContent = h ? `Locked ${Holding.heldFor(h.days)}` : "Nothing locked";
  $("holding-sub").textContent = h ? `Since ${shortDate(h.since)}` : "";
  $("holding-note").textContent = h
    ? "Worked out on this PC from your own payments. Sending or receiving more never resets it; only an empty lock does."
    : "The count starts when Zcash comes into the lock.";
  for (const id of ["holding-milestones", "holding-highlights"]) $(id).hidden = !h;
  document.querySelectorAll("#sheet-holding .section-title, #sheet-holding .holding-ring").forEach((el) => { el.hidden = !h; });
  if (!h) return;

  Lockart.milestone($("holding-ring"), Holding.progress(h.days), Holding.reachedToday(h.days));
  const words = Holding.heldFor(h.days).replace("for ", "").split(" ");
  $("holding-number").textContent = h.days < 1 ? "" : words[0];
  $("holding-unit").textContent = h.days < 1 ? "since today" : words.slice(1).join(" ");
  const moment = Holding.reachedToday(h.days) ? h.days : null;
  $("holding-moment").hidden = moment === null;
  if (moment !== null) $("holding-moment").textContent = `${Holding.name(moment)}. ${Holding.line(moment)}`;

  const full = Holding.path(h.since, h.days);
  const path = holdingAll ? full : Holding.shortPath(full);
  const box = $("holding-milestones");
  box.textContent = "";
  path.forEach((step, i) => {
    const next = step.progress !== null;
    const row = document.createElement("div");
    row.className = `step${!step.reached && !next ? " dim" : ""}${moment === step.days ? " moment-step" : ""}`;
    const rail = document.createElement("div");
    rail.className = "step-rail";
    const dot = document.createElement("span");
    dot.className = `step-dot${step.reached ? " reached" : next ? " next" : ""}`;
    rail.append(dot);
    if (i < path.length - 1) {
      const line = document.createElement("span");
      line.className = `step-line${step.reached && path[i + 1].reached ? " gold" : ""}`;
      rail.append(line);
    }
    const text = document.createElement("div");
    text.className = "step-text";
    const name = document.createElement("span");
    name.className = "step-name";
    name.textContent = step.name;
    const when = document.createElement("span");
    when.className = "step-when";
    when.textContent = step.reached
      ? `${step.length} · ${step.at.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })}`
      : next ? `${step.length} · in ${step.inDays} ${step.inDays === 1 ? "day" : "days"}` : step.length;
    text.append(name, when);
    if (next) {
      const bar = document.createElement("div");
      bar.className = "step-bar";
      const fill = document.createElement("div");
      fill.style.width = `${Math.max(3, step.progress * 100)}%`;
      bar.append(fill);
      text.append(bar);
    }
    row.append(rail, text);
    box.append(row);
  });
  const more = document.createElement("span");
  more.className = "show-all";
  more.textContent = holdingAll ? "Show less" : "Show all milestones ›";
  box.append(more);

  const lines = [["Since", shortDate(h.since)], ["Received since then", amount(h.current.received)]];
  const pace = Holding.pace(h.current.received, h.days);
  if (pace) lines.push(["Stacking pace", `+${amount(pace.zats)} a ${pace.per}`]);
  lines.push(["Payments in", String(h.current.paymentsIn)]);
  if (h.current.largest) lines.push(["Largest payment in", `${amount(h.current.largest.zats)} · ${shortDate(h.current.largest.at)}`]);
  if (h.longestBefore) lines.push(["Longest before", Holding.heldFor(h.longestBefore.days).replace("for ", "")]);
  const card = $("holding-highlights");
  card.textContent = "";
  for (const [label, value] of lines) card.append(cardLine(label, value));
}

function cardLine(label, value) {
  const line = document.createElement("div");
  line.className = "line";
  const l = document.createElement("span");
  l.textContent = label;
  const v = document.createElement("strong");
  v.textContent = value;
  line.append(l, v);
  return line;
}

$("holding-milestones").addEventListener("click", () => { holdingAll = !holdingAll; renderHolding(); });
$("held-line").addEventListener("click", () => {
  if (heldDays() === null) return;
  holdingAll = false;
  renderHolding();
  openSheet("holding");
});

// ---------- Settings (SettingsView) ----------

// "Your own node (Go Max)" in the server choice: Zaino on this PC.
const OWN_NODE = -2;
const OWN_NODE_ADDRESS = ["127.0.0.1", 8137];
let goMaxReady = false;
function isOwnNode(server) { return !!server && server[0] === OWN_NODE_ADDRESS[0] && server[1] === OWN_NODE_ADDRESS[1]; }
const PRESETS = [["Default", "zec.rocks"], ["Europe", "eu.zec.rocks"], ["North America", "na.zec.rocks"], ["South America", "sa.zec.rocks"], ["Asia Pacific", "ap.zec.rocks"]];
const PAGE_TEXT = {
  overview: ["Settings", null],
  network: ["Network", "Where Lock it gets the Zcash chain from."],
  display: ["Display", "How Lock it looks on this PC."],
  security: ["Security", "The keys, your words, erasing."],
  keys: ["Keys to the lock", "What has to be passed before the lock opens."],
  timelock: ["Time lock", "A wait of days before the lock opens."],
  contacts: ["Address book", "Addresses you send to often, picked by name."],
  phrase: ["Recovery phrase", "Your 24 words, sealed on this PC."],
  viewkey: ["Viewing key", "Read-only access to this wallet."],
  business: ["Business", "For a shop or a business: pay several recipients at once, watch a wallet, share a viewing key, export payments."],
  "biz-several": ["Pay several recipients", "Up to 50 in one transaction."],
  "biz-watch-page": ["Watch a wallet", "From its viewing key."],
  "biz-viewkey-page": ["Viewing key", "Read-only access to this wallet."],
  "biz-books": ["Bookkeeping", "Export payments as CSV."],
  about: ["About", "Zecky Lock it for Windows."],
  how: ["How Zecky works", "Short chapters. Open the one you want."],
};
const PARENT = { keys: "security", timelock: "security", phrase: "security", viewkey: "security",
  "biz-several": "business", "biz-watch-page": "business", "biz-viewkey-page": "business", "biz-books": "business" };

let settingsPage = "overview";
let settingsView = null;
let serverChoice = 0;
let phraseTimer = null;

async function loadSettings() {
  try { settingsView = await invoke("settings_get"); } catch { settingsView = null; }
}

function currentSettings() {
  return (settingsView && settingsView.settings) || (overview && overview.settings) || { server: null, tor: true, wait: 10 };
}

function goSettings(page) {
  if (page === "gomax") return openSheet("gomax");
  settingsPage = page;
  hidePhrase();
  hideViewKey();
  for (const el of document.querySelectorAll("#sheet-settings .page")) el.hidden = el.dataset.page !== page;
  const [title, sub] = PAGE_TEXT[page];
  $("settings-title").textContent = title;
  $("settings-sub").textContent = sub || "";
  $("settings-sub").hidden = !sub;
  $("settings-close").textContent = page === "overview" ? "Done" : "Back";
  renderSettings();
  document.querySelector("#sheet-settings .sheet-scroll").scrollTop = 0;
}

/// The Business row's summary (Lock it Mac's WatchOnly.summary).
function businessSummary(count) {
  return count === 0 ? "Several recipients · watch · CSV" : `Several recipients · ${count === 1 ? "1 watch-only wallet" : `${count} watch-only wallets`}`;
}

function renderBusiness() {
  const watched = ((overview && overview.wallets) || []).filter((w) => w.view_only);
  $("row-business").textContent = businessSummary(watched.length);
  $("row-biz-watch").textContent = watched.length === 0 ? "From a viewing key" : watched.length === 1 ? "1 watch-only wallet" : `${watched.length} watch-only wallets`;
  const keyless = keylessWallet(currentWallet());
  $("biz-several-note").textContent = !lockOpen ? "Open the lock first, on the main screen."
    : keyless ? "Paid with Lock it's own key: choose a wallet of this PC." : "";
  $("biz-several").disabled = !lockOpen || keyless;
  const list = $("biz-watch-list");
  list.textContent = "";
  for (const w of watched) {
    const item = document.createElement("li");
    item.innerHTML = EYE_ICON;
    item.append(walletName(w));
    list.append(item);
  }
  const w = currentWallet();
  $("biz-csv-text").textContent = `Save every payment of ${w ? `the wallet ${walletName(w)}` : "this wallet"} as a CSV file: date, direction, amount, fee, status, block, memo and transaction ID. It opens in Excel.`;
  $("biz-csv").disabled = activity.length === 0;
}

/// Settings › Security › Camera: Windows' switch and this window's own
/// permission, in the Mac's words.
async function renderCamera() {
  let window = "prompt";
  try {
    window = (await navigator.permissions.query({ name: "camera" })).state;
  } catch {}
  $("camera-state").textContent = await invoke("camera_state", { window }).catch(() => "…");
}

function renderSettings() {
  renderBusiness();
  renderCamera();
  const s = currentSettings();
  const b = (overview && overview.balance) || {};
  // Overview
  $("net-block").textContent = b.chain_tip ? `Block ${numbers.format(b.chain_tip)}` : "Catching up…";
  $("net-pace").textContent = b.chain_tip ? (b.chain_tip >= NU8_HEIGHT ? "NU8 since block 3,685,000 · a block every 25 seconds" : b.chain_tip >= NU7_HEIGHT ? "A block every 25 seconds, since NU7" : "A block every 75 seconds") : "";
  $("row-network").textContent = !s.server ? "zec.rocks" : isOwnNode(s.server) ? "Your own node (Go Max)" : `${s.server[0]}${s.server[1] === 443 ? "" : ":" + s.server[1]}`;
  $("row-display").textContent = `${{ dark: "Dark", light: "Light", auto: "Same as this PC" }[themeChoice()]} · Value ${currency() === "none" ? "None" : currency().toUpperCase()}`;
  const keys = overview ? overview.keys.map((k) => KEY_NAMES[k.kind]) : [];
  $("row-security").textContent = keys.join(" + ");
  if (rules) {
    const n = rules.contacts.length;
    $("row-contacts").textContent = n === 0 ? "None yet" : `${n} saved${rules.only_saved ? " · only these" : ""}`;
    renderContacts();
  }
  $("row-keys").textContent = `${keys.length} ${keys.length === 1 ? "key" : "keys"}${s.wait ? ` · wait ${s.wait} s` : ""}`;
  $("row-about").textContent = settingsView ? `Version ${settingsView.version}` : "";
  // Network
  serverChoice = !s.server ? 0 : isOwnNode(s.server) ? OWN_NODE : s.server[1] === 443 ? PRESETS.findIndex(([, h]) => h === s.server[0]) : -1;
  if (s.server && serverChoice === -1 && !$("server-own").value) $("server-own").value = `${s.server[0]}:${s.server[1]}`;
  renderServerChips();
  $("settings-tor").checked = s.tor;
  const tor = $("tor-note");
  tor.textContent = s.tor
    ? "Your payments leave over Tor, each on its own connection, to two public servers, never the one Lock it reads from; they cannot see this PC's internet address. If Tor cannot connect, the payment waits; it is never sent another way by itself. This switch is kept inside the lock: changing it asks your keys, and another program cannot switch it off. Reading the chain does not go over Tor: the server you read from sees this PC's internet address. Read from Go Max or an onion server to keep that private too."
    : "Your payments go to the server above, which sees this PC's internet address. With your own node, other Zcash nodes see the payment coming from your internet address.";
  tor.className = `small ${s.tor ? "quiet" : "gold"}`;
  // Display
  for (const chip of document.querySelectorAll("[data-unit]")) chip.classList.toggle("on", chip.dataset.unit === prefs.unit);
  for (const chip of document.querySelectorAll("[data-theme-choice]")) chip.classList.toggle("on", chip.dataset.themeChoice === themeChoice());
  for (const chip of document.querySelectorAll("[data-currency]")) chip.classList.toggle("on", chip.dataset.currency === currency());
  $("settings-hide").checked = prefs.hidden;
  // Keys
  const list = $("keys-list");
  list.textContent = "";
  const all = overview ? overview.keys : [];
  all.forEach((key, i) => {
    const row = document.createElement("div");
    row.className = "row key-row";
    const n = document.createElement("span");
    n.className = "key-num";
    n.textContent = String(i + 1);
    const title = document.createElement("span");
    title.className = "row-title";
    title.textContent = { device_hello: "This PC (Windows Hello)", security_key: "Security key", passphrase: "Passphrase", code: "Zecky code" }[key.kind];
    const state = document.createElement("span");
    state.className = "row-detail on";
    state.textContent = { device_hello: "Face, fingerprint or PIN", security_key: "Touch the key", passphrase: "Asked when opening", code: "Six digits" }[key.kind];
    row.append(n, title, state);
    list.append(row);
  });
  for (const chip of document.querySelectorAll("[data-wait]")) chip.classList.toggle("on", Number(chip.dataset.wait) === s.wait);
  if (rules) {
    $("row-timelock").textContent = hoursLabel(rules.hours);
    for (const chip of document.querySelectorAll("[data-hours]")) chip.classList.toggle("on", Number(chip.dataset.hours) === rules.hours);
    $("timelock-pending").hidden = !rules.pending_from;
    $("timelock-keep").hidden = !rules.pending_from;
    if (rules.pending_from) {
      $("timelock-pending").textContent = `Becomes ${hoursLabel(rules.pending_hours).toLowerCase()} on ${dateTime(rules.pending_from)}.`;
      $("timelock-keep").textContent = `Keep ${hoursLabel(rules.hours).toLowerCase()}`;
    }
    $("timelock-broken").hidden = !rules.last_broken;
    if (rules.last_broken) $("timelock-broken").textContent = `⚒ Glass last broken on ${dateTime(rules.last_broken)}`;
    $("ask-on-start").checked = rules.ask_on_start;
    $("ask-on-start-note").textContent = rules.start_with_hello
      ? "Windows Hello when Lock it starts, and after it locked itself (sleep, 5 minutes away). Why: your balance and history stay private on a shared or unattended PC."
      : "Your keys when Lock it starts, and after it locked itself (sleep, 5 minutes away). Why: your balance and history stay private on a shared or unattended PC.";
    renderSecurityKeys();
    $("code-set").textContent = rules.code ? "Change code" : "Set a Zecky code";
    $("code-remove").hidden = !rules.code;
  }
  // About
  $("about-version").textContent = settingsView ? settingsView.version : "…";
  $("about-name").textContent = `Lock it for Windows ${settingsView ? settingsView.version : ""}`;
  $("about-block").textContent = b.chain_tip ? numbers.format(b.chain_tip) : "…";
  $("about-birthday").textContent = b.birthday ? numbers.format(b.birthday) : "…";
  $("about-server").textContent = (overview && overview.sync.server) || "…";
  for (const pool of ["ironwood", "orchard", "sapling", "transparent"]) $(`pool-${pool}`).textContent = prefs.hidden ? HIDDEN : exact(b[pool] || 0);
}

function renderServerChips() {
  const chips = $("server-chips");
  chips.textContent = "";
  [...PRESETS.map(([label], i) => [i, label]), [OWN_NODE, "Your own node (Go Max)"], [-1, "Other"]].forEach(([i, label]) => {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = `chip${i === serverChoice ? " on" : ""}`;
    chip.textContent = label;
    if (i === OWN_NODE && !goMaxReady && serverChoice !== OWN_NODE) {
      chip.disabled = true;
      chip.title = "Switch on Go Max; you can pick it once it is up to date.";
    }
    chip.addEventListener("click", () => { serverChoice = i; say($("server-note"), ""); renderServerChips(); });
    chips.append(chip);
  });
  $("server-shown").textContent = serverChoice >= 0 ? `${PRESETS[serverChoice][1]}:443`
    : serverChoice === OWN_NODE ? `Go Max on this PC · ${OWN_NODE_ADDRESS[0]}:${OWN_NODE_ADDRESS[1]}`
    : "Your own node (Rock it) or server: host:port";
  $("server-own").hidden = serverChoice !== -1;
  const own = serverChoice === -1 ? $("server-own").value.trim().split(":")[0] : "";
  $("server-why").textContent = serverChoice === OWN_NODE
    ? "Go Max, the node on this PC: Lock it reads the chain from it directly and nothing leaves this PC for reading. While Go Max is off or catching up, Lock it reads from zec.rocks and says so."
    : serverChoice === -1 && /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|127\.|localhost)/.test(own)
    ? "Your own node on your home network, without TLS: the traffic stays inside your home. Lock it cannot check that this address is really your node. On another Wi-Fi, a stranger's device with the same numbers could answer: it cannot take anything, but it could hide or delay payments. Away from home, use your node's Tailscale address."
    : serverChoice === -1 && /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(own)
      ? "Your own node through Tailscale: the connection is encrypted by Tailscale and only reaches your tailnet. Lock it cannot prove it is your node, so only use the address your node shows you. Lock it uses a Tailscale address only while Tailscale runs on this PC; otherwise it does not connect, so the traffic never crosses another network unencrypted."
      : "Encrypted (TLS). The server sees this PC's internet address, and your transparent address (it can see what that address holds); never your words or your shielded Zcash. With Go Max up to date, Lock it reads from your own node instead.";
}

$("server-own").addEventListener("input", renderServerChips);
$("server-why-toggle").addEventListener("click", () => {
  const why = $("server-why");
  why.hidden = !why.hidden;
  $("server-why-toggle").textContent = why.hidden ? "What the server sees" : "Less";
});

$("server-use").addEventListener("click", async () => {
  let host = null;
  let port = null;
  if (serverChoice > 0) { host = PRESETS[serverChoice][1]; port = 443; }
  if (serverChoice === OWN_NODE) { [host, port] = OWN_NODE_ADDRESS; }
  if (serverChoice === -1) {
    const text = $("server-own").value.trim();
    const m = text.match(/^\[?([^\]]+?)\]?(?::(\d{1,5}))?$/);
    if (!m) return say($("server-note"), "Type host:port, for example 192.168.1.20:9067.");
    host = m[1];
    port = m[2] ? Number(m[2]) : 443;
  }
  const onion = /\.onion$/i.test(host || "");
  const current = currentSettings().server;
  const same = host === null ? !current : !!current && current[0] === host && current[1] === port;
  let typed = {};
  if (!same) {
    try {
      typed = await askKeys("Confirm it's you", "The server sees this PC's internet address and what it is asked, so changing it asks your keys first.", { action: "Use this server" });
    } catch (problem) {
      // Show the server that stays, not the one picked (Acer test, beta 17).
      renderSettings();
      if (problem && problem.message !== "cancelled") say($("server-note"), describe(problem));
      else say($("server-note"), `Not confirmed, so Lock it stays on ${$("server-shown").textContent}.`);
      return;
    }
  }
  say($("server-note"), onion ? "Starting Tor and checking that the onion server answers. This can take a minute or two…" : "Checking that it answers…", true);
  $("server-use").disabled = true;
  try {
    const note = await invoke("settings_set_server", { host, port, typed: typedOnly(typed) });
    say($("server-note"), note, true);
    await loadSettings();
    if (overview) overview.settings = currentSettings();
    renderSettings();
  } catch (problem) {
    say($("server-note"), describe(problem));
  } finally {
    $("server-use").disabled = false;
  }
});

// Tor is kept in the lock (audit WP5-01), so every change asks the keys.
// Switching it off says why (Lock it Mac ENG-01), and while a payment still
// waits for Tor a warning comes first: sending it again would leave from this
// PC's internet address. A warning, not a block: a stale waiting payment must
// not lock the switch.
$("settings-tor").addEventListener("change", async (event) => {
  const on = event.target.checked;
  try {
    let typed = {};
    if (!on) {
      if (overview && overview.unsent) {
        await askKeys("A payment is still waiting for Tor",
          "If you switch Tor off, sending it again leaves from this PC's internet address, and the server sees where it came from.",
          { action: "Switch off anyway", cancel: "Keep Tor on", keys: false });
      }
      typed = await askKeys("Confirm it's you", "Without Tor, payments leave from this PC's internet address. Your keys are asked first.", { action: "Switch off" });
    } else {
      typed = await askKeys("Confirm it's you", "This switch is kept inside the lock, so your keys are asked to change it.", { action: "Switch on" });
    }
    await invoke("settings_set_tor", { on, typed: typedOnly(typed) });
    await loadSettings();
    if (overview) overview.settings = currentSettings();
  } catch (problem) {
    renderSettings();
    if (problem && problem.message !== "cancelled") say($("tor-note"), describe(problem) || "Not confirmed, so Tor stays on.");
    return;
  }
  renderSettings();
});

for (const chip of document.querySelectorAll("[data-theme-choice]")) {
  chip.addEventListener("click", () => { localStorageSet("theme.mode", chip.dataset.themeChoice); applyTheme(); renderSettings(); });
}
for (const chip of document.querySelectorAll("[data-currency]")) {
  chip.addEventListener("click", () => { localStorageSet("value.currency", chip.dataset.currency); restartPrice(); renderSettings(); renderPriceSources(); if (overview) renderHome(); });
}

for (const chip of document.querySelectorAll("[data-unit]")) {
  chip.addEventListener("click", () => { prefs.unit = chip.dataset.unit; renderSettings(); if (overview) renderHome(); });
}
$("settings-hide").addEventListener("change", (event) => { prefs.hidden = event.target.checked; renderSettings(); if (overview) renderHome(); });

for (const chip of document.querySelectorAll("[data-wait]")) {
  chip.addEventListener("click", async () => {
    const seconds = Number(chip.dataset.wait);
    const now = currentSettings().wait;
    if (seconds === now) return;
    const weaker = seconds === 0 || (now !== 0 && seconds < now);
    say($("wait-note"), "");
    try {
      const typed = await askKeys("Confirm it's you", weaker
        ? "Making the pause shorter weakens a key, so your keys are asked first."
        : "The pause is kept inside the lock, so your keys are asked to change it.");
      await invoke("settings_set_wait", { seconds, typed: typedOnly(typed) });
      await loadSettings();
      if (overview) overview.settings = currentSettings();
      renderSettings();
    } catch (problem) {
      if (problem && problem.message !== "cancelled") say($("wait-note"), describe(problem) || "Not confirmed, so nothing changed.");
    }
  });
}

// Recovery phrase: shown after the keys, hidden after 2 minutes or when
// Lock it is not in front.
function hidePhrase() {
  clearTimeout(phraseTimer);
  $("phrase-words").textContent = "";
  $("phrase-shown").hidden = true;
  $("phrase-toggle").textContent = "Show recovery phrase";
  guardCapture();
}

$("phrase-toggle").addEventListener("click", async () => {
  if (!$("phrase-shown").hidden) return hidePhrase();
  say($("phrase-note"), "");
  // No words on this PC: say so before asking for any keys (as Lock it Mac).
  const w = currentWallet();
  if (w && w.view_only) return say($("phrase-note"), `${walletName(w)} is watch only: Lock it has only its viewing key, no words, so there is nothing to show here.`);
  if (w && w.watch_only) return say($("phrase-note"), `${walletName(w)} is paired with a signing device. Its 24 words are on that device, never on this PC, so there is nothing to show here.`);
  try {
    const typed = await askKeys("Confirm it's you", "Your 24 words are the wallet. Make sure nobody can see your screen.", { action: "Show the words" });
    const words = await invoke("wallet_show_words", { typed: typedOnly(typed) });
    const birthday = words.pop();
    const list = $("phrase-words");
    list.textContent = "";
    for (const word of words) {
      const item = document.createElement("li");
      item.textContent = word;
      list.append(item);
    }
    $("phrase-birthday").textContent = Number(birthday) ? `Birthday block ${numbers.format(Number(birthday))}: with the words, it tells any Zcash wallet where to start looking.` : "";
    $("phrase-shown").hidden = false;
    guardCapture();
    $("phrase-toggle").textContent = "Hide";
    clearTimeout(phraseTimer);
    phraseTimer = setTimeout(hidePhrase, 120000);
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($("phrase-note"), describe(problem) || "Not confirmed, so nothing is shown.");
  }
});

function hideViewKey() {
  viewKeyShown = false;
  $("biz-viewkey-text").textContent = "";
  $("biz-viewkey-text").hidden = true;
  $("biz-viewkey-qr").hidden = true;
  $("biz-viewkey-qr").removeAttribute("src");
  $("biz-viewkey-toggle").textContent = "Show viewing key";
  $("viewkey-text").textContent = "";
  $("viewkey-text").hidden = true;
  $("viewkey-toggle").textContent = "Show viewing key";
  guardCapture();
}

/// The viewing key after the keys, as text (and a QR code on Business);
/// the window is hidden from screen capture while it shows.
let viewKeyShown = false;
async function showViewKey(where) {
  const ids = where === "business"
    ? { text: "biz-viewkey-text", qr: "biz-viewkey-qr", note: "biz-viewkey-note", toggle: "biz-viewkey-toggle" }
    : { text: "viewkey-text", qr: null, note: "viewkey-note", toggle: "viewkey-toggle" };
  if (!$(ids.text).hidden) return hideViewKey();
  say($(ids.note), "");
  try {
    const typed = await askKeys("Confirm it's you", "Whoever has the viewing key sees every payment, past and future.", { action: "Show the key" });
    const [key, qr] = await invoke("wallet_viewing_key", { typed: typedOnly(typed) });
    viewKeyShown = true;
    $(ids.text).textContent = key;
    $(ids.text).hidden = false;
    guardCapture();
    if (ids.qr) {
      $(ids.qr).src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(qr);
      $(ids.qr).hidden = false;
      // On a laptop screen the key text is long: bring the QR into view (Acer, 25 Nov).
      try { $(ids.qr).scrollIntoView({ block: "start", behavior: "smooth" }); } catch { /* fine */ }
    }
    $(ids.toggle).textContent = "Hide";
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($(ids.note), describe(problem) || "This wallet's viewing key could not be read.");
  }
}

$("viewkey-toggle").addEventListener("click", () => showViewKey("settings"));
$("biz-viewkey-toggle").addEventListener("click", () => showViewKey("business"));
$("biz-several").addEventListener("click", () => {
  if (!lockOpen) return;
  closeSheet();
  openSend(true);
});
$("biz-watch").addEventListener("click", () => openWatch());
$("camera-settings").addEventListener("click", () => invoke("open_camera_settings").catch(() => {}));
window.addEventListener("focus", () => { if (!$("sheet-settings").hidden) renderCamera(); });
$("biz-csv").addEventListener("click", () => exportCsv("biz-csv", "biz-csv-note"));

window.addEventListener("blur", () => { hidePhrase(); hideViewKey(); });
document.addEventListener("visibilitychange", () => { if (document.hidden) { hidePhrase(); hideViewKey(); } });

$("erase").addEventListener("click", async () => {
  try {
    await askKeys("Erase everything on this PC?",
      "The wallet's 24 words, the history and settings are removed from this PC. Without the 24 words on paper, the Zcash in this wallet cannot be recovered. Go Max's node data stays.",
      { danger: true, action: "Erase everything", keys: false });
  } catch {
    return;
  }
  const button = $("erase");
  const label = button.textContent;
  const done = async () => {
    closeSheet();
    overview = null;
    activity = [];
    lockOpen = false;
    await start();
  };
  try {
    const typed = await askKeys("Confirm it's you", "Erasing asks your keys, whatever you chose.", { danger: true, action: "Erase" });
    // Waits for the sync to finish its current pass (up to a minute).
    button.disabled = true;
    button.textContent = "Erasing…";
    await invoke("wallet_erase", { typed: typedOnly(typed) });
    await done();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") alert(describe(problem) || "Not confirmed, so nothing was erased.");
    // The lock is gone, only its files were left: they go at the next start.
    if (describe(problem).includes("could not be removed yet")) await done();
  } finally {
    button.disabled = false;
    button.textContent = label;
  }
});

$("settings-close").addEventListener("click", () => {
  if (settingsPage === "overview") return closeSheet();
  goSettings(PARENT[settingsPage] || "overview");
});
for (const el of document.querySelectorAll("#sheet-settings [data-go]")) el.addEventListener("click", () => goSettings(el.dataset.go));

$("open-settings").addEventListener("click", async () => {
  await loadSettings();
  rules = await invoke("lock_rules").catch(() => rules);
  openSheet("settings");
  goSettings("overview");
  refreshGoMaxRow();
});

async function refreshGoMaxRow() {
  try {
    const v = await invoke("go_max_view");
    $("row-gomax").textContent = v.state === "off" ? "Off" : v.state !== "on" ? (v.state === "starting" ? "Starting" : "Stopping")
      : v.status && nodeProgress(v.status).caughtUp ? "Yours, up to date"
      : v.status && nodeProgress(v.status).network > 0 ? `Catching up · ${Math.floor(nodeProgress(v.status).fraction * 100)}%` : "On";
  } catch { $("row-gomax").textContent = ""; }
}

async function refreshRules() {
  rules = await invoke("lock_rules").catch(() => rules);
  overview = await invoke("wallet_overview").catch(() => overview);
  renderSettings();
}

for (const chip of document.querySelectorAll("[data-hours]")) {
  chip.addEventListener("click", async () => {
    const hours = Number(chip.dataset.hours);
    if (!rules || hours === rules.hours) return;
    say($("timelock-note"), "");
    const longer = hours > rules.hours;
    const title = hours === 0 ? "Turn the time lock off?" : longer ? `Set a ${hoursLabel(hours).toLowerCase()} time lock?` : `Shorten the time lock to ${hoursLabel(hours).toLowerCase()}?`;
    const from = Date.now() / 1000 + rules.hours * 3600;
    const text = longer
      ? `From now on, opening the lock has to be asked ${hoursLabel(hours).toLowerCase()} ahead. Turning it off or shorter later also takes ${hoursLabel(hours).toLowerCase()}. In an emergency you can break the glass. The new rule is sealed into the lock, so your keys are asked.`
      : `This takes effect on ${dateTime(from)} at the earliest, after the current ${hoursLabel(rules.hours).toLowerCase()} have passed by the clock and by the Zcash blocks. Until then the time lock stays as it is. Your keys are asked.`;
    try {
      const typed = await askKeys(title, text, { action: hours === 0 ? "Turn off" : longer ? "Set time lock" : "Shorten" });
      await invoke("time_lock_choose", { hours, typed: typedOnly(typed) });
      await refreshRules();
    } catch (problem) {
      if (problem && problem.message !== "cancelled") say($("timelock-note"), describe(problem) || "Not confirmed, so nothing changed.");
    }
  });
}

$("timelock-keep").addEventListener("click", async () => {
  try {
    const typed = await askKeys("Keep the time lock?", `The ${hoursLabel(rules.hours).toLowerCase()} time lock stays, and the shorter one is dropped. Your keys are asked.`, { action: "Keep it" });
    await invoke("time_lock_keep", { typed: typedOnly(typed) });
    await refreshRules();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($("timelock-note"), describe(problem));
  }
});

$("ask-on-start").addEventListener("change", async (event) => {
  const on = event.target.checked;
  say($("ask-on-start-message"), "");
  try {
    const typed = on ? {} : (rules && rules.start_with_hello ? {} : await askKeys("Confirm it's you", "Not asking when Lock it opens weakens a key, so you are asked first."));
    await invoke("set_ask_on_start", { on, typed: typedOnly(typed) });
    await refreshRules();
  } catch (problem) {
    event.target.checked = !on;
    if (problem && problem.message !== "cancelled") say($("ask-on-start-message"), describe(problem) || "Not confirmed, so nothing changed.");
  }
});

$("code-set").addEventListener("click", async () => {
  say($("code-note"), "");
  try {
    const typed = await askKeys(rules && rules.code ? "Change the code" : "Set a Zecky code",
      "Six digits, asked with your other keys every time the lock opens. Keep it somewhere safe: without it the lock does not open, though your 24 words still restore the wallet.",
      { action: rules && rules.code ? "Change code" : "Set code", newCode: true });
    await invoke("code_set", { newCode: typed.newCode, typed: typedOnly(typed) });
    say($("code-note"), "Done. The code is asked from now on.", true);
    await refreshRules();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($("code-note"), describe(problem) || "Not confirmed, so nothing changed.");
  }
});

$("code-remove").addEventListener("click", async () => {
  say($("code-note"), "");
  try {
    const typed = await askKeys("Remove the code", "The lock opens with your other keys only. Your current code is asked one last time.", { action: "Remove code" });
    await invoke("code_remove", { typed: typedOnly(typed) });
    say($("code-note"), "Removed.", true);
    await refreshRules();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($("code-note"), describe(problem) || "Not confirmed, so nothing changed.");
  }
});

// Security keys (Settings › Security › Keys to the lock)
function renderSecurityKeys() {
  const keys = rules.security_keys || [];
  const list = $("seckey-list");
  list.textContent = "";
  for (const key of keys) {
    const row = document.createElement("div");
    row.className = "seckey-row";
    const grow = document.createElement("span");
    grow.className = "grow";
    const name = document.createElement("span");
    name.textContent = key.role === "backup" ? "Backup key" : "Security key";
    const added = document.createElement("small");
    added.textContent = key.added ? `added ${new Date(key.added * 1000).toLocaleDateString("en-GB", { dateStyle: "medium" })}` : "added in an earlier test build";
    grow.append(name, added);
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Remove";
    remove.addEventListener("click", () => securityKeyAction("seckey_remove", { id: key.id }, "Remove this key?",
      "The lock opens with every key, so one of your security keys is touched first, then the key is taken off the lock.", "Security key removed."));
    row.append(grow, remove);
    list.append(row);
  }
  const available = rules.security_keys_available;
  const removal = rules.removal;
  $("seckey-add").hidden = keys.length > 0 || !available;
  $("seckey-backup").hidden = keys.length === 0 || !available || !!removal;
  $("seckey-test").hidden = keys.length === 0 || !available;
  $("seckey-lost").hidden = keys.length === 0 || !!removal;
  $("seckey-removal").hidden = !removal;
  if (removal) {
    $("seckey-removal-text").textContent = removal.due
      ? "The 48 hours have passed. The keys are taken off the next time the lock opens, with your other keys."
      : `Not before ${dateTime(removal.clock_done_at)}${removal.blocks_to_go > 0 ? ` and ${numbers.format(removal.blocks_to_go)} more Zcash blocks` : ""}. Until then your keys still work. Found them? Cancel with one of them. It finishes only on one of the built-in servers.`;
  }
  if (!available && keys.length === 0) say($("seckey-note"), "This Windows cannot use security keys (it needs Windows 10 version 1903 or later).", true);
}

async function securityKeyAction(command, args, title, text, done, { askFirst = true } = {}) {
  say($("seckey-note"), "");
  try {
    const typed = askFirst ? await askKeys(title, text, { action: "Continue" }) : {};
    say($("seckey-note"), "Follow the prompts from Windows.", true);
    await invoke(command, { ...args, typed: typedOnly(typed) });
    say($("seckey-note"), done, true);
    await refreshRules();
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($("seckey-note"), describe(problem) || "Nothing changed.");
    else say($("seckey-note"), "");
  }
}

$("seckey-add").addEventListener("click", () => securityKeyAction("seckey_add", { backup: false }, "Add a security key",
  "Your keys open the lock first, then touch the new key when Windows asks. From then on it is touched every time the lock opens.", "Key added. It is asked every time the lock opens."));
$("seckey-backup").addEventListener("click", () => securityKeyAction("seckey_add", { backup: true }, "Add a backup key",
  "Your keys open the lock first (one of your security keys is touched), then touch the backup key when Windows asks. Keep it somewhere else.", "Backup key added."));
$("seckey-test").addEventListener("click", async () => {
  say($("seckey-note"), "Touch your key when Windows asks.", true);
  try {
    say($("seckey-note"), await invoke("seckey_test"), true);
  } catch (problem) {
    say($("seckey-note"), describe(problem) || "No key was used.");
  }
});
$("seckey-lost-button").addEventListener("click", async () => {
  try {
    await askKeys("Remove all security keys in 48 hours?",
      "After 48 hours, and 48 hours of Zcash blocks, every security key is removed and the lock opens with your other keys again. Any of your keys can cancel it before then. It finishes only on one of the built-in servers.",
      { action: "Start the 48 hours", danger: true, keys: false });
  } catch {
    return;
  }
  securityKeyAction("seckey_removal_start", {}, "Confirm it's you", "Your other keys (not a security key) confirm it's you.",
    "Started. All security keys are removed after 48 hours unless you cancel.");
});
$("seckey-removal-cancel").addEventListener("click", async () => {
  say($("seckey-note"), "Touch one of your keys when Windows asks.", true);
  try {
    await invoke("seckey_removal_cancel");
    say($("seckey-note"), "The removal is cancelled. Your keys stay.", true);
    await refreshRules();
  } catch (problem) {
    say($("seckey-note"), describe(problem) || "No key was used.");
  }
});

// Address book (Contacts.swift)
/// Long addresses in groups of four, so a swapped character stands out.
function grouped(address) { return address.replace(/(.{4})/g, "$1 ").trim(); }
function shortAddress(a) { return a.length > 20 ? `${a.slice(0, 10)}…${a.slice(-8)}` : a; }

let renaming = null;

function renderContacts() {
  const list = $("contacts-list");
  list.textContent = "";
  for (const contact of rules.contacts) {
    const row = document.createElement("div");
    row.className = "contact-row";
    const grow = document.createElement("span");
    grow.className = "grow";
    const name = document.createElement("span");
    name.textContent = contact.name;
    const addr = document.createElement("small");
    addr.textContent = shortAddress(contact.address);
    addr.title = contact.address;
    grow.append(name, addr);
    const rename = document.createElement("button");
    rename.type = "button";
    rename.textContent = "Rename";
    rename.addEventListener("click", () => openContactForm(contact));
    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "remove";
    remove.textContent = "Remove";
    remove.addEventListener("click", () => contactAction("contacts_remove", { address: contact.address },
      `Remove ${contact.name}?`, "The address is removed from the address book. Your keys are asked.", "Removed."));
    row.append(grow, rename, remove);
    list.append(row);
  }
  $("only-saved").checked = rules.only_saved;
  $("only-saved").disabled = rules.contacts.length === 0 && !rules.only_saved;
}

function openContactForm(contact = null) {
  renaming = contact;
  $("contact-form").hidden = false;
  $("contact-add").hidden = true;
  $("contact-name").value = contact ? contact.name : "";
  $("contact-address").value = contact ? contact.address : "";
  $("contact-address").disabled = !!contact;
  say($("contact-form-note"), "");
  $("contact-name").focus();
}

function closeContactForm() {
  renaming = null;
  $("contact-form").hidden = true;
  $("contact-add").hidden = false;
  $("contact-name").value = "";
  $("contact-address").value = "";
}

async function contactAction(command, args, title, text, done) {
  say($("contacts-note"), "");
  try {
    const typed = await askKeys(title, text, { action: "Continue" });
    say($("contacts-note"), "Follow the prompts from Windows.", true);
    await invoke(command, { ...args, typed: typedOnly(typed) });
    say($("contacts-note"), done, true);
    closeContactForm();
    await refreshRules();
    return true;
  } catch (problem) {
    if (problem && problem.message !== "cancelled") say($("contacts-note"), describe(problem) || "Nothing changed.");
    else say($("contacts-note"), "");
    return false;
  }
}

$("contact-add").addEventListener("click", () => openContactForm());
$("contact-cancel").addEventListener("click", closeContactForm);
$("contact-save").addEventListener("click", async () => {
  const name = $("contact-name").value.trim();
  const address = $("contact-address").value.trim();
  if (!name) return say($("contact-form-note"), "Give the address a name.");
  if (renaming) {
    await contactAction("contacts_rename", { address: renaming.address, name }, "Rename this address?", "Your keys are asked.", "Renamed.");
  } else {
    if (!address) return say($("contact-form-note"), "Paste the address.");
    await contactAction("contacts_add", { name, address }, `Save ${name}?`,
      `Check the address once more, in groups of four: ${grouped(address)}. Your keys are asked.`, "Saved.");
  }
});
$("only-saved").addEventListener("change", async (event) => {
  const on = event.target.checked;
  const ok = await contactAction("contacts_only_saved", { on },
    on ? "Only send to saved addresses?" : "Allow any address again?",
    on ? "From now on Lock it pays only addresses in your address book. Your keys are asked." : "Lock it can then pay any address again. Your keys are asked.",
    on ? "Only saved addresses can be used now." : "Any address can be used again.");
  if (!ok) event.target.checked = !on;
});

// Send: pick a saved address, or paste a payment request.
function renderSendSaved() {
  const box = $("send-saved");
  box.textContent = "";
  for (const contact of (rules && rules.contacts) || []) {
    const chip = document.createElement("button");
    chip.type = "button";
    chip.className = "chip";
    chip.textContent = contact.name;
    chip.title = contact.address;
    chip.addEventListener("click", () => { $("send-to").value = contact.address; noteSaved(); });
    box.append(chip);
  }
  noteSaved();
}

function noteSaved() {
  const to = $("send-to").value.trim();
  const saved = rules && rules.contacts.find((c) => c.address === to);
  for (const chip of $("send-saved").children) chip.classList.toggle("on", chip.title === to);
  $("send-saved-note").textContent = saved ? `✓ Saved as ${saved.name}`
    : rules && rules.only_saved ? "Only saved addresses can be used. Pick one above, or change the rule in Settings." : "";
}

$("send-to").addEventListener("input", async () => {
  const text = $("send-to").value.trim();
  if (!/^zcash:/i.test(text) && /[\s,;]/.test(text)) {
    // Several addresses pasted into the one-recipient field: the
    // several-recipients screen, a row each (the amount typed goes to each).
    try {
      const rows = await invoke("wallet_rows_from_text", { text, list: false });
      if (rows && rows.length > 1) {
        const amount = $("send-amount").value.trim();
        $("send-to").value = "";
        enterBatch(rows.map((r) => ({ ...r, amount: r.amount || amount })));
        return;
      }
    } catch (problem) {
      say($("send-message"), describe(problem));
      return;
    }
  }
  if (/^zcash:/i.test(text)) {
    try {
      const read = await invoke("wallet_read_request", { text });
      if (read.rows) {
        $("send-to").value = "";
        enterBatch(read.rows);
        say($("send-message"), "Filled in from the payment request. Check every row before sending.", true);
        return;
      }
      const request = read.single;
      $("send-to").value = request.address;
      if (request.amount) setSendMax(false);
      if (request.amount) $("send-amount").value = (request.amount / 1e8).toFixed(8).replace(/0+$/, "").replace(/\.$/, "");
      if (request.memo) $("send-memo").value = request.memo;
      say($("send-message"), "Filled in from the payment request. Check it before sending.", true);
    } catch (problem) {
      say($("send-message"), describe(problem));
    }
  }
  noteSaved();
});

// Activity › The lock
let activityTab = "payments";
$("tab-payments").addEventListener("click", () => { activityTab = "payments"; renderActivity(); });
$("tab-lock").addEventListener("click", () => { activityTab = "lock"; renderActivity(); });

async function renderLockLog() {
  const list = $("activity-list");
  const entries = await invoke("lock_log").catch(() => []);
  list.textContent = "";
  if (!entries.length) {
    const empty = document.createElement("li");
    empty.className = "empty";
    empty.textContent = "No changes to the lock yet.";
    list.append(empty);
    return;
  }
  for (const e of entries) {
    const line = document.createElement("li");
    const what = document.createElement("span");
    what.className = "what";
    what.textContent = e.text;
    const when = document.createElement("span");
    when.className = "when";
    when.textContent = new Date(e.at * 1000).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" });
    line.append(what, when);
    list.append(line);
  }
}

// How Zecky works: the Mac's chapters, as they are on Windows.
const CHAPTERS = [
  ["The lock", "A place to keep Zcash, not to spend it.", [
    "Receiving is always one click. Opening the lock to send takes a deliberate moment: the pause, your keys, and then Send.",
    "The lock closes again after a payment, or when you minimise Lock it.",
    "The line under your balance says how long your Zcash has been in the lock: “Locked for 3 weeks”. It is never a date, and nothing unlocks on a date.",
    "The ring around the lock fills towards your next milestone: 1 week, then every month of the first year, then every year. On the day you reach one, the ring glows softly.",
    "Click the line for highlights and milestones, each with its own name, from Locked at 1 week to Legend at 4 years.",
  ], [
    "The count starts at your first payment in after the lock was last empty. Sending, of any size, and receiving more do not reset it; only an empty lock does.",
    "It is worked out on this PC from your own payment history, with no timer stored. Without the history from before your first payment in (after a restore), the line says “Locked on this PC”.",
    "1 week, 1 year and every year after also engrave a fine line into the medallion. With every new Zcash block a light runs once around it.",
    "Milestones bring no notifications, badges or pop-ups.",
  ]],
  ["Receive and send", "Waiting times, fees and what can't be undone.", [
    "Receive gives you a shielded address: amount, sender and receiver are encrypted on the blockchain. It is safe to share; only your 24 words must stay secret. Its Transparent tab is only for senders that cannot pay a shielded address.",
    "Nothing leaves without a receipt first: who receives what, the network fee and what leaves the lock. A payment cannot be reversed once sent.",
  ], [
    "Zcash you receive can be used after 10 confirmations, your own change after 3. A block comes about every 25 seconds since the NU7 upgrade.",
    "Nothing is priced or signed until the newest blocks are checked, to within 3 blocks of the network. A payment built on an old view of the chain would expire before it arrives, so right after starting Lock it says it is still catching up. Older blocks, for a wallet just added, are checked in the background and do not hold up your other wallets; the wallet just added sends once its own blocks are checked, and until then its balance says it may grow. The Sync screen shows how many blocks are left.",
    "A payment that could not be delivered is kept, and Try again sends that same payment. Do not pay again meanwhile. If it is never delivered, it expires after about 40 blocks and nothing leaves the lock; Lock it then says so and lets it go.",
    "Paying a TEX address (tex1…) takes two steps, as the address asks: the Zcash goes to a temporary transparent address of this wallet, then on to the receiver. Activity shows them as “TEX payment” and “TEX payment · forwarding fee”. If only the first step went through, Lock it says so: the Zcash is on that temporary address, not lost.",
    "Sending to a transparent address is public: its amount and destination. A private note only goes to a shielded address.",    "The Zcash network moved to NU8 at block 3,685,000 (17 Dec 2026). Lock it knows NU8: it syncs, receives and sends as before, and Go Max runs through NU8 on its own node. A payment you receive can be sent on once the blocks up to it are checked. If the network ever moves to an upgrade Lock it doesn't know yet, syncing stops to stay safe until a Zecky update.",
  ]],
  ["Your 24 words", "They are your Zcash. Keep them on paper.", [
    "Your 24 words and birthday block restore the wallet in Lock it or any Zcash wallet. Whoever has them has your Zcash.",
    "On this PC they are sealed by the keys you chose (Windows Hello, a passphrase, a security key) and shown only when you ask, for at most 2 minutes.",
    "A viewing key shows everything in a wallet but can't spend. Showing it asks your keys first, and sharing it can't be undone.",
  ], [
    "They are made on this PC from the system's secure random generator (256 bits). After you write them down, Lock it asks for three of them back.",
    "They are opened only to sign a payment or to show them to you, and let go straight after the lock closes. They are never written to a log or sent anywhere.",
    "To remove everything, use Settings › Security › Erase everything.",
  ]],
  ["Keys to the lock", "Checks before Zcash leaves. You choose.", [
    "The keys are chosen when the wallet is made: This PC (Windows Hello), a passphrase, and a security key. Every key you chose is needed. A six-digit Zecky code can be added on top. After 3 wrong codes or passphrases in a row, each try waits longer (30 seconds up to an hour), by the clock and by Zcash blocks, so changing this PC's clock does not shorten it.",
    "Really open the lock? adds a pause with a reminder. Showing your 24 words, the viewing key, and erasing or removing any wallet (also a Seal it or watch wallet) always ask your keys. Making a key stricter goes straight through; weakening one asks you first.",
  ], [
    "Windows Hello keeps its key in this PC's security chip (TPM) and asks for your face, fingerprint or PIN.",
    "A security key, such as a YubiKey, signs a fresh challenge each time and Lock it checks the signature itself; nothing goes over the internet. It always comes together with Windows Hello or a passphrase.",
    "With a time lock, opening has to be asked for 24 hours, 3 or 7 days ahead. In an emergency, Break the glass opens straight away and stays on record. The time lock is sealed inside the lock itself, so it cannot be removed by editing files. It does not stop someone who has your 24 words.",
    "The wait counts twice: by the clock and by the Zcash blocks made since you asked (one about every 25 seconds). Moving this PC's clock forward opens nothing; until Lock it knows the network's height, the lock stays closed. Blocks count from the built-in servers or your own Go Max node; on a server you added yourself, they count no faster than this PC's clock. Shortening or switching off the time lock waits the same way.",
    "Every change is listed in Activity › The lock.",
    "A wallet paired from a signing phone (Cupcake or Seal it) is followed here with its viewing key only: payments are signed on the phone, and nothing that can spend is on this PC. Seal it signs and this PC makes the proofs; Cupcake makes the proofs itself, and Lock it checks them and the signatures before anything is sent, and only for the payment it built.",
  ]],
  ["Private by default", "Amounts, senders and addresses stay hidden.", [
    "Receive shows a shielded address, so amounts, senders and receivers stay private on the blockchain.",
    "For a sender that cannot pay a shielded address, such as some exchanges, Receive has a Transparent tab with the wallet's transparent address. What arrives there is public until you lock it in; Lock it asks you to as soon as it arrives.",
  ], [
    "Zcash that arrives on a transparent address is locked in with one step, with your keys. A transparent address works like Bitcoin: its payments are visible to everyone until you lock them in. Lock it never pays from it except to lock it in.",
    "The Transparent tab shows the same address each time, as on Lock it iPhone and Mac, so payments to it can be linked to each other. Use it only when the shielded address is not accepted.",
  ]],
  ["For business", "Pay several recipients, watch a wallet, export.", [
    "Pay several recipients pays up to 50 people in one transaction: all of them, or none. Type them, pick them from the address book, paste many addresses at once, or import a list (address, amount in ZEC, note). Every row is checked, and the receipt shows each one with its amount and note before anything is sent.",
    "Watch a wallet from its viewing key, such as your shop's: Lock it shows its balance, payments and memos, and can never spend from it. Receive shows its shielded address only.",
    "Export CSV saves every payment of a wallet for your bookkeeping: date, direction, amount, fee, status, block, memo and transaction ID.",
  ], [
    "A viewing key sees every payment in and out, past and future, and cannot be taken back once shared. Settings › Business shows it as text and as a QR code, after your keys, and hides Lock it's window from screenshots and screen sharing while it shows.",
    "Adding a wallet with an older start checks those older blocks in the background. Your other wallets stay up to date and can send meanwhile; payments found in old blocks go to Activity without a message.",
    "In the CSV, amounts are in ZEC with 8 decimals, times are this PC's local time with its offset, and a memo never runs as a spreadsheet formula. A payment to several recipients has a row for each, with the fee on the first, and the same transaction ID. The file is not encrypted: keep it where you keep your books.",
    "A payment request for several recipients (ZIP 321) opens the same screen. Lock it rebuilds it from the rows it checked, so what the receipt shows is what is paid; if it would need more than one transaction, it is refused instead of paid in part.",
    "Activity shows such a payment as one line, Sent to 3 recipients; its details open to every recipient. Their order may differ from yours: a shielded transaction shuffles its outputs on purpose.",
    "Several recipients are paid with Lock it's own key. TEX addresses take two steps, so they are paid one at a time.",
  ]],
  ["Go Max", "Your own Zcash node, inside Lock it.", [
    "Go Max runs a Zcash node in Lock it on this PC. It checks the blocks itself and keeps only recent blocks in full. When it is up to date, Lock it reads the chain from it instead of a server.",
    "It needs about 30 GB free to start and uses about 15 to 22 GB. The first check takes from about 14 hours to a few days, depending on the computer; older laptops and hard drives are the slow end. While it runs, the Go Max page shows when it should be done, with the slow 2022–23 spam years (blocks 1,710,000 to 2,100,000) counted in.",
    "The first check downloads the whole chain once, about 350 GB, so use a connection without a data limit. Every block is checked on this PC first, then old block data is removed. The Go Max page shows what was downloaded, kept, removed and uploaded, counted on this PC only.",
  ], [
    "Until the node is up to date, Lock it keeps using your server, also after a restart or a long sleep while the node catches up. When a wallet still has older blocks to check, Lock it reads those from your server.",
    "Each version of the node follows the chain up to a fixed block, set by its makers, a few weeks after it comes out. A Lock it update brings the next version before then. The Go Max page says up to which block.",
    "Go Max is private. The node connects to other Zcash nodes on the internet, like every node, and passes new blocks and transactions on to them; they see this PC's internet address, never your wallet, addresses or balance. It accepts no connections from outside, so this PC is never announced as a Zcash node. To help the network more, Zecky Rock it runs a full node on an Umbrel at home, always on.",
    "It runs while Lock it is open. While it catches up, Lock it keeps the PC from sleeping (the screen may still turn off). With “Only sync while plugged in” on a laptop, catching up waits for the charger, while a node that is up to date keeps running on battery. When the node pauses, stops or falls behind, Lock it reads from your server meanwhile and the status line says so; with “Stay on my node” on, the wallet waits for the node instead. Only blocks older than the node keeps (after a restore, say) still come from your server: a pruned node no longer has them. Its files live in %LOCALAPPDATA%\\app.zecky.lockit\\go-max, or on the drive you choose in “Check this computer and drive”: Lock it recommends an SSD with room to spare.",
    "Before the first start, Lock it checks this PC's free space, memory, drive, power and whether the connection is metered. The check is read from Windows on this PC; nothing is sent.",
    "Go Max's wallet service logs only warnings, so its log holds no addresses. To find a fault, start Lock it once with --go-max-detailed-logs: that launch logs more, the next one does not. Nothing is remembered.",
  ]],
  ["What others can see", "The server.", [
    "Lock it talks to one Zcash server (zec.rocks by default) over an encrypted connection. The server sees this PC's internet address. Like every light wallet, Lock it also asks it about your transparent address, so the server can see what that address holds. For your shielded Zcash, Lock it downloads every block and finds your payments on this PC, so the server cannot tell which payments are yours. It never sees your words or what your shielded Zcash holds. Your own node (Go Max or Rock it) keeps all of this on your own hardware. Choosing another server asks your keys first.",
  ], [
    "Payments you send leave over Tor, each on its own connection, to two public Zcash servers, never the one Lock it reads from: they see a payment arriving from Tor, not this PC's internet address. If Tor cannot connect, the payment waits and you are told. You can switch this off in Settings › Network; that asks your keys first, and warns you while a payment still waits for Tor. The switch, like the pause of \"Really open the lock?\", is kept inside the lock, so another program on this PC cannot change it.",
    "With Go Max up to date, Lock it uses no server at all for reading: it reads the chain from its own node on this PC.",
    "Value is off unless you choose a currency. Then, about every 15 minutes, Lock it asks two price sources picked at random (CoinPaprika, Kraken, Coinbase, CoinGecko) and shows a price only when they agree within 2%. The last agreed price stays, with its age once it is older than an hour. While payments go over Tor (the default), the price does too, each source on a connection of its own, so no source sees this PC's internet address; every Lock it asks the same question, so the currency you chose is not revealed either.",
    "Check for updates (Settings › About) asks GitHub for the newest version, only when you press it: GitHub sees this PC's internet address. Lock it never checks by itself and never downloads an update.",
  ]],
  ["On this PC", "Where your data lives.", [
    "Your history (amounts and dates, never the words) is kept in %LOCALAPPDATA%\\app.zecky.lockit. Keep BitLocker or device encryption on so the whole disk is encrypted as well.",
    "Lock it uses the camera only while you scan a code; the camera's light shows it, and you can take camera access away in Windows Settings › Privacy & security › Camera.",
  ], [
    "Keys, proofs, signatures and payments are made by librustzcash, the Zcash developers' own core (NU7 releases), in the same versions as the Zecky engine.",
    "The Sapling parameter files (about 50 MB) come with the app, checked against the Zcash developers' published fingerprints. Lock it never downloads them.",
  ]],
  ["What Zecky never does", "No account, no tracking.", [
    "No account, no analytics, no tracking, no ads. Lock it never sends your words, balance or history anywhere.",
  ], []],
];

(function buildChapters() {
  const box = $("chapters");
  for (const [title, summary, essentials, more] of CHAPTERS) {
    const chapter = document.createElement("div");
    chapter.className = "chapter";
    const head = document.createElement("button");
    head.type = "button";
    head.className = "chapter-head";
    const t = document.createElement("strong");
    t.textContent = title;
    const sm = document.createElement("span");
    sm.textContent = summary;
    head.append(t, sm);
    const body = document.createElement("div");
    body.className = "chapter-body";
    body.hidden = true;
    for (const text of essentials) {
      const p = document.createElement("p");
      p.textContent = text;
      body.append(p);
    }
    if (more.length) {
      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.className = "link-gold small-link";
      toggle.textContent = "More detail";
      const box2 = document.createElement("div");
      box2.className = "more";
      box2.hidden = true;
      for (const text of more) {
        const p = document.createElement("p");
        p.textContent = text;
        box2.append(p);
      }
      toggle.addEventListener("click", () => { box2.hidden = !box2.hidden; toggle.textContent = box2.hidden ? "More detail" : "Less"; });
      body.append(toggle, box2);
    }
    head.addEventListener("click", () => { body.hidden = !body.hidden; });
    chapter.append(head, body);
    box.append(chapter);
  }
})();

// ---------- Go Max ----------

const nodeRing = $("node-ring");
const ringProgress = $("ring-progress");
const nodePercent = $("node-percent");
const nodeState = $("node-state");
const nodeLead = $("node-lead");
const nodeFacts = $("node-facts");
const nodeMessage = $("node-message");
const nodeToggle = $("node-toggle");
const LEAD_OFF = "Your own Zcash node, on this PC. It needs about 30 GB free; the first check takes from about 14 hours to a few days, depending on the computer.";

let watchTimer = null;
let lastView = null;

function gigabytes(bytes) { return bytes > 0 ? `${(bytes / 1e9).toFixed(1)} GB` : "Nothing yet"; }

function setRing(state, fraction) {
  nodeRing.dataset.state = state;
  ringProgress.setAttribute("stroke-dasharray", `${Math.max(0, Math.min(100, fraction * 100))} 100`);
}

function setSwitch(on) {
  nodeToggle.classList.toggle("on", on);
  $("gm-label").textContent = on ? "GO MAX IS ON" : "SWITCH ON";
  $("gm-glyph").innerHTML = GLYPHS[on ? "power" : "node"];
}

// The words of Lock it Mac build 6.
const GM_WORDS = {
  stoppedWhileStarting: "The node stopped while starting. Your wallet is fine: Lock it reads from its server meanwhile.",
  tryingAgain: "Trying again in half a minute…",
  pausedOnBattery: "Paused while on battery. Go Max carries on when the charger is connected; Lock it reads from its server meanwhile.",
  notConnected: "Not connected to other Zcash nodes · check this PC's internet connection. Some networks (office, hotel, guest Wi-Fi) block Zcash nodes. A second Zcash node on the same internet connection, such as Rock it, may also be taking the peers.",
  stillNotWorking: "Quit Lock it and open it again. If the node still stops, click \"Remove node and its data…\" below and switch Go Max on: it starts over. To help us, send the node's log with your feedback.",
};

let noPeersSince = 0;

/// The server Lock it reads from while Go Max catches up: the one chosen in
/// Settings › Network, or zec.rocks when that is Go Max itself (it is not
/// up to date yet). Never Go Max's own 127.0.0.1 address (Acer, 1 Dec).
function chosenServerLabel() {
  const server = overview && overview.settings && overview.settings.server;
  if (!server || ["127.0.0.1", "localhost", "::1"].includes(String(server[0]).toLowerCase())) return "zec.rocks";
  return server[1] === 443 ? server[0] : `${server[0]}:${server[1]}`;
}

function showNote(id, text) {
  $(id).hidden = !text;
  $(id).textContent = text || "";
}
/// This node version's last block: a quiet line on the page (as Lock it Mac), and at the
/// stop the choice between the server and waiting (never switched silently).
/// The node's short break around its stop (owner's plan, 4 Dec): the calm
/// line, the question once, the pause, or reading from a public server.
function renderSupport(view) {
  const support = view.support;
  const box = $("gm-choice");
  const phase = support && support.go_max_on ? support.break_phase : "before";
  const answer = support ? support.break_allowed : null;
  let line = support && support.text;
  box.hidden = true;
  if (phase === "switch" && answer === true) {
    line = "Using a public server until your node update. Sending stays over Tor.";
  } else if (phase === "switch") {
    line = support.paused_text;
    box.hidden = false;
    $("gm-choice-text").textContent = "Lock it can read from a public server until then; sending stays over Tor. Nothing switches without you.";
    $("gm-use-server").textContent = "Use a public server until then";
    $("gm-use-server").hidden = false;
    $("gm-wait").hidden = true;
  } else if (phase === "ask" && answer === null) {
    box.hidden = false;
    $("gm-choice-text").textContent = support.break_question;
    $("gm-use-server").textContent = "Allow";
    $("gm-use-server").hidden = false;
    $("gm-wait").hidden = false;
  }
  showNote("gm-support", line);
}

async function answerBreak(choice) {
  await invoke("go_max_break_choice", { choice }).catch((p) => say(nodeMessage, describe(p)));
  refreshGoMax();
}

/// The data overview: counted on this PC from the node's own counters.
function renderData(data) {
  $("gm-data").hidden = !data;
  if (!data) return;
  const gb = (bytes) => `${(bytes / 1e9).toFixed(1)} GB`;
  $("data-down").textContent = gb(data.downloaded);
  $("data-kept").textContent = gb(data.kept);
  $("data-removed").textContent = gb(data.removed);
  $("data-up").textContent = gb(data.uploaded);
}

/// The expected end of the first check: measured on this PC, the spam
/// years weighed in. Rounded, because it is an estimate.
function renderFinish(view) {
  const running = !!view.spam_line;
  $("fact-finish-row").hidden = !running;
  if (!running) return;
  if (!view.finish_at) { $("fact-finish").textContent = "Measuring speed…"; return; }
  const left = view.finish_at - Date.now() / 1000;
  const step = left > 3 * 3600 ? 3600 : 600;
  const at = Math.round(view.finish_at / step) * step;
  $("fact-finish").textContent = left < 600 ? "In a few minutes" : `About ${dateTime(at)}`;
}

function renderGoMax(view) {
  lastView = view;
  nodeMessage.textContent = "";
  nodeToggle.disabled = false;
  setSwitch(view.state === "on" || view.state === "starting");
  showNote("gm-reading", view.reading_note);
  showNote("gm-quiet", view.wallet_quiet);
  showNote("gm-unsettled", view.unsettled);
  showNote("gm-spam", view.spam_line);
  renderFinish(view);
  renderData(view.data);
  renderSupport(view);
  const stopped = view.state === "off" && (view.stopped_while_starting || view.retrying);
  $("gm-stopped").hidden = !stopped;
  if (stopped) {
    $("gm-stopped-text").textContent = view.retrying ? GM_WORDS.tryingAgain : GM_WORDS.stoppedWhileStarting;
    $("gm-stopped-actions").hidden = !!view.retrying;
    $("gm-still").textContent = GM_WORDS.stillNotWorking;
    if (view.retrying) $("gm-still").hidden = true;
  }
  $("gm-remove").hidden = !(view.state === "off" && view.has_data && !view.retrying);
  if (view.state === "off" && view.paused) {
    setSwitch(true);
    setRing("off", 0);
    nodePercent.textContent = "";
    nodeState.textContent = "Paused";
    nodeLead.textContent = GM_WORDS.pausedOnBattery;
    nodeFacts.hidden = true;
    return;
  }
  if (view.state === "off") {
    setRing("off", 0);
    nodePercent.textContent = "";
    nodeState.textContent = "Off";
    nodeLead.textContent = LEAD_OFF;
    nodeFacts.hidden = true;
    nodeToggle.disabled = !view.installed || !!view.retrying;
    if (!view.installed) say(nodeMessage, "This build has no node programs inside.", true);
    // The calm line replaces the generic problem while it shows.
    else if (view.problem && !stopped) say(nodeMessage, view.problem);
    return;
  }
  if (view.state === "starting" || view.state === "stopping") {
    setRing(view.state, 1);
    nodePercent.textContent = "";
    const moving = view.state === "starting" && (view.step || "").startsWith("Moving");
    nodeState.textContent = moving ? "Moving" : view.state === "starting" ? "Starting" : "Stopping";
    nodeLead.textContent = view.state === "starting" ? `${view.step}.` : "Letting the node finish its work.";
    nodeFacts.hidden = true;
    nodeToggle.disabled = true;
    return;
  }
  const status = view.status;
  nodeFacts.hidden = !status;
  if (!status) {
    setRing("on", 0);
    nodePercent.textContent = "";
    nodeState.textContent = "On";
    nodeLead.textContent = "The node is not answering right now.";
    return;
  }
  const { network: netHeight, fraction: f, caughtUp } = nodeProgress(status);
  const fraction = netHeight > 0 ? f : status.progress;
  setRing("on", caughtUp ? 1 : fraction);
  nodePercent.textContent = caughtUp ? "" : `${Math.floor(fraction * 100)}%`;
  // No other Zcash nodes for a minute: say so plainly (Wi-Fi gone, or a
  // network that blocks Zcash nodes), as on the Mac.
  if (status.peers === 0) { if (!noPeersSince) noPeersSince = Date.now(); } else noPeersSince = 0;
  const disconnected = noPeersSince && Date.now() - noPeersSince > 60000;
  const own = ((overview && overview.sync && overview.sync.server) || "").startsWith("your own node");
  const behind = netHeight > 0 ? Math.max(0, netHeight - status.height) : 0;
  if (disconnected) {
    nodeState.textContent = "Not connected";
    nodeLead.textContent = GM_WORDS.notConnected;
  } else if (status.peers === 0 && status.height === 0) {
    nodeState.textContent = "Waiting";
    nodeLead.textContent = "Looking for other Zcash nodes. Check that this PC is online.";
  } else if (caughtUp) {
    nodeState.textContent = "Up to date";
    nodeLead.textContent = own
      ? "Every block checked on this PC. Lock it reads from your own node."
      : `Lock it still reads the chain from ${chosenServerLabel()}. It moves to this node by itself once the node has stayed at the newest block for half a minute.`;
  } else if (status.progress >= 0.999 && behind > 0 && behind < 2000) {
    nodeState.textContent = "A little behind";
    nodeLead.textContent = `${numbers.format(behind)} block${behind === 1 ? "" : "s"} to catch up. Lock it reads from ${chosenServerLabel()} meanwhile.`;
  } else {
    nodeState.textContent = "Catching up";
    nodeLead.textContent = `Checking every block since Canopy (2020). You can keep using this PC; Lock it reads from ${chosenServerLabel()} until the node has caught up.`;
  }
  const network = netHeight > 0 ? ` of ${numbers.format(netHeight)}` : "";
  $("fact-height").textContent = `${numbers.format(status.height)}${network}`;
  $("fact-peers").textContent = numbers.format(status.peers);
  $("fact-wallet").textContent = view.wallet_ready ? "Ready" : view.wallet_note ? "Waiting for the node" : "Waiting for blocks";
  $("fact-wallet").title = view.wallet_note || "";
  $("fact-disk").textContent = gigabytes(status.size_on_disk);
  const ONION_WORDS = { starting: "Connecting to Tor", reachable: "Ready", degraded: "Ready, partly", unreachable: "Not reachable right now" };
  $("fact-onion-rows").hidden = !view.onion && !view.onion_problem;
  if (view.onion) {
    $("fact-onion").textContent = ONION_WORDS[view.onion.state] || view.onion.state;
    $("fact-onion-address").textContent = view.onion.address;
  } else {
    $("fact-onion").textContent = view.onion_problem ? "Not available" : "Off";
    $("fact-onion-address").textContent = view.onion_problem || "";
  }
}

$("gm-try-again").addEventListener("click", async () => {
  try { await invoke("go_max_try_again"); } catch (problem) { say(nodeMessage, describe(problem)); }
  refreshGoMax();
});
$("gm-still-toggle").addEventListener("click", () => {
  const still = $("gm-still");
  still.hidden = !still.hidden;
  $("gm-still-toggle").textContent = still.hidden ? "Still not working?" : "Less";
});
$("gm-remove").addEventListener("click", async () => {
  try {
    await askKeys("Remove the node and its data?", "Go Max starts over at the next switch-on: the first check takes from about 14 hours to a few days again. Your wallet is not touched.", { danger: true, action: "Remove", keys: false });
    await invoke("go_max_remove_data");
    refreshGoMax();
  } catch (problem) {
    const text = describe(problem);
    if (text && text !== "cancelled") say(nodeMessage, text);
  }
});
$("gm-use-server").addEventListener("click", () => answerBreak("allow"));
$("gm-wait").addEventListener("click", () => answerBreak("not_now"));

async function refreshGoMax() {
  refreshPowerOption();
  try {
    renderGoMax(await invoke("go_max_view"));
  } catch (problem) {
    nodeMessage.textContent = describe(problem);
  }
}

function startWatching() {
  if (watchTimer) return;
  refreshGoMax();
  watchTimer = setInterval(refreshGoMax, 3000);
}

function stopWatching() {
  clearInterval(watchTimer);
  watchTimer = null;
}

const GLYPHS = {
  node: '<circle class="solid" cx="12" cy="5" r="2.6"/><circle class="solid" cx="5" cy="18" r="2.6"/><circle class="solid" cx="19" cy="18" r="2.6"/><path d="M12 5 5 18h14z"/>',
  seal: '<path d="M12 2.5l2.4 1.8 3-.2.9 2.8 2.5 1.7-1 2.9 1 2.8-2.5 1.7-.9 2.9-3-.2L12 21.5l-2.4-1.8-3 .2-.9-2.9-2.5-1.7 1-2.8-1-2.9 2.5-1.7.9-2.8 3 .2z"/><path d="m8.5 12 2.3 2.3 4.7-4.7"/>',
  warn: '<path d="M12 6v8"/><circle class="solid" cx="12" cy="18" r="1.4"/>',
  power: '<path d="M12 3v8"/><path d="M6.6 6.6a7.5 7.5 0 1 0 10.8 0"/>',
};

/// The network's height: the wallet's server knows it best; the node's own
/// estimate runs ahead while it is far behind.
function networkHeight(status) {
  // The newest height anyone told Lock it: the wallet's server, the node's
  // headers from its peers, the node itself. Never below the node, so the
  // page can't say "3,583,364 of 3,583,363".
  const known = (overview && overview.balance && overview.balance.chain_tip) || 0;
  const seen = status ? Math.max(status.headers || 0, status.height || 0) : 0;
  const best = Math.max(known, seen);
  return best > 0 ? best : status && status.estimated_height > 0 ? status.estimated_height : 0;
}

function nodeProgress(status) {
  const network = networkHeight(status);
  if (!status || network <= 0) return { network, fraction: 0, caughtUp: false };
  const caughtUp = status.height + 10 >= network;
  return { network, fraction: Math.min(1, status.height / network), caughtUp };
}

/// Where the coin sits on the home screen's Go Max button: as the switch
/// in Settings › Go Max, right while Go Max is on (or starting), left while
/// it is off (Lock it Mac's coinOnRight). A click only opens the page.
function coinOnRight(view) {
  return Boolean(view) && (view.state === "on" || view.state === "starting");
}

async function refreshCoin() {
  let view;
  try { view = await invoke("go_max_view"); } catch { return; }
  const right = coinOnRight(view);
  const coinButton = $("go-max-coin");
  if (coinButton.classList.contains("on-right") !== right) {
    coinButton.classList.toggle("on-right", right);
    coinButton.classList.remove("slid");
    void coinButton.offsetWidth;
    coinButton.classList.add("slid");
  }
  goMaxReady = view.state === "on" && !!view.wallet_ready && !!view.status && nodeProgress(view.status).caughtUp;
  const button = $("go-max-coin");
  const coin = $("coin");
  const sub = $("coin-sub");
  const badge = $("coin-badge");
  let glyph = "node";
  let text = "Run your own node";
  let tone = "";
  let checking = false;
  let fraction = 0;
  badge.hidden = true;
  badge.className = "coin-badge";
  if (view.state === "on" && view.status) {
    const { fraction: f, caughtUp } = nodeProgress(view.status);
    fraction = f;
    if (view.wallet_quiet) {
      text = "No new blocks · check connection"; tone = "gold"; badge.hidden = false; badge.classList.add("gold");
    } else if (caughtUp && view.wallet_ready) {
      glyph = "seal"; text = "Your own node"; tone = "green"; badge.hidden = false;
    } else if (view.status.peers === 0) {
      text = "Not connected · check connection"; tone = "gold"; checking = true; badge.hidden = false; badge.classList.add("gold");
    } else {
      text = caughtUp ? "Almost there" : `Checking · ${Math.floor(f * 100)}%`; checking = true;
    }
  } else if (view.state === "on") {
    text = "Starting"; checking = true;
  } else if (view.state === "starting") {
    text = "Starting"; checking = true;
  } else if (view.state === "stopping") {
    text = "Stopping";
  } else if (view.paused) {
    text = "Paused · on battery"; tone = "gold"; badge.hidden = false; badge.classList.add("gold");
  } else if (view.support && view.support.go_max_on && view.support.break_phase === "switch") {
    text = view.support.break_allowed ? "Short break · public server" : "Short break · until its update"; tone = "gold"; badge.hidden = false; badge.classList.add("gold");
  } else if (view.support && view.support.state && view.support.state.state === "ended") {
    glyph = "warn"; text = "Needs an update"; tone = "gold"; badge.hidden = false; badge.classList.add("gold");
  } else if (view.stopped_while_starting || view.retrying) {
    glyph = "warn"; text = view.retrying ? "Trying again" : "Stopped while starting"; tone = "gold"; badge.hidden = false; badge.classList.add("gold");
  } else if (view.problem) {
    glyph = "warn"; text = "Stopped · open to see why"; tone = "red"; badge.hidden = false; badge.classList.add("red");
  }
  $("coin-glyph").innerHTML = GLYPHS[glyph];
  sub.textContent = text;
  sub.className = `coin-sub ${tone}`;
  coin.classList.toggle("checking", checking);
  $("coin-ring").setAttribute("stroke-dasharray", `${Math.max(3, fraction * 100)} 100`);
  button.classList.toggle("inviting", view.state === "off" && !view.problem);
}

if (listen) listen("go-max", () => { if (!$("sheet-gomax").hidden) refreshGoMax(); });

nodeToggle.addEventListener("click", async () => {
  const on = lastView && (lastView.state === "on" || lastView.paused);
  // The first switch-on shows the check of this PC first.
  if (!on) {
    const prefs = await invoke("go_max_prefs").catch(() => ({ checked: true }));
    if (!prefs.checked) return showComputerCheck(true);
  }
  nodeToggle.disabled = true;
  try {
    await invoke(on ? "go_max_stop" : "go_max_start");
  } catch (problem) {
    say(nodeMessage, describe(problem));
  }
  refreshGoMax();
});

// ---------- Before you start Go Max: a local check of this PC ----------

let pcCheckStarts = false;

function pcLine(mark, text) {
  const li = document.createElement("li");
  const m = document.createElement("span");
  m.className = `pc-mark ${mark}`;
  m.textContent = mark === "ok" ? "✓" : mark === "stop" ? "✕" : "!";
  const t = document.createElement("span");
  t.textContent = text;
  li.append(m, t);
  return li;
}

/// The check: disk space blocks a start; everything else only informs.
async function showComputerCheck(starting) {
  let c;
  try { c = await invoke("go_max_check_computer"); } catch (problem) { say(nodeMessage, describe(problem)); return; }
  const lines = $("pc-lines");
  lines.replaceChildren();
  lines.append(c.enough_space
    ? pcLine("ok", `Free space: ${numbers.format(c.free_gb)} GB (Go Max needs about ${c.needed_gb} GB).`)
    : pcLine("stop", `Not enough free space: ${numbers.format(c.free_gb)} GB free, about ${c.needed_gb} GB needed. Free up space on this drive, then try again.`));
  if (c.memory_gb) {
    lines.append(c.low_memory
      ? pcLine("warn", `Memory: ${c.memory_gb} GB. This PC may feel slow during the first check; it is fine after.`)
      : pcLine("ok", `Memory: ${c.memory_gb} GB.`));
  }
  if (c.disk === "ssd") lines.append(pcLine("ok", "Drive: SSD."));
  else if (c.disk === "hdd") lines.append(pcLine("warn", "Drive: hard drive. The first check can take several days."));
  lines.append(c.metered
    ? pcLine("warn", `Data: this connection is metered. The first sync downloads about ${c.download_gb} GB; better to use one without a data limit.`)
    : pcLine("ok", `Data: the first sync downloads about ${c.download_gb} GB. Use a connection without a data limit.`));
  if (c.has_battery) {
    lines.append(!c.on_battery
      ? pcLine("ok", "Plugged in.")
      : c.has_node_data
        ? pcLine("ok", "On battery. Catching up waits for the charger; up to date, the node keeps running.")
        : pcLine("warn", "On battery: plug in to sync."));
  }
  await renderDrives(starting);
  pcCheckStarts = starting && lastView && lastView.state === "off" && !lastView.paused;
  $("pc-start").hidden = !pcCheckStarts && !(lastView && lastView.state === "off" && !lastView.paused);
  $("pc-start").disabled = !c.enough_space;
  $("pc-not-now").textContent = $("pc-start").hidden ? "Close" : "Not now";
  $("pc-check").hidden = false;
}

/// Where to keep the node: this PC's internal drives, one recommended. The
/// place changes only while Go Max is off; with data already there, the
/// owner chooses to move it or start fresh.
let movingTo = null;
async function renderDrives(starting) {
  let choice;
  try { choice = await invoke("go_max_drives"); } catch { $("pc-where").hidden = true; return; }
  $("pc-where").hidden = false;
  $("pc-move").hidden = true;
  movingTo = null;
  const box = $("pc-drives");
  box.replaceChildren();
  for (const d of choice.drives) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "pc-drive" + (d.current ? " on" : "");
    b.setAttribute("role", "radio");
    b.setAttribute("aria-checked", d.current ? "true" : "false");
    b.disabled = choice.running || (!d.fits && !d.current);
    const kind = d.disk === "ssd" ? "SSD" : d.disk === "hdd" ? "Hard drive" : "Drive";
    const name = document.createElement("span");
    name.className = "pc-drive-name";
    name.textContent = `${d.root.replace(/\\$/, "")}${d.label ? ` ${d.label}` : ""}`;
    const facts = document.createElement("span");
    facts.className = "pc-drive-facts";
    facts.textContent = d.fits || d.current ? `${kind} · ${numbers.format(d.free_gb)} GB free` : `${kind} · ${numbers.format(d.free_gb)} GB free · not enough space`;
    b.append(name, facts);
    if (d.recommended) {
      const tag = document.createElement("span");
      tag.className = "pc-drive-tag";
      tag.textContent = "Recommended";
      b.append(tag);
    }
    b.addEventListener("click", () => chooseDrive(d, choice, starting));
    box.append(b);
  }
  const note = $("pc-where-note");
  const rec = choice.drives.find((d) => d.recommended);
  if (choice.running) {
    note.textContent = "Switch Go Max off to change where the node is kept.";
  } else if (rec) {
    note.textContent = rec.disk === "ssd"
      ? "Recommended: an SSD with room to spare. A node checks blocks fastest there."
      : "Recommended: the drive with the most room. An SSD would be faster, if this PC has one with space.";
  } else {
    note.textContent = "No drive has about 30 GB free. Free up space on one of them first.";
  }
  note.hidden = false;
}

async function chooseDrive(d, choice, starting) {
  if (d.current || choice.running) return;
  const here = choice.drives.find((x) => x.current);
  if (choice.data_gb > 0) {
    movingTo = d.root;
    $("pc-move-text").textContent = `The node's data (${choice.data_gb.toFixed(1)} GB) is on ${here ? here.root.replace(/\\$/, "") : "this PC"}. Move it: it is copied to ${d.root.replace(/\\$/, "")} and checked, then the old copy is removed, and the node carries on where it was. Start fresh: the old data is removed, and the first check starts again on ${d.root.replace(/\\$/, "")}.`;
    $("pc-move").hidden = false;
    return;
  }
  try { await invoke("go_max_set_data_drive", { root: d.root, mode: "fresh" }); } catch (problem) { say(nodeMessage, describe(problem)); }
  showComputerCheck(starting && pcCheckStarts);
}

async function applyMove(mode) {
  if (!movingTo) return;
  const root = movingTo;
  movingTo = null;
  try {
    await invoke("go_max_set_data_drive", { root, mode });
  } catch (problem) { say(nodeMessage, describe(problem)); }
  if (mode === "move") { $("pc-check").hidden = true; refreshGoMax(); }
  else showComputerCheck(pcCheckStarts);
}
$("pc-move-it").addEventListener("click", () => applyMove("move"));
$("pc-fresh").addEventListener("click", () => applyMove("fresh"));

$("pc-start").addEventListener("click", async () => {
  $("pc-check").hidden = true;
  await invoke("go_max_checked").catch(() => {});
  nodeToggle.disabled = true;
  try { await invoke("go_max_start"); } catch (problem) { say(nodeMessage, describe(problem)); }
  refreshGoMax();
});
$("pc-not-now").addEventListener("click", async () => {
  $("pc-check").hidden = true;
  await invoke("go_max_checked").catch(() => {});
});
$("gm-check-link").addEventListener("click", () => showComputerCheck(false));
$("gm-private-more").addEventListener("click", () => {
  const why = $("gm-why");
  why.hidden = !why.hidden;
  $("gm-private-more").textContent = why.hidden ? "What is this?" : "Less";
});
$("gm-stay").addEventListener("change", async () => {
  await invoke("go_max_set_stays_on_node", { on: $("gm-stay").checked }).catch(() => {});
  refreshPowerOption();
});
$("gm-plugged").addEventListener("change", async () => {
  await invoke("go_max_set_plugged_in_only", { on: $("gm-plugged").checked }).catch(() => {});
  refreshGoMax();
});

async function refreshPowerOption() {
  const prefs = await invoke("go_max_prefs").catch(() => null);
  if (!prefs) return;
  $("gm-plugged-row").hidden = !prefs.has_battery && !prefs.plugged_in_only;
  $("gm-plugged").checked = !!prefs.plugged_in_only;
  $("gm-stay").checked = !!prefs.stays_on_node;
  $("gm-stay-note").textContent = prefs.stays_on_node
    ? "When the node pauses, stops or falls behind, the wallet waits for it; nothing new shows until the node is back. Only blocks older than the node keeps still come from your server, as after a restore."
    : "When the node pauses, stops or falls behind, the wallet reads from your server meanwhile, and the status line says so.";
}

$("go-max-coin").addEventListener("click", () => openSheet("gomax"));

// ---------- Before you start, and the tour (as on Lock it Mac) ----------

let firstRun = { terms_accepted: false, tour_seen: true };

$("terms-read").addEventListener("click", () => invoke("open_page", { page: "terms" }).catch(() => {}));
$("terms-privacy").addEventListener("click", () => invoke("open_page", { page: "privacy" }).catch(() => {}));
$("terms-accept").addEventListener("click", async () => {
  try {
    await invoke("terms_accept");
    firstRun.terms_accepted = true;
    await start();
  } catch (problem) {
    alert(describe(problem));
  }
});

const TOUR = [
  ["Receive", "Click Receive for your address. Zcash sent to it goes straight into the lock."],
  ["Click the lock to send", "The lock opens with a deliberate click. Send takes out only what you choose; the rest stays locked. It closes again by itself."],
  ["Go Max, if you want", "The gold coin at the bottom right starts your own Zcash node inside Lock it, so Lock it reads the chain from this PC instead of a server. Optional: it needs about 30 GB free, and the first check takes from about 14 hours to a few days. Lock it works the same without it."],
  ["Choose your keys", "Decide what is asked before the lock opens: Windows Hello, a Zecky code, a short pause, a security key. Settings › Security › Keys to the lock."],
];
let tourStep = 0;

function showTourStep() {
  const [title, text] = TOUR[tourStep];
  const last = tourStep === TOUR.length - 1;
  $("tour-step").textContent = `${tourStep + 1} OF ${TOUR.length}`;
  $("tour-title").textContent = title;
  $("tour-text").textContent = text;
  $("tour-next").textContent = last ? "Done" : "Next";
  $("tour-keys").hidden = !last;
}

function openTour() {
  tourStep = 0;
  showTourStep();
  $("tour").hidden = false;
  $("tour-next").focus();
}

function finishTour() {
  $("tour").hidden = true;
  firstRun.tour_seen = true;
  invoke("tour_seen", { seen: true }).catch(() => {});
}

function maybeShowTour() {
  // After the start (and Lock it's own lock, when it is asked) settles.
  setTimeout(() => {
    if (!firstRun.tour_seen && !appLocked && !$("view-home").hidden && $("tour").hidden) openTour();
  }, 700);
}

$("tour-skip").addEventListener("click", finishTour);
$("tour-next").addEventListener("click", () => {
  if (tourStep === TOUR.length - 1) return finishTour();
  tourStep += 1;
  showTourStep();
});
$("tour-keys").addEventListener("click", async () => {
  finishTour();
  $("open-settings").click();
  setTimeout(() => goSettings("keys"), 50);
});
$("tour-again").addEventListener("click", () => { closeSheet(); openTour(); });
document.addEventListener("keydown", (event) => {
  if ($("tour").hidden) return;
  if (event.key === "Escape") finishTour();
  if (event.key === "Enter") $("tour-next").click();
});

// ---------- Start ----------

async function start() {
  const first = await invoke("wallet_overview");
  firstRun = await invoke("first_run").catch(() => firstRun);
  // Everyone accepts once, existing wallets too (an upgrade from a test build).
  if (!firstRun.terms_accepted) return showView("terms");
  showView(first.exists ? "home" : "welcome");
  if (first.exists) {
    overview = first;
    rules = await invoke("lock_rules").catch(() => null);
    if (rules && rules.ask_on_start) showAppLocked();
  }
}

start().catch((problem) => {
  showView("loading");
  views.loading.querySelector("p").textContent = describe(problem) || "The app could not start.";
});

// ---------- Settings › About: Terms, Privacy, Check for updates ----------

$("about-terms").addEventListener("click", () => invoke("open_page", { page: "terms" }).catch(() => {}));
$("about-privacy").addEventListener("click", () => invoke("open_page", { page: "privacy" }).catch(() => {}));
$("update-get").addEventListener("click", () => invoke("open_page", { page: "windows" }).catch(() => {}));
$("update-check").addEventListener("click", async () => {
  const button = $("update-check");
  const result = $("update-result");
  button.disabled = true;
  button.textContent = "Checking…";
  $("update-get").hidden = true;
  try {
    const answer = await invoke("check_for_updates");
    result.textContent = answer.newer
      ? `Lock it ${answer.newest} is out. You have ${answer.current}.`
      : "You have the newest version.";
    result.className = answer.newer ? "small gm-note" : "small quiet";
    $("update-get").hidden = !answer.newer;
  } catch (problem) {
    result.textContent = describe(problem);
    result.className = "small message";
  }
  result.hidden = false;
  button.disabled = false;
  button.textContent = "Check for updates";
});
