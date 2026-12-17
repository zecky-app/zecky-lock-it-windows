"""UI test: tap a payment in Activity to see its details and copy its
transaction ID (beta 15, as on Lock it Mac). Tap again to close.
Run from the app folder: python3 tests/ui/activity_details_test.py"""
import asyncio, json, os, shutil, subprocess, sys, tempfile, time
from playwright.async_api import async_playwright

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.dirname(os.path.dirname(HERE))
results = []

def check(name, ok, detail=""):
    results.append((name, ok))
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"  ({detail})"))

TXID_IN = "2001ac8bb134496d94fffe4411c75736e4fd42c4d4f79095ae02a2a25a6d1c01"
TXID_OUT = "fa0746ccc39bc0c8c7d3d1c6e47d5386d38790b0b8aadc3d430d84d6bcf795a2"
WHEN = 1797535037  # 17 Dec 2026
ACTIVITY = [
    {"txid": TXID_OUT, "height": None, "change": -2000000, "time": None, "expired": False, "fee": 2000,
     "tex_receiver": None, "tex_step": None, "title": "Released"},
    {"txid": TXID_IN, "height": 3687170, "change": 1000000, "time": WHEN, "expired": False, "fee": None,
     "tex_receiver": None, "tex_step": None, "title": "Locked"},
    {"txid": "ee" * 32, "height": None, "change": -500000, "time": None, "expired": True, "fee": 2000,
     "tex_receiver": None, "tex_step": None, "title": "Released"},
]

async def page_with(browser, base, m, hidden=False):
    ctx = await browser.new_context(timezone_id="Europe/Amsterdam", viewport={"width": 720, "height": 820})
    await ctx.grant_permissions(["clipboard-read", "clipboard-write"], origin=base)
    pg = await ctx.new_page()
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    await pg.add_init_script("window.__m = " + json.dumps(m) + ";")
    await pg.goto(base + "/ui/index.html")
    await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
    await pg.wait_for_timeout(4500)
    if hidden:
        await pg.evaluate("prefs.hidden = true")
    await pg.evaluate("renderActivity(); openSheet('activity')")
    await pg.wait_for_timeout(300)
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
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox"])
            pg = await page_with(b, base, {"activity": ACTIVITY, "current": None})
            rows = pg.locator("#activity-list > li")
            check("three payments", await rows.count() == 3, await rows.count())
            check("details closed at first", await pg.locator(".activity-details:visible").count() == 0)

            await rows.nth(0).click(); await pg.wait_for_timeout(150)
            d0 = rows.nth(0).locator(".activity-details")
            check("tap opens the details", await d0.is_visible())
            text = await d0.inner_text()
            check("waiting status", "Waiting for a block" in text, text)
            check("fee shown for a payment out", "Network fee" in text and "0.00002" in text, text)
            check("full transaction ID shown", TXID_OUT in text, text)
            check("aria-expanded true", await rows.nth(0).get_attribute("aria-expanded") == "true")

            await d0.locator(".copy-txid").click(); await pg.wait_for_timeout(200)
            copied = await pg.evaluate("navigator.clipboard.readText()")
            check("Copy puts the transaction ID on the clipboard", copied == TXID_OUT, copied)
            check("button says Copied", (await d0.locator(".copy-txid").text_content()) == "Copied")
            check("Copy does not close the details", await d0.is_visible())

            await pg.evaluate("renderActivity()"); await pg.wait_for_timeout(150)
            d0 = pg.locator("#activity-list > li").nth(0).locator(".activity-details")
            check("stays open when the list is redrawn (refresh)", await d0.is_visible())
            await d0.locator(".txid").click(); await pg.wait_for_timeout(150)
            check("clicking inside the details (to select the ID) keeps them open", await d0.is_visible())
            await pg.locator("#activity-list > li").nth(0).locator(".what").click(); await pg.wait_for_timeout(150)
            check("tap again closes", not await d0.is_visible())
            await pg.evaluate("renderActivity()"); await pg.wait_for_timeout(150)
            check("closed stays closed after a redraw", not await pg.locator("#activity-list > li").nth(0).locator(".activity-details").is_visible())

            await rows.nth(1).click(); await pg.wait_for_timeout(150)
            t1 = await rows.nth(1).locator(".activity-details").inner_text()
            check("confirmed: status, block, date", "Confirmed" in t1 and "3,687,170" in t1 and "17 Dec 2026" in t1, t1)
            check("no fee line for a payment in", "Network fee" not in t1, t1)

            await rows.nth(2).click(); await pg.wait_for_timeout(150)
            t2 = await rows.nth(2).locator(".activity-details").inner_text()
            check("expired status", "Did not go through (expired)" in t2, t2)

            await rows.nth(1).focus(); await pg.keyboard.press("Enter"); await pg.wait_for_timeout(150)
            check("Enter on the line toggles too", not await rows.nth(1).locator(".activity-details").is_visible())
            check("no page errors", not pg.errors, pg.errors)
            await pg.close()

            pg = await page_with(b, base, {"activity": ACTIVITY, "current": None}, hidden=True)
            await pg.evaluate("renderActivity()")
            row = pg.locator("#activity-list > li").nth(0)
            await row.click(); await pg.wait_for_timeout(150)
            t = await row.locator(".activity-details").inner_text()
            check("hidden amounts: fee hidden too", "0.00002" not in t, t)
            check("hidden amounts: ID still there", TXID_OUT in t, t)
            await pg.close()
            await b.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
