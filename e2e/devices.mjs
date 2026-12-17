// End-to-end check of the device menu: the real UI against the real engine and
// a simulated Spotify that has a Mac and a speaker.
//
// Run with `npm run build && cargo build -p dialedin-devserver && npm run e2e:devices`.
// The demo runs at real speed here, so the only thing that refreshes the list
// of devices within seconds is the open menu itself.

import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const PORT = Number(process.env.DIALEDIN_E2E_PORT ?? 4749);
const SCALE = Number(process.env.DIALEDIN_E2E_SCALE ?? 1);
const OUT = "e2e/out";
const BASE = `http://127.0.0.1:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

mkdirSync(OUT, { recursive: true });
const dataDir = join(tmpdir(), `dialedin-e2e-devices-${Date.now()}`);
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

async function until(what, fn, timeoutMs = 15_000) {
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
  browser = await chromium.launchPersistentContext("", {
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

  await page.goto(BASE);
  // The page has to be listening before the demo starts, or it never hears of it.
  await page.getByRole("heading", { name: "Connect Spotify" }).waitFor();
  await rpc("demo.start", { rate: 1 });
  await page.getByRole("button", { name: "Got it" }).click();
  const [list] = (await rpc("library.playlists")).items;
  await rpc("player.play", { source: { uri: list.uri, kind: "playlist", name: list.name, total: list.total } });
  await until("music plays", (s) => s.playback?.is_playing);

  const button = page.getByRole("button", { name: "Devices", exact: true });
  const menu = page.getByRole("menu");
  const row = (name) => menu.getByRole("menuitemradio", { name });
  const checked = async (name) => (await row(name).getAttribute("aria-checked")) === "true";
  const on = (device) => (s) => s.playback?.device.id === device && s.moving_to === null && s.playback.is_playing;

  console.log("the list, and a move to the speaker");
  await button.click();
  await row("This Mac").waitFor();
  assert((await menu.getByRole("menuitemradio").count()) === 2, "this Mac and the speaker are listed");
  assert((await checked("This Mac")) && !(await checked("Studio Monitor")), "the device that plays has the check mark");
  await shot("devices-1-list");
  await row("Studio Monitor").click();
  await until("music on the speaker", on("sim-speaker"));
  await page.getByTitle("Playing on Studio Monitor").waitFor();
  assert((await rpc("app.snapshot")).chosen_device === "sim-speaker", "the music moved to the speaker");

  console.log("this Mac with its Spotify app closed");
  await rpc("demo.scene", { name: "speaker" });
  await button.click();
  await menu.getByText("Opens Spotify in the background").waitFor();
  assert((await rpc("app.snapshot")).devices.length === 1, "Spotify lists the speaker only");
  assert((await menu.getByRole("menuitemradio").count()) === 2, "this Mac is offered all the same");
  await shot("devices-2-app-closed");
  await row("This Mac").click();
  await menu.getByText("Starting Spotify").waitFor();
  await shot("devices-3-starting");
  await until("music on this Mac", on("sim-mac"), 30_000);
  await menu.waitFor({ state: "detached" });
  await page.getByTitle("Playing on This Mac").waitFor();
  assert(true, "one click started Spotify here and moved the music");
  await button.click();
  assert(await checked("This Mac"), "this Mac has the check mark");
  await shot("devices-4-here");
  await page.keyboard.press("Escape");
  await menu.waitFor({ state: "detached" });

  console.log("a device that shows up while the menu is open");
  await rpc("demo.scene", { name: "speaker" });
  await button.click();
  await menu.getByText("Opens Spotify in the background").waitFor();
  await rpc("demo.scene", { name: "app_opened" });
  await menu.getByText("Opens Spotify in the background").waitFor({ state: "detached", timeout: 10_000 });
  assert((await rpc("app.snapshot")).here_device === "sim-mac", "the open menu found it without being closed");
  assert(await checked("Studio Monitor"), "the music is still on the speaker");
  await row("This Mac").click();
  await until("music on this Mac again", on("sim-mac"));

  assert(errors.length === 0, `no console errors${errors.length ? `: ${errors.join(" | ")}` : ""}`);
  console.log("\nAll device checks passed. Screenshots are in e2e/out.");
} catch (e) {
  failed = true;
  console.error(`\nFAILED: ${e.message}`);
  try {
    const pages = browser?.pages() ?? [];
    if (pages.length) await pages[pages.length - 1].screenshot({ path: `${OUT}/failure-devices.png` });
  } catch {}
} finally {
  await browser?.close();
  server.kill();
  rmSync(dataDir, { recursive: true, force: true });
  process.exit(failed ? 1 : 0);
}
