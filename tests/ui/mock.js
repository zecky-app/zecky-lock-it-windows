// A stand-in for the app's backend, for the UI tests. Each test sets
// window.__m before the page loads (see build6_test.py).
window.__calls = [];
(function () {
  const m = Object.assign({
    wallets: [
      { id: "main", name: "Lock it", birthday: 3100000, watch_only: false, main: true },
      { id: "sav-2", name: "Savings", birthday: 3500000, watch_only: false, main: false },
    ],
    current: "sav-2", hidden: [], lockOpen: false, goMax: { state: "off", installed: true, problem: null, stopped_while_starting: false, retrying: false, has_data: true, support: { state: { state: "fine" }, text: null, ask: false, choice: null, date: null } },
  }, window.__m || {});
  window.__m = m;
  const overview = () => ({
    exists: true, keys: [{ kind: "device_hello", label: "This PC" }],
    balance: { spendable: 2240000, pending: 0, total: 2240000, scanned_height: m.scanned || 3600000, chain_tip: 3600000, progress: 1, birthday: 3100000, scan_from: m.scanFrom || 3100000, to_scan: m.toScan || [], orchard: m.orchard || 0, ironwood: 0, sapling: 0, transparent: m.transparent || 0 },
    sync: Object.assign({ state: m.syncing ? "syncing" : "up_to_date", server: "zec.rocks", problem: null, older: Boolean(m.older), on_break: false, break_ask: false, break_text: null }, m.sync || {}), unsent: Boolean(m.unsent),
    pace: m.pace || { open: 0, minutes: null, newest_checked: true, own_checked: true }, lock_open: m.lockOpen, problems: [],
    settings: { server: m.server || null, tor: true, wait: 0, ask_on_start: false, current: m.current, names: {}, order: [], hidden: m.hidden },
    wallets: m.wallets,
  });
  window.__TAURI__ = { event: { listen: async (name, fn) => { (window.__listeners = window.__listeners || {})[name] = fn; return () => {}; } }, core: { invoke: async (cmd, args) => {
    window.__calls.push([cmd, args]);
    switch (cmd) {
      case "wallet_overview": return overview();
      case "first_run": return { terms_accepted: true, tour_seen: true };
      case "lock_rules": return { phase: { phase: "none" }, ask_on_start: false, contacts: m.contacts || [], only_saved: false, security_keys: [], log: [], time_lock_hours: 0 };
      case "wallet_activity": return m.activity || [];
      case "lock_log": return m.lockLog || [];
      case "wallet_receive": return { address: "u1shieldedexample", qr: "<svg xmlns='http://www.w3.org/2000/svg'/>" };
      // Scans: every read is kept with its time, for the camera tests.
      case "sealit_scan_start": m.scanned = []; return null;
      case "sealit_scan_push": (m.scanned = m.scanned || []).push([performance.now(), args.text]); return { done: args.text.startsWith("uview"), seen: 0, of: 1, cupcake: false };
      case "wallet_all_addresses": return m.allAddresses || [{ address: "u1olderaddressexample0000000000000000aaaa", paid: 2 }, { address: "u1shieldedexample", paid: 0 }];
      case "wallet_request_qr": (m.requests = m.requests || []).push(args.request); return "<svg xmlns='http://www.w3.org/2000/svg' data-request='" + args.request + "'/>";
      case "wallet_receive_transparent": return { address: (m.tAddresses && m.tAddresses[m.current || "main"]) || "t1TransparentExampleAddress0000000", qr: "<svg xmlns='http://www.w3.org/2000/svg'/>" };
      // Watch a wallet: the Rust side's checks and words.
      case "watch_scanned_key": return m.scannedKey || "uview1scanned";
      case "watch_add": {
        const key = (args.key || "").trim();
        if (key.toLowerCase().startsWith("uviewtest")) throw { message: "That is a testnet viewing key. Lock it works on mainnet (uview1…)." };
        if (!(args.name || "").trim()) throw { message: "Give the wallet a name, for example Shop." };
        if (!key.startsWith("uview1")) throw { message: "That is not a Zcash viewing key. It starts with uview1…; in Lock it: Settings › Viewing key." };
        if (key === m.knownKey) throw { message: "That wallet is already in Lock it." };
        m.lastWatch = args;
        m.wallets = (m.wallets || []).concat([{ id: "watch-1", name: args.name.trim(), birthday: 1687104, watch_only: false, view_only: true, main: false }]);
        m.current = "watch-1";
        return "watch-1";
      }
      case "wallet_export_csv": m.lastExport = args; return m.exportResult === undefined ? ["zecky-this-pc-2026-11-25.csv", Boolean(m.mayMiss)] : m.exportResult;
      // Rust takes the window out of capture before it hands a secret over.
      case "wallet_show_words": (m.capture = m.capture || []).push(true); return Array.from({ length: 24 }, (_, i) => "word" + (i + 1));
      case "wallet_viewing_key": (m.capture = m.capture || []).push(true); return ["uview1shopkeyfortheTest", "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'/>"];
      case "window_hide_from_capture": (m.capture = m.capture || []).push(args.hidden); return null;
      case "sealit_pair": m.lastPair = args.start; return "ks-1";
      case "camera_state": m.cameraAsked = args.window; return m.cameraText || "Not asked yet";
      case "open_camera_settings": m.cameraOpened = true; return null;
      case "wallet_take_arrival": return (m.arrivals || []).shift() || null;
      case "sealit_start": return { frames: ["<svg xmlns='http://www.w3.org/2000/svg'/>"], cupcake: Boolean(m.cupcakeSigner), large_kb: m.largeKb || null };
      case "go_max_view": return m.goMax;
      case "go_max_break_choice": (m.breakChoices = m.breakChoices || []).push(args.choice); if (m.sync) m.sync.break_ask = false; return null;
      case "settings_set_tor": m.tor = args.on; return null;
      case "settings_get": return { settings: { tor: m.tor === undefined ? true : m.tor, wait: 0 }, reading_from: "zec.rocks", version: "0.1.5" };
      case "wallet_prepare": (m.prepared = m.prepared || []).push(args); return { to: args.to, amount: 1000000, fee: 15000, total: 1015000 };
      // Several recipients (Lock it Mac build 18): the Rust side's rules, simplified.
      case "wallet_read_request": {
        const text = args.text.trim();
        if (/address\.(1|2)=/.test(text)) {
          const fields = {};
          const [path, query] = text.slice(6).split("?");
          if (path) fields["address.0"] = path;
          for (const pair of (query || "").split("&")) { const [k, v] = pair.split("="); fields[k.includes(".") ? k : k + ".0"] = v; }
          const idx = [...new Set(Object.keys(fields).map((k) => Number(k.split(".")[1])))].sort((a, b) => a - b);
          return { single: null, rows: idx.map((i) => ({ to: fields["address." + i], amount: fields["amount." + i] || "", note: fields["memo." + i] ? atob(fields["memo." + i]) : "", note_bytes: null })) };
        }
        return { single: { address: text.slice(6).split("?")[0], amount: null, memo: null }, rows: null };
      }
      case "wallet_check_rows": {
        let n = 0;
        return args.rows.map((r) => {
          if (!r.to.trim() && !r.amount.trim() && !r.note) return null;
          n += 1;
          const named = (m.contacts || []).some((c) => c.name.toLowerCase() === r.to.trim().toLowerCase());
          if (!r.to.trim()) return `Recipient ${n} has no address.`;
          if (!r.to.startsWith("u1") && !named) return `Recipient ${n} is not a valid Zcash address or a saved name.`;
          if (!(Number(r.amount.replace(",", ".")) > 0)) return `Recipient ${n}: enter the amount in ZEC as a number above zero, like 0.25 (at most 8 decimals).`;
          return null;
        });
      }
      case "wallet_rows_from_text": {
        const text = args.text.trim();
        if (args.list) {
          const rows = [];
          const lines = text.split(/\r?\n/);
          for (let i = 0; i < lines.length; i++) {
            const line = lines[i].trim();
            if (!line || line.startsWith("#") || (rows.length === 0 && /address/i.test(line))) continue;
            const [to, amount, note] = line.split(/\s*[,;\t]\s*/);
            if (!(Number(amount) > 0)) throw { message: `Line ${i + 1} of the list: "${amount}" is not an amount in ZEC above zero. Nothing was added.` };
            rows.push({ to, amount, note: note || "", note_bytes: null });
          }
          return rows;
        }
        const tokens = text.split(/[\s,;]+/).filter(Boolean);
        return tokens.length > 1 && tokens.every((t) => t.startsWith("u1")) ? tokens.map((t) => ({ to: t, amount: "", note: "", note_bytes: null })) : null;
      }
      case "wallet_prepare_batch": {
        m.batch = args.rows;
        const filled = args.rows.filter((r) => r.to || r.amount);
        const lines = filled.map((r) => {
          const c = (m.contacts || []).find((x) => x.name.toLowerCase() === r.to.toLowerCase());
          return { to: c ? c.name : r.to, address: c ? c.address : r.to, amount: Math.round(Number(r.amount.replace(",", ".")) * 1e8), note: r.note || null };
        });
        const amount = lines.reduce((a, l) => a + l.amount, 0);
        return { lines, amount, fee: 20000, total: amount + 20000 };
      }
      case "wallet_paid_lines": return m.paidLines || [];
      case "keyring_layout": m.hidden = args.hidden; return null;
      case "keyring_select": m.current = args.id; return null;
      case "price_get": return m.noPrice ? null : { rates: { usd: 40, eur: 37, btc: 0.0005 }, age: m.priceAge || null, sources: ["CoinPaprika", "Coinbase"], over_tor: true, at: 1796000000 };
      case "price_last": return m.lastPrice || null;
      case "go_max_prefs": return m.prefs || { plugged_in_only: false, has_battery: false, checked: true, paused: false };
      case "go_max_check_computer": return m.check;
      case "go_max_drives": if (!m.drives) throw "no drives"; return m.drives;
      case "go_max_set_data_drive":
        if (m.drives) for (const d of m.drives.drives) d.current = d.root === args.root;
        if (m.drives && args.mode === "fresh") m.drives.data_gb = 0;
        return null;
      case "check_for_updates": if (m.update instanceof Error || typeof m.update === "string") throw m.update; return m.update;
      default: return null;
    }
  } } };
})();
