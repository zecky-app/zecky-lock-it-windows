"""UI test: the window's side of the round-01 audit fixes (beta 16).
- LW-02: the 24 words keep the window out of screen capture until hidden.
- LW-03: when Lock it closes the lock by itself ("lock-closed"), the window
  follows and closes the Send screen.
- LW-10: the problem report names no own server, onion or address.
Run from the app folder: python3 tests/ui/audit_fixes_test.py"""
import asyncio, json, os, shutil, subprocess, sys, tempfile, time
from playwright.async_api import async_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.dirname(os.path.dirname(HERE))
results = []

def check(name, ok, detail=""):
    results.append((name, ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"  ({detail})"))

MAIN = [{"id": "main", "name": "Lock it", "birthday": 3100000, "watch_only": False, "main": True}]

async def page_with(browser, base, m):
    ctx = await browser.new_context(timezone_id="Europe/Amsterdam", viewport={"width": 720, "height": 820})
    await ctx.grant_permissions(["clipboard-read", "clipboard-write"], origin=base)
    pg = await ctx.new_page()
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    await pg.add_init_script("window.__m = " + json.dumps(m) + ";")
    await pg.goto(base + "/ui/index.html")
    await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
    await pg.wait_for_timeout(900)
    pg.errors = errors
    return pg

async def main():
    root = tempfile.mkdtemp()
    shutil.copytree(os.path.join(APP, "ui"), os.path.join(root, "ui"))
    shutil.copy(os.path.join(HERE, "mock.js"), os.path.join(root, "mock.js"))
    index = os.path.join(root, "ui", "index.html")
    html = open(index).read().replace("<head>", '<head><script src="../mock.js"></script>', 1)
    open(index, "w").write(html)
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8781"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8781"
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox"])

            # LW-02: the words.
            pg = await page_with(b, base, {"wallets": MAIN, "current": None})
            await pg.click("#open-settings"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=security]"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=phrase]"); await pg.wait_for_timeout(300)
            await pg.click("#phrase-toggle"); await pg.wait_for_timeout(200)
            if await pg.is_visible("#confirm"):
                await pg.click("#confirm-go"); await pg.wait_for_timeout(400)
            check("words: shown", await pg.is_visible("#phrase-shown"))
            check("words: window out of capture", (await pg.evaluate("window.__m.capture.at(-1)")) is True, await pg.evaluate("window.__m.capture"))
            await pg.click("#phrase-toggle"); await pg.wait_for_timeout(200)
            check("words: hidden again", not await pg.is_visible("#phrase-shown"))
            check("words: capture allowed again", (await pg.evaluate("window.__m.capture.at(-1)")) is False, await pg.evaluate("window.__m.capture"))
            check("no page errors (words)", not pg.errors, pg.errors)
            await pg.close()

            # LW-03: Lock it closed the lock by itself.
            pg = await page_with(b, base, {"wallets": MAIN, "current": None, "lockOpen": True})
            await pg.evaluate("lockOpen = true")
            await pg.evaluate("openSheet('send')"); await pg.wait_for_timeout(200)
            sent = await pg.evaluate("window.__calls.filter(c => c[0] === 'wallet_send_screen').map(c => c[1].open)")
            check("send screen: told to Lock it", sent[-1:] == [True], sent)
            await pg.evaluate("window.__listeners['lock-closed']()"); await pg.wait_for_timeout(300)
            check("lock-closed: Send screen closes", not await pg.is_visible("#sheet-send"))
            check("lock-closed: window knows the lock is closed", (await pg.evaluate("lockOpen")) is False)
            sent = await pg.evaluate("window.__calls.filter(c => c[0] === 'wallet_send_screen').map(c => c[1].open)")
            check("send screen closed: told to Lock it", sent[-1:] == [False], sent)
            check("no page errors (lock-closed)", not pg.errors, pg.errors)
            await pg.close()

            # LW-10: the problem report.
            onion = "a" * 56 + ".onion"
            pg = await page_with(b, base, {"wallets": MAIN, "current": None,
                                           "sync": {"server": "mynode.tail1234.ts.net:9067", "problem": f"could not reach {onion}:443 or 192.168.1.5:9067"}})
            await pg.click("#open-settings"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=about]"); await pg.wait_for_timeout(300)
            await pg.click("#report-copy"); await pg.wait_for_timeout(300)
            text = await pg.evaluate("navigator.clipboard.readText()")
            check("report: own server left out", "tail1234" not in text and "own server (name left out)" in text, text)
            check("report: no onion, no address", onion not in text and "192.168.1.5" not in text and "[onion]" in text and "[address]" in text, text)
            await pg.close()

            pg = await page_with(b, base, {"wallets": MAIN, "current": None, "sync": {"server": "eu.zec.rocks:443"}})
            await pg.click("#open-settings"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=about]"); await pg.wait_for_timeout(300)
            await pg.click("#report-copy"); await pg.wait_for_timeout(300)
            text = await pg.evaluate("navigator.clipboard.readText()")
            check("report: a public server is named", "via eu.zec.rocks:443" in text, text)
            await pg.close()
            # Mac ENG-01 / WP2-06: switching Tor off asks the owner; with a
            # payment waiting, a warning comes first. Switching on goes through.
            for unsent in (False, True):
                pg = await page_with(b, base, {"wallets": MAIN, "current": None, "unsent": unsent})
                await pg.click("#open-settings"); await pg.wait_for_timeout(300)
                await pg.click("[data-go=network]"); await pg.wait_for_timeout(300)
                await pg.click("#settings-tor"); await pg.wait_for_timeout(300)
                title = await pg.text_content("#confirm-title")
                if unsent:
                    check("tor off, payment waiting: warning first", title == "A payment is still waiting for Tor", title)
                    check("warning offers Keep Tor on", (await pg.text_content("#confirm-cancel")) == "Keep Tor on")
                    await pg.click("#confirm-cancel"); await pg.wait_for_timeout(300)
                    check("Keep Tor on: Tor stays on", await pg.is_checked("#settings-tor"))
                    calls = await pg.evaluate("window.__calls.filter(c => c[0] === 'settings_set_tor').length")
                    check("Keep Tor on: nothing changed", calls == 0, calls)
                    await pg.click("#settings-tor"); await pg.wait_for_timeout(300)
                    await pg.click("#confirm-go"); await pg.wait_for_timeout(300)
                    title = await pg.text_content("#confirm-title")
                check(f"tor off (waiting={unsent}): owner asked", title == "Confirm it's you" and await pg.is_visible("#confirm"), title)
                await pg.click("#confirm-go"); await pg.wait_for_timeout(400)
                calls = await pg.evaluate("window.__calls.filter(c => c[0] === 'settings_set_tor').map(c => c[1])")
                check(f"tor off (waiting={unsent}): set with the typed keys", calls[-1:] and calls[-1]["on"] is False and "typed" in calls[-1], calls)
                # WP5-01: Tor is kept in the lock, so switching it on asks the keys too.
                await pg.click("#settings-tor"); await pg.wait_for_timeout(300)
                check("tor on: owner asked", await pg.is_visible("#confirm"))
                await pg.click("#confirm-go"); await pg.wait_for_timeout(400)
                calls = await pg.evaluate("window.__calls.filter(c => c[0] === 'settings_set_tor').map(c => c[1])")
                check("tor on: set with the typed keys", calls[-1:] and calls[-1]["on"] is True and "typed" in calls[-1], calls)
                check(f"no page errors (tor, waiting={unsent})", not pg.errors, pg.errors)
                await pg.close()
            # NEW-02: waiting for the node, and a fallback named on the status line.
            pg = await page_with(b, base, {"wallets": MAIN, "current": None, "sync": {"state": "waiting_node", "server": "Go Max"}})
            text = await pg.text_content("#status-text")
            check("stay on node: waiting shown", text == "Waiting for your node · no new blocks", text)
            await pg.close()
            pg = await page_with(b, base, {"wallets": MAIN, "current": None, "sync": {"fell_back": True}})
            text = await pg.text_content("#status-text")
            check("fallback: named on the status line", "zec.rocks while your node is not ready" in (text or ""), text)
            check("no page errors (stay on node)", not pg.errors, pg.errors)
            await pg.close()
            # Mac WP2-06: "Use this server" asks the owner; the same server does not.
            pg = await page_with(b, base, {"wallets": MAIN, "current": None})
            await pg.click("#open-settings"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=network]"); await pg.wait_for_timeout(300)
            await pg.click("#server-use"); await pg.wait_for_timeout(300)
            check("same server: no question", not await pg.is_visible("#confirm"))
            first_label = await pg.evaluate("document.querySelector('#server-chips .chip.on').textContent")
            async def chips_again(pg):
                chips = await pg.query_selector_all("#server-chips .chip, #server-chips button")
                await chips[1].click(); await pg.wait_for_timeout(200)
            await chips_again(pg)
            await pg.click("#server-use"); await pg.wait_for_timeout(300)
            check("another server: owner asked", await pg.is_visible("#confirm") and (await pg.text_content("#confirm-go")) == "Use this server")
            await pg.click("#confirm-cancel"); await pg.wait_for_timeout(300)
            calls = await pg.evaluate("window.__calls.filter(c => c[0] === 'settings_set_server').length")
            check("cancelled: server not changed", calls == 1, calls)
            on = await pg.evaluate("[...document.querySelectorAll('#server-chips .chip.on')].map(c => c.textContent)")
            check("cancelled: the chosen server is shown again", on[:1] == [first_label], on)
            note = await pg.text_content("#server-note")
            check("cancelled: says it stays", note.startswith("Not confirmed, so Lock it stays on"), note)
            await chips_again(pg)
            await pg.click("#server-use"); await pg.wait_for_timeout(300)
            await pg.click("#confirm-go"); await pg.wait_for_timeout(400)
            calls = await pg.evaluate("window.__calls.filter(c => c[0] === 'settings_set_server').map(c => c[1])")
            check("confirmed: set with the typed keys", len(calls) == 2 and "typed" in calls[-1] and calls[-1]["host"], calls)
            check("no page errors (server)", not pg.errors, pg.errors)
            await pg.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
