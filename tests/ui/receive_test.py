"""UI test for Receive: the QR codes centered, Request an amount and All
addresses (as Lock it Mac's ReceiveView).
Run from the app folder: python3 tests/ui/receive_test.py"""
import asyncio, json, os, shutil, subprocess, sys, tempfile, time
from playwright.async_api import async_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.dirname(os.path.dirname(HERE))
results = []

def check(name, ok, detail=""):
    results.append((name, ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"  ({detail})"))

async def page_with(browser, base, m, currency=None):
    pg = await browser.new_page(viewport={"width": 720, "height": 820})
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    script = "window.__m = " + json.dumps(m) + ";"
    script += f"localStorage.setItem('value.currency', '{currency}');" if currency else "localStorage.removeItem('value.currency');"
    await pg.add_init_script(script)
    await pg.goto(base + "/ui/index.html")
    await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
    await pg.wait_for_timeout(900)
    pg.errors = errors
    return pg

async def centered(pg, selector, within):
    return await pg.evaluate("""([s, w]) => {
      const a = document.querySelector(s).getBoundingClientRect();
      const b = document.querySelector(w).getBoundingClientRect();
      return Math.abs((a.left + a.width / 2) - (b.left + b.width / 2)) < 2;
    }""", [selector, within])

async def requests(pg):
    return await pg.evaluate("window.__m.requests || []")

async def main():
    root = tempfile.mkdtemp()
    shutil.copytree(os.path.join(APP, "ui"), os.path.join(root, "ui"))
    shutil.copy(os.path.join(HERE, "mock.js"), os.path.join(root, "mock.js"))
    index = os.path.join(root, "ui", "index.html")
    html = open(index).read().replace("<head>", '<head><script src="../mock.js"></script>', 1)
    open(index, "w").write(html)
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8799"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8799"
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox"])

            pg = await page_with(b, base, {})
            await pg.click("#home-receive"); await pg.wait_for_timeout(300)
            check("shielded QR is centered", await centered(pg, "#receive-qr", ".receive-body"))
            check("copy button is centered", await centered(pg, "#receive-copy", ".receive-body"))
            check("links are shown", await pg.is_visible("#receive-request") and await pg.is_visible("#receive-all"))
            await pg.click("#receive-tab-transparent"); await pg.wait_for_timeout(300)
            check("transparent QR is centered", await centered(pg, "#receive-t-qr", ".receive-body"))
            check("PUBLIC frame is centered", await centered(pg, ".public-frame", ".receive-body"))
            check("back link is centered", await centered(pg, "#receive-t-back", ".receive-body"))
            await pg.click("#receive-t-back"); await pg.wait_for_timeout(200)

            # Request an amount, in ZEC (no currency chosen: no unit chips).
            await pg.click("#receive-request"); await pg.wait_for_timeout(200)
            check("amount field opens", await pg.is_visible("#receive-amount"))
            check("link turns into Just the address", (await pg.text_content("#receive-request")) == "Just the address")
            check("no unit chips without a currency", not await pg.is_visible("#receive-unit-fiat"))
            await pg.fill("#receive-amount", "0.5"); await pg.wait_for_timeout(300)
            check("QR carries the ZIP 321 request", (await requests(pg))[-1:] == ["zcash:u1shieldedexample?amount=0.5"], await requests(pg))
            if os.environ.get("SHOTS"): await pg.screenshot(path=os.environ["SHOTS"] + "/receive.png")
            check("QR shows the request", "amount%3D0.5" in (await pg.get_attribute("#receive-qr", "src")))
            check("button copies the request", (await pg.text_content("#receive-copy")) == "Copy request")
            n = len(await requests(pg))
            for bad in ["0", "abc", "0.123456789", "-1"]:
                await pg.fill("#receive-amount", bad); await pg.wait_for_timeout(150)
            check("no request for a wrong amount", len(await requests(pg)) == n, await requests(pg))
            check("back to the plain address QR", "amount" not in (await pg.get_attribute("#receive-qr", "src")))
            check("button copies the address again", (await pg.text_content("#receive-copy")) == "Copy address")
            await pg.fill("#receive-amount", "1,25"); await pg.wait_for_timeout(300)
            check("a comma works as decimal point", (await requests(pg))[-1] == "zcash:u1shieldedexample?amount=1.25", await requests(pg))
            await pg.click("#receive-request"); await pg.wait_for_timeout(200)
            check("Just the address closes the amount", not await pg.is_visible("#receive-amount")
                  and "amount" not in (await pg.get_attribute("#receive-qr", "src")))
            check("no page errors (request)", not pg.errors, pg.errors)

            # All addresses.
            await pg.click("#receive-all"); await pg.wait_for_timeout(300)
            check("title is All addresses", (await pg.text_content("#sheet-receive .sheet-title")) == "All addresses")
            if os.environ.get("SHOTS"): await pg.screenshot(path=os.environ["SHOTS"] + "/all.png")
            rows = await pg.query_selector_all(".all-row")
            check("one row per address", len(rows) == 2, len(rows))
            texts = [await r.text_content() for r in rows]
            check("paid count shown", "Paid 2×" in texts[0] and "Not paid yet" in texts[1], texts)
            check("addresses shortened in groups of four", "u1ol dera ddre" in texts[0] and "…" in texts[0], texts)
            check("full address on hover", (await rows[0].get_attribute("title")) == "u1olderaddressexample0000000000000000aaaa")
            check("tabs hidden in the list", not await pg.is_visible(".receive-tabs"))
            await pg.click("#receive-all-back"); await pg.wait_for_timeout(200)
            check("back to the address", await pg.is_visible("#receive-shielded") and await pg.is_visible(".receive-tabs")
                  and (await pg.text_content("#sheet-receive .sheet-title")) == "Receive")
            check("no page errors (all)", not pg.errors, pg.errors)
            await pg.close()

            # In the chosen currency, at the latest price (EUR 37 per ZEC).
            pg = await page_with(b, base, {}, "eur")
            await pg.wait_for_timeout(400)
            await pg.click("#home-receive"); await pg.wait_for_timeout(300)
            await pg.click("#receive-request"); await pg.wait_for_timeout(200)
            check("EUR chip offered", await pg.is_visible("#receive-unit-fiat") and (await pg.text_content("#receive-unit-fiat")) == "EUR")
            await pg.click("#receive-unit-fiat"); await pg.fill("#receive-amount", "37"); await pg.wait_for_timeout(300)
            check("37 EUR asks 1 ZEC", (await requests(pg))[-1] == "zcash:u1shieldedexample?amount=1", await requests(pg))
            if os.environ.get("SHOTS"): await pg.screenshot(path=os.environ["SHOTS"] + "/fiat.png")
            check("note says the ZEC amount", "asks for 1 ZEC" in (await pg.text_content("#receive-ask-note")))
            await pg.fill("#receive-amount", "10"); await pg.wait_for_timeout(300)
            check("10 EUR at most 8 decimals", (await requests(pg))[-1] == "zcash:u1shieldedexample?amount=0.27027027", await requests(pg))
            check("no page errors (fiat)", not pg.errors, pg.errors)
            await pg.close()
            await b.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} passed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
