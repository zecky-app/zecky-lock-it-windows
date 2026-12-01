"""UI test: the value of a balance (docs/PRICE.md, as Lock it Mac build 17):
the agreed price, its age, the last accepted price kept, no line before the
first, and Settings › Display naming the two sources.
Run from the app folder: python3 tests/ui/price_test.py"""
import asyncio, json, os, shutil, subprocess, sys, tempfile, time
from playwright.async_api import async_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.dirname(os.path.dirname(HERE))
results = []

def check(name, ok, detail=""):
    results.append((name, ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"  ({detail})"))

async def page_with(browser, base, m, stored=None):
    pg = await (await browser.new_context(timezone_id="Europe/Amsterdam", viewport={"width": 720, "height": 820})).new_page()
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    script = "window.__m = " + json.dumps(m) + ";"
    if stored is not None:
        script += f"localStorage.setItem('outside.lastAsked', '{stored}');"
    else:
        script += "localStorage.removeItem('outside.lastAsked');"
    await pg.add_init_script(script)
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
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8783"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8783"
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox", "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"])

            M = {"lockOpen": True, "current": "main", "wallets": [{"id": "main", "name": "Lock it", "birthday": 3100000, "watch_only": False, "main": True}]}

            async def with_currency(m, c="usd"):
                pg = await (await b.new_context(viewport={"width": 720, "height": 820})).new_page()
                pg.errors = []
                pg.on("pageerror", lambda e: pg.errors.append(str(e)))
                await pg.add_init_script("window.__m = " + json.dumps(m) + f"; localStorage.setItem('value.currency', '{c}');")
                await pg.goto(base + "/ui/index.html")
                await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
                await pg.wait_for_timeout(1500)
                return pg

            # Two sources agreed: the value, no age while fresh.
            pg = await with_currency(M)
            value = await pg.text_content("#value-line")
            check("value: from the agreed price", value == "≈ $0.90", value)
            calls = await pg.evaluate("window.__calls.filter(c => c[0] === 'price_get').map(c => c[1])")
            check("value: the round names the chosen currency", calls and calls[0] == {"currency": "usd"}, calls)
            await pg.click("#open-settings"); await pg.wait_for_timeout(200)
            await pg.click("[data-go=display]"); await pg.wait_for_timeout(200)
            line = await pg.text_content("#price-sources")
            check("Display: which two agreed, over Tor", line.startswith("From CoinPaprika and Coinbase, over Tor, "), line)
            text = await pg.inner_text("[data-page=display]")
            check("Display: the spec's words", "two price sources picked at random" in text and "agree within 2%" in text and "CoinGecko every 5 minutes" not in text, text[:400])
            check("no page errors (price)", not pg.errors, pg.errors)
            await pg.close()

            # An old price: its age, muted in words.
            pg = await with_currency(dict(M, priceAge="3 h ago"), "eur")
            value = await pg.text_content("#value-line")
            check("value: an old price shows its age", value == "≈ €0.83 · 3 h ago", value)
            await pg.close()

            # A round that accepts nothing (nothing agreed, Tor not there): the
            # last accepted price stays; no error text.
            last = {"rates": {"usd": 50.0}, "age": None, "sources": ["Kraken", "CoinGecko"], "over_tor": False, "at": 1796000000}
            pg = await with_currency(dict(M, noPrice=True, lastPrice=last))
            value = await pg.text_content("#value-line")
            check("value: the last accepted price stays", value == "≈ $1.12", value)
            await pg.close()
            pg = await with_currency(dict(M, noPrice=True))
            check("value: before the first accepted price, no line at all", not await pg.is_visible("#value-line"))
            await pg.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
