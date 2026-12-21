"""UI test: pay several recipients in one transaction (Lock it Mac build 18):
the link next to To, rows with red marks, saved names, Same amount, the
address book, notes, removing rows, the receipt, pasting several addresses,
importing a list, a pasted ZIP-321 request, Activity's one line that opens to
every recipient, and Settings › Business › Pay several recipients.
Run from the app folder: python3 tests/ui/several_test.py"""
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
    server = subprocess.Popen([sys.executable, "-m", "http.server", "8781"], cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
    base = "http://localhost:8781"
    try:
        async with async_playwright() as p:
            b = await p.chromium.launch(channel="chrome", args=["--no-sandbox", "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"])

            U1, U2, U3 = "u1aaaaaaaaaaaaaaa", "u1bbbbbbbbbbbbbbb", "u1ccccccccccccccc"
            CONTACTS = [{"name": "Bob", "address": "u1bobbobbobbobbob"}, {"name": "Ann", "address": "u1annannannannann"}]
            M = {"lockOpen": True, "current": "main", "wallets": [{"id": "main", "name": "Lock it", "birthday": 3100000, "watch_only": False, "main": True}], "contacts": CONTACTS}

            async def open_send(pg):
                await pg.click("#home-send"); await pg.wait_for_timeout(300)

            async def rows(pg):
                return await pg.evaluate("[...document.querySelectorAll('#batch-rows .batch-row')].map(li => [...li.querySelectorAll('input')].map(i => i.value))")

            # 1. The link: what is typed becomes row 1.
            pg = await page_with(b, base, M)
            await open_send(pg)
            check("link: Several recipients next to To", await pg.is_visible("#send-several"))
            await pg.fill("#send-to", U1); await pg.fill("#send-amount", "0.1")
            await pg.click("#send-several"); await pg.wait_for_timeout(300)
            check("screen: title", (await pg.text_content("#send-title")) == "Send to several")
            r = await rows(pg)
            check("screen: typed address and amount are row 1", r[0][:2] == [U1, "0.1"] and len(r) == 2, r)
            # A wrong row turns red only once both fields are filled.
            inputs = pg.locator("#batch-rows .batch-row").nth(1).locator("input")
            await inputs.nth(0).fill("nobody"); await pg.wait_for_timeout(500)
            check("red: not while the amount is empty", not await pg.evaluate("document.querySelectorAll('#batch-rows .bad').length"))
            await inputs.nth(1).fill("0.2"); await pg.wait_for_timeout(500)
            bad = await pg.evaluate("[...document.querySelectorAll('#batch-rows .batch-row')].map(li => li.classList.contains('bad'))")
            check("red: row 2 once both are filled", bad == [False, True], bad)
            check("red: says why, numbered from 1", "Recipient 2 is not a valid Zcash address or a saved name." in await pg.inner_text("#batch-rows"))
            # A saved name is fine; Same amount for every row.
            await inputs.nth(0).fill("Bob"); await pg.wait_for_timeout(500)
            check("saved name: accepted", not await pg.evaluate("document.querySelectorAll('#batch-rows .bad').length"))
            await pg.click("#batch-same"); await pg.fill("#batch-same-amount", "0.25"); await pg.click("#batch-same-apply"); await pg.wait_for_timeout(200)
            check("same amount: every row", [x[1] for x in await rows(pg)] == ["0.25", "0.25"])
            # Address book: tick several.
            await pg.click("#batch-book"); await pg.wait_for_timeout(200)
            await pg.click("#batch-book-all"); await pg.click("#batch-book-add"); await pg.wait_for_timeout(300)
            check("address book: All adds every saved name", [x[0] for x in await rows(pg)] == [U1, "Bob", "Bob", "Ann"], await rows(pg))
            # A note on demand.
            await pg.locator("#batch-rows .batch-row").nth(0).locator("button", has_text="Note").click(); await pg.wait_for_timeout(100)
            await pg.locator("#batch-rows .batch-row").nth(0).locator(".note-input").fill("Rent")
            # Remove a row.
            await pg.locator("#batch-rows .batch-row").nth(3).locator("button[aria-label='Remove recipient 4']").click(); await pg.wait_for_timeout(200)
            check("remove: three rows left", len(await rows(pg)) == 3)
            await pg.locator("#batch-rows .batch-row").nth(2).locator("input").nth(1).fill("0.5"); await pg.wait_for_timeout(400)
            # The receipt: every row exact, totals, the all-or-none note, the button.
            await pg.click("#send-next"); await pg.wait_for_timeout(400)
            receipt = await pg.inner_text("#batch-receipt")
            check("receipt: each row exact to the zat", receipt.count("0.250 ZEC") == 2 and "0.500 ZEC" in receipt and "0.0002 ZEC" in receipt, receipt)
            check("receipt: the note", "Note: Rent" in receipt, receipt)
            check("receipt: payments in one transaction", "3, in one transaction" in receipt, receipt)
            check("receipt: totals", "They receive in total" in receipt and "Network fee" in receipt and "Total sent" in receipt and "Stays locked" in receipt, receipt)
            check("receipt: all of them, or none", "All of them, or none: one transaction pays every row above." in receipt)
            check("button: Send to 3 recipients", (await pg.text_content("#send-next")) == "Send to 3 recipients")
            check("no per-payment Tor box (Settings decide, as on the Mac)", await pg.query_selector("#send-tor") is None)
            sent_rows = await pg.evaluate("window.__m.batch")
            check("engine asked with the rows (name resolved on the Rust side)", [x["to"] for x in sent_rows if x["to"]] == [U1, "Bob", "Bob"], sent_rows)
            await pg.click("#send-next"); await pg.wait_for_timeout(600)
            check("send: the same wallet_send as one recipient", any(c[0] == "wallet_send" for c in await pg.evaluate("window.__calls")))
            check("no page errors (screen)", not pg.errors, pg.errors)
            await pg.close()

            # 2. Pasting several addresses into the one-recipient To field.
            pg = await page_with(b, base, M)
            await open_send(pg)
            await pg.fill("#send-amount", "0.01")
            await pg.fill("#send-to", f"{U1}\n{U2}, {U3}"); await pg.wait_for_timeout(500)
            r = await rows(pg)
            check("paste into To: opens the screen, a row each", [x[0] for x in r] == [U1, U2, U3], r)
            check("paste into To: the typed amount goes to each", [x[1] for x in r] == ["0.01"] * 3, r)
            # Import a list; one bad line refuses all of it.
            await pg.click("#batch-import")
            await pg.fill("#batch-import-text", "address,amount,note\nu1ddddddddddddddd, 0.3, Bonus\nu1eeeeeeeeeeeeeee, abc")
            await pg.click("#batch-import-add"); await pg.wait_for_timeout(300)
            check("import: a bad line stops the list, with its number", "Line 3 of the list" in await pg.text_content("#send-message") and len(await rows(pg)) == 3)
            await pg.fill("#batch-import-text", "address,amount,note\nu1ddddddddddddddd, 0.3, Bonus")
            await pg.click("#batch-import-add"); await pg.wait_for_timeout(300)
            r = await rows(pg)
            check("import: rows added after the others", len(r) == 4 and r[3][0] == "u1ddddddddddddddd" and r[3][2] == "Bonus", r)
            # Back to one recipient: row 1 goes back to the form.
            await pg.click("#batch-one"); await pg.wait_for_timeout(200)
            check("One recipient: back to the form with row 1", (await pg.input_value("#send-to")) == U1 and await pg.is_visible("#send-form"))
            check("no page errors (paste)", not pg.errors, pg.errors)
            await pg.close()

            # 3. A pasted request for several recipients opens the screen, editable.
            pg = await page_with(b, base, M)
            await open_send(pg)
            await pg.fill("#send-to", f"zcash:?address.1={U1}&amount.1=0.0001&address.2={U2}&amount.2=0.0002&memo.2=SGVsbG8&address.3={U3}&amount.3=0.0003"); await pg.wait_for_timeout(500)
            r = await rows(pg)
            check("request: three rows", [x[0] for x in r] == [U1, U2, U3], r)
            check("request: amounts and note", [x[1] for x in r] == ["0.0001", "0.0002", "0.0003"] and "Hello" in [v for x in r for v in x], r)
            check("request: says to check every row", "Check every row before sending" in await pg.text_content("#send-message"))
            await pg.close()

            # 4. Activity: one line that opens to every recipient.
            ACT = [{"txid": "ab12", "height": 3609479, "change": -620000, "time": 1795589352, "expired": False, "fee": 20000, "tex_receiver": None, "tex_step": None, "title": "Sent to 3 recipients", "recipients": 3}]
            PAID = [{"to": "Bob", "address": "u1bobbobbobbobbob", "amount": 300000, "note": "Rent"}, {"to": U2, "address": U2, "amount": 200000, "note": None}, {"to": U3, "address": U3, "amount": 100000, "note": None}]
            pg = await page_with(b, base, dict(M, activity=ACT, paidLines=PAID))
            await pg.wait_for_timeout(4500)
            await pg.click("#open-activity"); await pg.wait_for_timeout(300)
            listing = await pg.inner_text("#activity-list")
            check("activity: one line, Sent to 3 recipients", "Sent to 3 recipients" in listing and "3 recipients · Show" in listing, listing)
            await pg.click(".show-recipients"); await pg.wait_for_timeout(300)
            listing = await pg.inner_text("#activity-list")
            check("activity: opens to every recipient with amount and note", "Bob" in listing and "Rent" in listing and "0.003 ZEC" in listing and "0.002 ZEC" in listing and "0.001 ZEC" in listing, listing)
            check("no page errors (activity)", not pg.errors, pg.errors)
            await pg.close()

            # 5. Settings › Business › Pay several recipients: lock open first.
            pg = await page_with(b, base, dict(M, lockOpen=False))
            await pg.click("#open-settings"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=business]"); await pg.click("[data-go=biz-several]"); await pg.wait_for_timeout(200)
            check("business: lock closed: says so, button off", "Open the lock first" in await pg.text_content("#biz-several-note") and await pg.is_disabled("#biz-several"))
            await pg.close()
            pg = await page_with(b, base, M)
            await pg.click("#open-settings"); await pg.wait_for_timeout(300)
            await pg.click("[data-go=business]"); await pg.click("[data-go=biz-several]"); await pg.wait_for_timeout(200)
            await pg.click("#biz-several"); await pg.wait_for_timeout(400)
            check("business: opens the several-recipients screen", await pg.is_visible("#send-batch") and (await pg.text_content("#send-title")) == "Send to several")
            check("no page errors (business)", not pg.errors, pg.errors)
            await pg.close()
    finally:
        server.terminate()
    failed = [n for n, ok in results if not ok]
    print(f"{len(results) - len(failed)} passed, {len(failed)} failed")
    sys.exit(1 if failed else 0)

asyncio.run(main())
