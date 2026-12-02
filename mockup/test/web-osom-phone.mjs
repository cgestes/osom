// Drives osom-web's phone layout with a finger as a phone's browser sends
// it: touches, its pointer events cancelled once it pans. Pulling Today
// down from its top reads the space again; a short move is only a scroll.
//
//   scripts/dev-osom-server-zeroclaw.sh                 (one terminal)
//   scripts/dev-osom --web                              (another)
//   npm --prefix mockup run test:web:osom               (or pass osom-web's URL)
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const base = process.argv[2] || "http://127.0.0.1:8080/";
const browser = await chromium.launch({ channel: process.env.MARGIN_CHROME_CHANNEL || "chrome" });

try {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", message => message.type() === "error" && errors.push(message.text()));
  await page.goto(base);
  await page.waitForSelector("#phone-today", { timeout: 300000 });
  await page.waitForTimeout(1000);

  const cdp = await context.newCDPSession(page);
  const finger = (type, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: 195, y }] });
  const drag = async (from, to) => {
    await finger("touchStart", from);
    for (let y = from; y <= to; y += 10) await finger("touchMove", y);
  };
  // What the shelf over the list says, read at once: it goes as the refresh ends.
  const shelf = () => page.evaluate(() => document.getElementById("phone-pull")?.textContent.trim() ?? null);
  const until = async (what, done) => {
    for (const deadline = Date.now() + 5000; Date.now() < deadline; await page.waitForTimeout(20)) {
      if (done(await shelf())) return;
    }
    assert.fail(`${what}: the shelf says ${JSON.stringify(await shelf())}`);
  };

  // A long pull: the shelf says to let go, and letting go reads the space.
  await drag(300, 470);
  assert.equal(await shelf(), "Release to refresh");
  await finger("touchEnd");
  await until("letting go refreshes", text => text === "Refreshing…");
  await until("the refresh ends", text => text === null);

  // A short move scrolls: the shelf goes with the finger, and nothing is read.
  await drag(300, 330);
  assert.equal(await shelf(), "Pull to refresh");
  await finger("touchEnd");
  for (let i = 0; i < 30; i++, await page.waitForTimeout(20)) {
    assert.notEqual(await shelf(), "Refreshing…", "a short move refreshes nothing");
  }
  assert.equal(await shelf(), null);

  assert.deepEqual(errors, [], "no errors on the page");
  console.log("osom-web on a phone: a finger's pull refreshes, a short move does not");
} finally {
  await browser.close();
}
