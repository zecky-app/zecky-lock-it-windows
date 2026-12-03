"""UI test: on a small laptop screen the check before sending scrolls and\nSend stays in view (Acer, 3 Dec). Run: python3 tests/ui/small_screen_test.py"""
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
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8782"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8782"
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox"])
            M = {"lockOpen": True, "current": "main", "wallets": [{"id": "main", "name": "Lock it", "birthday": 3100000, "watch_only": False, "main": True}]}
            for height in (700, 600):
                pg = await (await b.new_context(viewport={"width": 720, "height": height})).new_page()
                errors = []
                pg.on("pageerror", lambda e: errors.append(str(e)))
                await pg.add_init_script("window.__m = " + json.dumps(M) + ";")
                await pg.goto(base + "/ui/index.html")
                await pg.add_style_tag(content="*{animation:none!important;transition:none!important}")
                await pg.wait_for_timeout(900)
                await pg.click("#home-send"); await pg.wait_for_timeout(300)
                await pg.click("#send-several"); await pg.wait_for_timeout(300)
                await pg.click("#batch-import"); await pg.wait_for_timeout(200)
                lines = "\n".join(f"u1{chr(97 + i) * 210}, 0.0001, Windows batch test {i + 1}/10" for i in range(10))
                await pg.fill("#batch-import-text", lines); await pg.click("#batch-import-add"); await pg.wait_for_timeout(600)
                n = await pg.evaluate("document.querySelectorAll('#batch-rows .batch-row').length")
                check(f"{height}px: ten rows imported", n == 10, n)
                await pg.click("#send-next"); await pg.wait_for_timeout(500)
                if os.environ.get("SHOTS"): await pg.screenshot(path=os.environ["SHOTS"] + f"/check{height}.png")
                check(f"{height}px: the check is shown", await pg.is_visible("#batch-receipt"))
                fits = await pg.evaluate("""() => {
                  const r = document.getElementById('send-next').getBoundingClientRect();
                  const s = document.getElementById('sheet-send').getBoundingClientRect();
                  return r.bottom <= innerHeight && r.bottom <= s.bottom && r.top >= s.top && s.top >= 0;
                }""")
                check(f"{height}px: Send stays in view", fits)
                inview = await pg.evaluate("""() => {
                  const box = document.getElementById('batch-receipt').getBoundingClientRect();
                  return ['batch-fee', 'batch-total', 'batch-stays'].map(id => {
                    const r = document.getElementById(id).getBoundingClientRect();
                    return r.height > 0 && r.top >= box.top && r.bottom <= box.bottom + 1 && r.bottom <= innerHeight;
                  });
                }""")
                check(f"{height}px: fee, total and stays locked in view without scrolling", inview == [True, True, True], inview)
                lines = await pg.evaluate("(() => { const l = document.getElementById('batch-lines'); return [l.scrollHeight > l.clientHeight, l.clientHeight]; })()")
                check(f"{height}px: only the list scrolls", lines[0] and lines[1] >= 72, lines)
                nums = await pg.evaluate("[...document.querySelectorAll('#batch-lines .who')].map(e => Math.round(e.getBoundingClientRect().left))")
                check(f"{height}px: addresses line up for 1 to 10", len(set(nums)) == 1, nums)
                clear = await pg.evaluate("""() => {
                  const a = [...document.querySelectorAll('#batch-lines .amount, #batch-lines li > :last-child')][0].getBoundingClientRect();
                  const l = document.getElementById('batch-lines');
                  return a.right <= l.getBoundingClientRect().left + l.clientWidth + 1;
                }""")
                check(f"{height}px: amounts clear of the scrollbar", clear)
                top = await pg.evaluate("document.getElementById('sheet-send').getBoundingClientRect().top")
                check(f"{height}px: box starts below the title", top >= 44, top)
                check(f"{height}px: no page errors", not errors, errors)
                await pg.close()
            await b.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
