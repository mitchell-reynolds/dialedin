// End-to-end check of the real UI against the real engine.
//
// Starts dialedin-devserver (simulated Spotify, sped up), drives the interface in
// Chrome the way a person would, asserts on what the engine reports, and saves
// screenshots to e2e/out. Run with `npm run build && npm run e2e`.

import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const PORT = Number(process.env.DIALEDIN_E2E_PORT ?? 4748);
const RATE = Number(process.env.DIALEDIN_E2E_RATE ?? 60);
const SCALE = Number(process.env.DIALEDIN_E2E_SCALE ?? 1);
const OUT = "e2e/out";
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

mkdirSync(OUT, { recursive: true });
const dataDir = join(tmpdir(), `dialedin-e2e-${Date.now()}`);
const server = spawn("target/debug/dialedin-devserver", ["--port", String(PORT), "--static", "dist", "--data-dir", dataDir], {
  stdio: ["ignore", "inherit", "inherit"],
});

async function rpc(method, params = {}) {
  const res = await fetch(`${BASE}/rpc`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ method, params }),
  });
  const body = await res.json();
  if (!body.ok) throw new Error(`${method}: ${body.error.message}`);
  return body.result;
}

async function until(what, fn, timeoutMs = 120_000) {
  const t0 = Date.now();
  for (;;) {
    const snap = await rpc("app.snapshot");
    if (snap && fn(snap)) return snap;
    if (Date.now() - t0 > timeoutMs) throw new Error(`timed out waiting for: ${what}`);
    await sleep(100);
  }
}

function assert(cond, message) {
  if (!cond) throw new Error(`assertion failed: ${message}`);
  console.log(`  ok  ${message}`);
}

let browser;
let failed = false;
try {
  for (let i = 0; i < 50; i++) {
    try {
      await rpc("app.status");
      break;
    } catch {
      await sleep(100);
    }
  }
  // DIALEDIN_E2E_PROFILE runs Chrome on that profile folder; otherwise on a throwaway one.
  browser = await chromium.launchPersistentContext(process.env.DIALEDIN_E2E_PROFILE ?? "", {
    executablePath: process.env.CHROME_PATH || undefined,
    channel: process.env.CHROME_PATH ? undefined : "chrome",
    args: ["--no-sandbox"],
    viewport: { width: 1180, height: 760 },
    deviceScaleFactor: SCALE,
  });
  const page = await browser.newPage();
  const errors = [];
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  page.on("pageerror", (e) => errors.push(String(e)));
  const shot = (name) => page.screenshot({ path: `${OUT}/${name}.png` });

  console.log("connect screen");
  await page.goto(BASE);
  await page.getByRole("heading", { name: "Connect Spotify" }).waitFor();
  await shot("01-connect");

  // Shared steps. Nothing below may depend on how long it takes: blocks that are
  // looked at for a while are long, and the buttons move the day on.
  const main = page.locator("main");
  const aside = page.locator("aside");
  const bar = page.getByRole("group", { name: "Your Day" });
  const pomoAt = (i) => bar.locator(".pomo").nth(i);
  const names = (snap) => snap.session.phases.filter((p) => p.kind === "focus").map((p) => p.pomo_name);

  async function use(name) {
    const tile = page.locator(".tile", { hasText: name });
    await tile.hover();
    await tile.getByRole("button", { name: "Use" }).click();
  }

  async function makePomo(name, preset, focus, recharge) {
    await page.getByPlaceholder("New pomo").fill(name);
    await page.getByRole("button", { name: preset }).click();
    await page.getByRole("button", { name: "Focus music" }).click();
    await use(focus);
    await page.getByRole("button", { name: "Recharge sounds" }).click();
    await use(recharge);
    await page.getByRole("button", { name: "Save pomo" }).click();
  }

  /** Hold pomo `i`, pull it by dx, dy, let go. `during` runs while it is held. */
  async function drag(i, dx, dy, during = async () => {}) {
    const box = await pomoAt(i).boundingBox();
    const [x, y] = [box.x + box.width / 4, box.y + box.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 4 });
    await page.mouse.move(x + dx, y + dy, { steps: 4 });
    await during();
    await page.mouse.up();
    await page.locator(".held").waitFor({ state: "detached" });
  }

  console.log("demo mode and the tutorial");
  await rpc("demo.start", { rate: RATE });
  await page.getByRole("dialog", { name: "How dialedin Works" }).waitFor();
  await shot("02-how-it-works");
  await page.getByRole("button", { name: "Got it" }).click();
  await page.getByText("Make your first pomo to begin.").waitFor();
  await shot("03-first-run");

  console.log("make pomos");
  await main.getByRole("button", { name: "New pomo" }).click();
  await page.getByRole("button", { name: /Maker mode/ }).click({ button: "right" });
  await page.getByLabel("Preset focus minutes").fill("50");
  await page.getByRole("button", { name: "Save preset" }).click();
  await page.getByRole("button", { name: "Maker mode 50/15" }).waitFor();
  assert((await rpc("app.status")).settings.presets[1].focus_min === 50, "a right-click changes a preset");

  await page.getByRole("button", { name: "Focus music" }).click();
  await page.getByText(/Choosing focus music/).waitFor();
  await aside.getByRole("button", { name: "Settings" }).click();
  await aside.getByRole("button", { name: "Spotify" }).click();
  await page.getByLabel("Search Spotify").waitFor();
  assert((await page.getByText(/Choosing/).count()) === 0, "leaving the Spotify pages ends picking");
  await aside.getByRole("button", { name: "Your Day" }).click();

  await main.getByRole("button", { name: "New pomo" }).click();
  await page.getByRole("button", { name: /Deep Work 90\/25/ }).click();
  await page.getByLabel("Description").fill("One question at a time");
  await page.getByRole("button", { name: "Focus music" }).click();
  await shot("04-pick-focus-music");
  await use("Iron Hours");
  await page.getByRole("button", { name: "Recharge sounds" }).click();
  await page.locator(".tile", { hasText: "Ambient Drift" }).locator(".open").click();
  await page.getByRole("heading", { name: "Ambient Drift" }).waitFor();
  await shot("05-playlist-while-picking");
  await page.getByRole("button", { name: "Use for this Recharge Block" }).click();
  await page.getByRole("button", { name: "Save pomo" }).waitFor();
  await shot("06-new-pomo");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await bar.waitFor();
  const [research] = await rpc("pomos.list");
  assert(research.name === "Iron Hours", "a pomo without a name is called after its focus music");

  await main.getByRole("button", { name: "New pomo" }).click();
  await makePomo("Email", /Manager mode/, "Glass Corridors", "Bhakti Morning");
  await main.getByRole("button", { name: "New pomo" }).click();
  await makePomo("Writing", /Maker mode/, "Ambient Drift", "Rainy Window Jazz");
  await main.getByRole("button", { name: /Email/ }).click();
  assert((await bar.locator(".pomo").count()) === 4, "new pomos and clicked ones go to the end of the day");

  console.log("set up a day");
  await page.getByPlaceholder("Name this day").fill("Monday");
  await page.getByRole("button", { name: "Save day" }).click();
  await aside.getByRole("button", { name: "Monday" }).waitFor();
  const ids = Object.fromEntries((await rpc("pomos.list")).map((p) => [p.name, p.id]));
  const order = (...n) => n.map((x) => ids[x]).join();
  const day = async () => (await rpc("days.list"))[0].pomos.join();
  assert((await day()) === order("Iron Hours", "Email", "Writing", "Email"), "the day is saved in order");

  const width = (await bar.boundingBox()).width;
  await drag(2, -width, 0);
  await drag(3, 0, 200, () => shot("07-drag-to-delete"));
  await page.getByRole("button", { name: "Save day" }).click();
  await sleep(300);
  assert((await day()) === order("Writing", "Iron Hours", "Email"), "dragging reorders a day, and dragging down deletes");
  await pomoAt(0).locator("button").first().focus();
  await page.keyboard.press("Alt+ArrowRight");
  await page.getByRole("button", { name: "Save day" }).click();
  await sleep(300);
  assert((await day()) === order("Iron Hours", "Writing", "Email"), "the keyboard moves pomos too");

  await aside.getByTitle("Edit Email").click();
  await page.getByLabel("Recharge Block minutes").fill("10");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await aside.getByRole("button", { name: "New day" }).click();
  await page.getByText("Click a pomo to add it to your day.").waitFor();
  await aside.getByRole("button", { name: "Monday" }).click();
  await bar.waitFor();
  assert((await bar.getByRole("button", { name: /Recharge, 10 minutes/ }).count()) === 1, "a changed pomo changes the days that use it");
  await shot("08-day");

  console.log("focus");
  await page.getByRole("button", { name: "Start day" }).click();
  let snap = await until("focus running", (s) => s.session?.status === "running" && s.playback?.is_playing);
  assert(names(snap).join() === "Iron Hours,Writing,Email" && snap.session.phases.length === 6, "three pomos make six blocks");
  await page.getByRole("button", { name: "Go to recharge" }).waitFor();
  assert((await page.getByRole("img", { name: /Then/ }).textContent()) === "25", "the second number is the recharge that follows");
  await page.getByText("Queue", { exact: true }).waitFor();
  await page.locator("footer").getByText("Iron Hours").waitFor();
  await shot("09-focus");

  for (const i of [0, 1]) await pomoAt(i).locator("button").last().click();
  await page.getByText(/Music is locked in/).first().waitFor();
  assert((await page.getByText(/Choosing/).count()) === 0, "no block's music can change during focus");
  await aside.getByRole("button", { name: "Spotify" }).click();
  await page.getByLabel("Search Spotify").fill("glass");
  await page.getByRole("heading", { name: "Playlists" }).waitFor();
  await shot("10-search-during-focus");
  const glass = page.locator(".tile", { hasText: "Glass Corridors" });
  await glass.hover();
  await glass.getByRole("button", { name: /Play/ }).click();
  await sleep(500);
  assert((await rpc("app.snapshot")).playback.context_uri.endsWith("simpl0"), "playing other music during focus is refused");
  await aside.getByRole("button", { name: "Your Day" }).click();

  await drag(2, -width, 0);
  snap = await until("pomos moved", (s) => names(s).join() === "Iron Hours,Email,Writing");
  await drag(0, width, 0);
  await drag(0, 0, 200);
  assert(names(await rpc("app.snapshot")).join() === "Iron Hours,Email,Writing", "the running pomo stays where it is");
  await drag(2, 0, 200);
  await until("pomo deleted", (s) => names(s).join() === "Iron Hours,Email");

  console.log("the timer ignores a pause");
  await page.locator("footer").getByRole("button", { name: "Pause" }).click();
  await until("paused", (s) => s.playback?.is_playing === false);
  const ends = (await rpc("app.snapshot")).session.timer_ends_ms;
  const shown = await page.getByRole("timer").textContent();
  await sleep(1_000);
  assert(shown !== (await page.getByRole("timer").textContent()), "the timer runs while paused");
  assert(ends === (await rpc("app.snapshot")).session.timer_ends_ms, "the pause does not move the end");
  await page.locator("footer").getByRole("button", { name: "Play" }).click();
  snap = await until("playing", (s) => s.playback?.is_playing);
  await page.locator("footer").getByRole("button", { name: "Next" }).click();
  await until("song changed", (s) => s.playback?.item?.uri !== snap.playback.item.uri);

  console.log("recharge");
  await page.getByRole("button", { name: "Go to recharge" }).click();
  await until("recharge", (s) => s.session.current === 1 && s.playback?.context_uri?.endsWith("simpl3"));
  for (let i = 0; i < 3; i++) await page.getByRole("button", { name: "+5 min" }).click();
  await shot("11-recharge");
  await pomoAt(0).locator("button").last().click();
  await page.getByText(/Choosing recharge sounds/).waitFor();
  await use("Bhakti Morning");
  await until("this block's music changed", (s) => s.playback?.context_uri?.endsWith("simpl4"));
  await pomoAt(1).locator("button").first().click();
  await use("Iron Hours");
  snap = await until("a later block's music changed", (s) => s.session.phases[2].source.name === "Iron Hours");
  assert(snap.session.phases[3].source.name === "Bhakti Morning", "only the clicked block changed");

  console.log("add a pomo");
  await page.getByRole("button", { name: "Add pomo" }).click();
  await page.getByText("Add one of your pomos, or make a new one.").waitFor();
  await shot("12-add-pomo");
  await main.getByRole("button", { name: /Writing/ }).click();
  await until("pomo added", (s) => names(s).join() === "Iron Hours,Email,Writing");
  await drag(2, 0, 200);
  await until("pomo deleted", (s) => names(s).length === 2);

  console.log("finish");
  await page.getByRole("button", { name: "Go to focus" }).click();
  const focus = await until("second focus", (s) => s.session.current === 2);
  snap = await until("last block", (s) => s.session.current === 3);
  const ran = (snap.session.phases[2].end_ms - focus.session.phases[2].start_ms) / 60_000;
  assert(ran >= 23.7 && ran <= 27.6, `a focus block left alone ran ${ran.toFixed(1)} min, inside the 25 min window`);
  snap = await until("done", (s) => s.session?.status === "done");
  assert(snap.playback.is_playing === false, "music is paused at the end");
  assert(snap.playback.device.volume_percent === 70, "volume is back after the fade");
  await page.getByRole("heading", { name: "Day complete" }).waitFor();
  await shot("13-done");
  await page.getByRole("button", { name: "Done", exact: true }).click();

  console.log("other pages");
  await aside.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "dialedin" }).waitFor();
  await shot("14-settings");
  await aside.getByRole("button", { name: "Spotify" }).click();
  await page.getByRole("tab", { name: "Artists" }).click();
  await page.locator(".tile", { hasText: "Anvil Choir" }).locator(".open").click();
  await page.getByRole("heading", { name: "Albums and singles" }).waitFor();
  await shot("15-artist");

  assert(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nAll checks passed. Screenshots are in e2e/out.");
} catch (e) {
  failed = true;
  console.error(`\nFAILED: ${e.message}`);
  try {
    const pages = browser?.pages() ?? [];
    if (pages.length) await pages[pages.length - 1].screenshot({ path: `${OUT}/failure.png` });
  } catch {}
} finally {
  await browser?.close();
  server.kill();
  rmSync(dataDir, { recursive: true, force: true });
  process.exit(failed ? 1 : 0);
}
