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
  browser = await chromium.launch({
    executablePath: process.env.CHROME_PATH || undefined,
    channel: process.env.CHROME_PATH ? undefined : "chrome",
    args: ["--no-sandbox"],
  });
  const page = await browser.newPage({ viewport: { width: 1180, height: 760 }, deviceScaleFactor: SCALE });
  const errors = [];
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  page.on("pageerror", (e) => errors.push(String(e)));
  const shot = (name) => page.screenshot({ path: `${OUT}/${name}.png` });

  console.log("connect screen");
  await page.goto(BASE);
  await page.getByRole("heading", { name: "Connect Spotify" }).waitFor();
  await shot("01-connect");

  console.log("demo mode and the tutorial");
  await rpc("demo.start", { rate: RATE });
  await page.getByRole("dialog", { name: "How DialedIn works" }).waitFor();
  await shot("02-how-it-works");
  await page.getByRole("button", { name: "Got it" }).click();
  await page.getByRole("heading", { name: "Start with a split" }).waitFor();
  await shot("03-first-run");

  console.log("create a split");
  await page.locator(".preset", { hasText: "Classic" }).click();
  await page.getByRole("heading", { name: "New split" }).waitFor();
  await page.getByRole("button", { name: /Pick focus music/ }).click();
  await page.getByRole("heading", { name: "Library" }).waitFor();
  await page.locator(".tile", { hasText: "Iron Hours" }).hover();
  await shot("04-pick-focus-music");
  await page.locator(".tile", { hasText: "Iron Hours" }).getByRole("button", { name: "Use" }).click();
  await page.getByRole("button", { name: /Pick rest music/ }).click();
  await page.locator(".tile", { hasText: "Ambient Drift" }).locator(".open").click();
  await page.getByRole("heading", { name: "Ambient Drift" }).waitFor();
  await shot("05-playlist-while-picking");
  await page.getByRole("button", { name: "Use for rest" }).click();
  await page.getByRole("heading", { name: "New split" }).waitFor();
  await shot("06-split-editor");
  await page.getByRole("button", { name: "Save split" }).click();

  console.log("build and start a stack");
  await page.getByRole("heading", { name: "Stack", exact: true }).waitFor();
  await page.getByRole("button", { name: "One more" }).click();
  await page.getByText(/Ends about/).waitFor();
  await shot("07-stack");
  const splits = await rpc("splits.list");
  assert(splits.length === 1 && splits[0].name === "Iron Hours 25/5", "the split was saved with an automatic name");
  await page.getByRole("button", { name: "Start the stack" }).click();
  let snap = await until("focus running", (s) => s.session?.status === "running" && s.playback?.is_playing);
  assert(snap.session.phases.length === 4, "two repeats make four blocks");
  assert(snap.session.locked, "focus is locked");
  await page.getByRole("heading", { name: "Focus" }).waitFor();
  await sleep(4_000 * (60 / RATE));
  await shot("08-focus");

  console.log("skip songs, browse while focused");
  const before = (await rpc("app.snapshot")).playback.item.uri;
  await page.getByRole("button", { name: "Next" }).click();
  await until("song changed", (s) => s.playback?.item?.uri !== before);
  await page.getByRole("button", { name: "Search" }).click();
  await page.getByLabel("Search Spotify").fill("glass");
  await page.getByRole("heading", { name: "Playlists" }).waitFor();
  await shot("09-search-during-focus");
  await page.locator(".tile", { hasText: "Glass Corridors" }).hover();
  await page.locator(".tile", { hasText: "Glass Corridors" }).getByRole("button", { name: /Play/ }).click();
  await page.getByText(/Focus is locked/).waitFor();
  assert((await rpc("app.snapshot")).playback.context_uri.endsWith("simpl0"), "playing other music during focus is refused");
  await shot("10-locked");
  await page.locator("aside").getByRole("button", { name: /Session/ }).click();

  console.log("rest block");
  snap = await until("rest", (s) => s.session?.current === 1, 240_000);
  const f = snap.session.phases[0];
  const ran = (f.end_ms - f.start_ms) / 60000;
  assert(ran >= 23.7 && ran <= 27.6, `focus ran ${ran.toFixed(1)} min, inside the 25 min window`);
  await page.getByRole("heading", { name: "Rest" }).waitFor();
  await sleep(1_500 * (60 / RATE));
  await shot("11-rest");
  await page.getByRole("button", { name: "Change music" }).click();
  await page.locator(".tile", { hasText: "Bhakti Morning" }).hover();
  await page.locator(".tile", { hasText: "Bhakti Morning" }).getByRole("button", { name: "Use" }).click();
  snap = await until("rest music swapped", (s) => s.playback?.context_uri?.endsWith("simpl4"));
  assert(snap.session.phases[3].source.name === "Bhakti Morning", "the later rest block follows the change");

  console.log("finish");
  snap = await until("last block", (s) => s.session?.current === 3, 300_000);
  await sleep(1_000);
  await shot("12-final-block");
  snap = await until("done", (s) => s.session?.status === "done", 240_000);
  assert(snap.playback.is_playing === false, "music is paused at the end");
  assert(snap.playback.device.volume_percent === 70, "volume is back after the fade");
  await page.getByRole("heading", { name: "Stack complete" }).waitFor();
  await shot("13-done");
  await page.getByRole("button", { name: "Done", exact: true }).click();

  console.log("other pages");
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "Settings" }).waitFor();
  await shot("14-settings");
  await page.locator("aside").getByRole("button", { name: "Library" }).click();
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
    const pages = browser?.contexts()[0]?.pages() ?? [];
    if (pages[0]) await pages[0].screenshot({ path: `${OUT}/failure.png` });
  } catch {}
} finally {
  await browser?.close();
  server.kill();
  rmSync(dataDir, { recursive: true, force: true });
  process.exit(failed ? 1 : 0);
}
