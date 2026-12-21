"""UI test: Send has Max and Include the network fee, as Lock it Mac.
Run: python3 tests/ui/send_max_test.py"""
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
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8786"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8786"
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox"])
            M = {"lockOpen": True, "current": "main", "wallets": [{"id": "main", "name": "Lock it", "birthday": 3100000, "watch_only": False, "main": True}]}
            pg = await (await b.new_context(viewport={"width": 720, "height": 700})).new_page()
            errors = []
            pg.on("pageerror", lambda e: errors.append(str(e)))
            await pg.add_init_script("window.__m = " + json.dumps(M) + ";")
            await pg.goto(base + "/ui/index.html")
            await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
            await pg.wait_for_timeout(900)
            prepared = lambda: pg.evaluate("window.__m.prepared || []")

            await pg.click("#home-send"); await pg.wait_for_timeout(300)
            check("Max button shown", await pg.is_visible("#send-max"))
            check("fee checkbox shown, off", await pg.is_visible("#send-fee-included") and not await pg.is_checked("#send-fee-included"))
            check("fee text says include", (await pg.text_content("#send-fee-text")) == "Include the network fee in this amount")
            await pg.fill("#send-to", "u1receiverexample")

            # Fee included.
            await pg.fill("#send-amount", "0.005"); await pg.check("#send-fee-included"); await pg.wait_for_timeout(100)
            check("fee text explains", "receiver gets this minus the fee" in (await pg.text_content("#send-fee-text")))
            await pg.click("#send-next"); await pg.wait_for_timeout(400)
            last = (await prepared())[-1]
            check("fee included asked", last.get("feeIncluded") is True and last.get("max") is False and last.get("amount") == "0.005", last)
            # Lock it Mac WP7-02: every digit, and what stays, on the single receipt.
            check("receipt: fee with every digit", (await pg.text_content("#plan-fee")) == "0.00015 ZEC", await pg.text_content("#plan-fee"))
            check("receipt: what stays locked", (await pg.text_content("#plan-stays")) == "0.01225 ZEC", await pg.text_content("#plan-stays"))
            await pg.click("#send-back"); await pg.wait_for_timeout(200)

            # Max.
            await pg.click("#send-max"); await pg.wait_for_timeout(100)
            check("Max fills the available amount", (await pg.input_value("#send-amount")) != "" and await pg.evaluate("document.getElementById('send-amount').readOnly"))
            check("Max explains the fee", await pg.is_visible("#send-max-note"))
            check("fee checkbox hidden with Max", not await pg.is_visible("#send-fee-included"))
            await pg.click("#send-next"); await pg.wait_for_timeout(400)
            last = (await prepared())[-1]
            check("Max asked, fee not included twice", last.get("max") is True and last.get("feeIncluded") is False, last)
            await pg.click("#send-back"); await pg.wait_for_timeout(200)
            await pg.click("#send-max"); await pg.wait_for_timeout(100)
            check("Max off: empty and editable again", (await pg.input_value("#send-amount")) == "" and not await pg.evaluate("document.getElementById('send-amount').readOnly"))
            check("fee checkbox back", await pg.is_visible("#send-fee-included"))

            # Plain amount.
            await pg.uncheck("#send-fee-included"); await pg.fill("#send-amount", "0.002")
            await pg.click("#send-next"); await pg.wait_for_timeout(400)
            last = (await prepared())[-1]
            check("plain amount", last.get("max") is False and last.get("feeIncluded") is False and last.get("amount") == "0.002", last)
            await pg.click("#send-back"); await pg.wait_for_timeout(200)

            # Max does not leak into Several recipients, and reopening resets it.
            await pg.click("#send-max"); await pg.click("#send-several"); await pg.wait_for_timeout(300)
            first = await pg.evaluate("[...document.querySelectorAll('#batch-rows .batch-row')][0].querySelectorAll('input')[1].value")
            check("Several: no Max amount carried", first == "", first)
            await pg.click("#batch-one"); await pg.wait_for_timeout(200)
            check("back to one: Max off", not await pg.evaluate("document.getElementById('send-amount').readOnly"))
            await pg.keyboard.press("Escape"); await pg.wait_for_timeout(200)
            await pg.click("#home-send"); await pg.wait_for_timeout(300)
            check("reopened: Max off, fee off", not await pg.evaluate("document.getElementById('send-amount').readOnly") and not await pg.is_checked("#send-fee-included"))
            if os.environ.get("SHOTS"):
                await pg.click("#send-max"); await pg.wait_for_timeout(100)
                await pg.screenshot(path=os.environ["SHOTS"] + "/send_max.png")
            check("no page errors", not errors, errors)
            await b.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
