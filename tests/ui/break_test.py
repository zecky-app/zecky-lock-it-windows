"""UI test for the Go Max short break around its stop (owner's plan, 4 Dec):
the calm line, the question once, the pause and the public server.
Run: python3 tests/ui/break_test.py"""
import asyncio, json, os, shutil, subprocess, sys, tempfile, time
from playwright.async_api import async_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.dirname(os.path.dirname(HERE))
results = []

def check(name, ok, detail=""):
    results.append((name, ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"  ({detail})"))

async def page_with(browser, base, m):
    pg = await browser.new_page(viewport={"width": 720, "height": 820})
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    await pg.add_init_script("window.__m = " + json.dumps(m) + ";")
    await pg.goto(base + "/ui/index.html")
    await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
    await pg.wait_for_timeout(700)
    pg.errors = errors
    return pg

async def main():
    root = tempfile.mkdtemp()
    shutil.copytree(os.path.join(APP, "ui"), os.path.join(root, "ui"))
    shutil.copy(os.path.join(HERE, "mock.js"), os.path.join(root, "mock.js"))
    index = os.path.join(root, "ui", "index.html")
    html = open(index).read().replace("<head>", '<head><script src="../mock.js"></script>', 1)
    open(index, "w").write(html)
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8788"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8788"
    LINE = "Node update follows. Zakura's next version is expected before 10 Dec; Lock it will update your node when it's out."
    Q = "Your node takes a short break around 10 Dec until its update arrives. Lock it can read from a public server in the meantime; sending stays over Tor."
    PAUSED = "Go Max is paused: this node version has reached its last block. Lock it will update your node when the new version is out. Your wallet stays viewable, and sending stays over Tor."
    def support(phase, allowed, on=True):
        return {"state": {"state": "fine"}, "text": LINE, "ask": False, "choice": None, "date": None, "break_phase": phase,
                "break_allowed": allowed, "go_max_on": on, "break_question": Q, "paused_text": PAUSED}
    def gomax(phase, allowed, on=True, state="on_node"):
        return {"state": "off" if phase == "switch" else "on", "installed": True, "problem": None, "stopped_while_starting": False,
                "retrying": False, "has_data": True, "support": support(phase, allowed, on)}
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox"])

            # Before: the calm line on the Go Max page, nothing on the home screen.
            pg = await page_with(b, base, {"goMax": gomax("before", None)})
            check("before: no question at home", not await pg.is_visible("#break-ask"))
            await pg.click("#go-max-coin"); await pg.wait_for_timeout(400)
            check("before: the calm line", (await pg.text_content("#gm-support")) == LINE, await pg.text_content("#gm-support"))
            check("before: no choice", not await pg.is_visible("#gm-choice"))
            check("no page errors (before)", not pg.errors, pg.errors); await pg.close()

            # 48 hours before: asked once on the home screen.
            pg = await page_with(b, base, {"goMax": gomax("ask", None), "sync": {"break_ask": True, "break_text": Q}})
            check("ask: question at home", await pg.is_visible("#break-ask") and (await pg.text_content("#break-ask-text")) == Q)
            await pg.click("#break-allow"); await pg.wait_for_timeout(300)
            check("ask: Allow is remembered", (await pg.evaluate("window.__m.breakChoices")) == ["allow"])
            check("ask: question gone", not await pg.is_visible("#break-ask"))
            check("no page errors (ask)", not pg.errors, pg.errors); await pg.close()

            pg = await page_with(b, base, {"goMax": gomax("ask", None), "sync": {"break_ask": True, "break_text": Q}})
            await pg.click("#break-not-now"); await pg.wait_for_timeout(300)
            check("ask: Not now is remembered", (await pg.evaluate("window.__m.breakChoices")) == ["not_now"])
            await pg.close()

            # The question also on the Go Max page.
            pg = await page_with(b, base, {"goMax": gomax("ask", None)})
            await pg.click("#go-max-coin"); await pg.wait_for_timeout(400)
            check("page: question with Allow / Not now", (await pg.text_content("#gm-choice-text")) == Q
                  and (await pg.text_content("#gm-use-server")) == "Allow" and await pg.is_visible("#gm-wait"))
            await pg.click("#gm-wait"); await pg.wait_for_timeout(300)
            check("page: Not now remembered", (await pg.evaluate("window.__m.breakChoices")) == ["not_now"])
            await pg.close()

            # Switched, allowed: the status line and the page.
            pg = await page_with(b, base, {"goMax": gomax("switch", True), "sync": {"on_break": True, "server": "zec.rocks"}})
            check("on break: status line", (await pg.text_content("#status-text")) == "Using a public server until your node update", await pg.text_content("#status-text"))
            check("on break: button says so", "Short break" in (await pg.text_content("#coin-sub")), await pg.text_content("#coin-sub"))
            await pg.click("#go-max-coin"); await pg.wait_for_timeout(400)
            check("on break: page line", "Using a public server until your node update" in (await pg.text_content("#gm-support")))
            check("on break: no choice", not await pg.is_visible("#gm-choice"))
            check("no page errors (on break)", not pg.errors, pg.errors); await pg.close()

            # Switched, not allowed: paused, plain message, an offer (never forced).
            pg = await page_with(b, base, {"goMax": gomax("switch", False), "sync": {"state": "waiting_update"}})
            check("paused: status line", (await pg.text_content("#status-text")) == "Go Max is paused until its update · no new blocks", await pg.text_content("#status-text"))
            check("paused: balance still shown", await pg.is_visible("#balance"))
            await pg.click("#go-max-coin"); await pg.wait_for_timeout(400)
            check("paused: plain message", (await pg.text_content("#gm-support")) == PAUSED)
            check("paused: offer only", (await pg.text_content("#gm-use-server")) == "Use a public server until then" and not await pg.is_visible("#gm-wait"))
            await pg.click("#gm-use-server"); await pg.wait_for_timeout(300)
            check("paused: offer taken only on click", (await pg.evaluate("window.__m.breakChoices")) == ["allow"])
            check("no page errors (paused)", not pg.errors, pg.errors); await pg.close()

            # Without Go Max nothing changes.
            pg = await page_with(b, base, {"goMax": gomax("switch", None, on=False)})
            await pg.click("#go-max-coin"); await pg.wait_for_timeout(400)
            check("no Go Max: no choice", not await pg.is_visible("#gm-choice"))
            check("no Go Max: no break on the button", "Short break" not in (await pg.text_content("#coin-sub")))
            check("no Go Max: status unchanged", (await pg.text_content("#status-text")).startswith("Up to date"), await pg.text_content("#status-text"))
            await pg.close()
            await b.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
