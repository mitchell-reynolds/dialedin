// End-to-end check of the real UI against the real engine.
//
// Starts dialedin-devserver, drives the interface in Chrome the way a person
// would, asserts on what the engine reports, and saves screenshots to e2e/out.
// Sessions run in the demo: a simulated Spotify app, sped up. Run with
// `npm run build && cargo build -p dialedin-devserver && npm run e2e`.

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
// Offline: nothing is opened on this computer, and Spotify is not asked for names.
const server = spawn("target/debug/dialedin-devserver", ["--port", String(PORT), "--static", "dist", "--data-dir", dataDir, "--offline"], {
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

/** Assert something that comes true soon: changes reach the engine a moment later. */
async function eventually(fn, message, timeoutMs = 5_000) {
  const t0 = Date.now();
  while (!(await fn())) {
    if (Date.now() - t0 > timeoutMs) throw new Error(`assertion failed: ${message}`);
    await sleep(100);
  }
  console.log(`  ok  ${message}`);
}

// The demo's playlists hold its songs in the order they were made: sim0001 to
// sim0044 are Iron Hours, and so on. Spotify does not say what a song is
// playing from, so this is how the checks know.
const LISTS = [
  ["Iron Hours", 44],
  ["Glass Corridors", 38],
  ["Night Shift Lo-fi", 60],
  ["Ambient Drift", 26],
  ["Bhakti Morning", 18],
  ["Heads Down Electronica", 50],
  ["Rainy Window Jazz", 40],
];
function playingFrom(snap) {
  const n = Number(snap.playback?.item?.uri.slice(-4));
  let end = 0;
  for (const [name, songs] of LISTS) {
    end += songs;
    if (n <= end) return name;
  }
  return null;
}

/** How often the engine rang the bell, read from the same event stream the UI listens to. */
const heard = { bells: 0 };
async function listen() {
  const res = await fetch(`${BASE}/events`);
  let text = "";
  for await (const chunk of res.body) {
    text += Buffer.from(chunk).toString();
    const frames = text.split("\n\n");
    text = frames.pop();
    for (const frame of frames) if (/^data:.*"type":"bell"/m.test(frame)) heard.bells += 1;
  }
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
  listen().catch(() => {});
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

  // Shared steps. Nothing below may depend on how long it takes: blocks that are
  // looked at for a while are long, and the buttons move the session on.
  const main = page.locator("main");
  const aside = page.locator("aside");
  const bar = page.getByRole("group", { name: "Session" });
  const scheduleBar = page.getByRole("group", { name: "Schedule" });
  const sessionItem = aside.getByRole("button", { name: "Session", exact: true });
  const musicItem = aside.getByRole("button", { name: "Music", exact: true });
  const pomoAt = (i, inBar = bar) => inBar.locator(".pomo").nth(i);
  const names = (snap) => snap.session.phases.filter((p) => p.kind === "focus").map((p) => p.pomo_name);
  const tile = (name) => page.locator(".tile", { hasText: name });
  const cursorOf = (loc) => loc.evaluate((el) => getComputedStyle(el).cursor);

  async function use(name) {
    await tile(name).hover();
    await tile(name).getByRole("button", { name: "Use" }).click();
  }

  /** Fill in the open pomo, all but its recharge sounds. */
  async function fillPomo(name, preset, focus) {
    await page.getByPlaceholder("New pomo").fill(name);
    await page.getByRole("button", { name: preset }).click();
    await page.getByRole("button", { name: "Focus music" }).click();
    await use(focus);
  }

  async function makePomo(name, preset, focus, recharge) {
    await fillPomo(name, preset, focus);
    await page.getByRole("button", { name: "Recharge sounds" }).click();
    await use(recharge);
    await page.getByRole("button", { name: "Save pomo" }).click();
  }

  /** Hold pomo `i`, pull it by dx, dy, let go. `during` runs while it is held. */
  async function drag(i, dx, dy, during = async () => {}, inBar = bar) {
    const box = await pomoAt(i, inBar).boundingBox();
    const [x, y] = [box.x + box.width / 4, box.y + box.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 4 });
    await page.mouse.move(x + dx, y + dy, { steps: 4 });
    await during();
    // A screenshot taken meanwhile can move the pointer in headless Chrome.
    await page.mouse.move(x + dx, y + dy);
    await page.mouse.up();
    await page.locator(".held").waitFor({ state: "detached" });
  }

  /** Drag something from the sidebar and let go over `target`. */
  async function carry(from, target, during = async () => {}) {
    const a = await from.boundingBox();
    const b = await target.boundingBox();
    const [x, y] = [a.x + a.width / 3, a.y + a.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 20, y + 10, { steps: 4 });
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 8 });
    await during();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.up();
    await page.locator(".carried").waitFor({ state: "detached" });
  }
  const saved = (name) => aside.getByRole("button", { name: new RegExp(`^${name}`) });

  console.log("first launch");
  await page.goto(BASE);
  await page.getByRole("dialog", { name: "How dialedin Works" }).waitFor();
  await shot("01-how-it-works");
  await page.getByRole("button", { name: "Got it" }).click();
  await page.getByText("Make your first pomo to begin.").waitFor();
  assert((await rpc("app.status")).demo === false, "dialedin opens on the Session page, with nothing to connect or sign in to");

  console.log("music by link");
  await musicItem.click();
  await page.getByRole("heading", { name: "Music" }).waitFor();
  const linkBox = page.getByLabel("Spotify link");
  const add = page.getByRole("button", { name: "Add", exact: true });
  await linkBox.fill("not a link");
  await add.click();
  await page.getByText(/That is not a Spotify link/).waitFor();
  await linkBox.fill("https://open.spotify.com/track/0000000000000000000009");
  await linkBox.press("Enter");
  await page.getByText(/A block plays a playlist, an album or an artist/).waitFor();
  await linkBox.fill("Listen: https://open.spotify.com/intl-de/playlist/0000000000000000000001?si=0123456789abcdef");
  await linkBox.press("Enter");
  await tile("Spotify playlist").waitFor();
  await linkBox.fill("spotify:album:0000000000000000000002");
  await add.click();
  await tile("Spotify album").waitFor();
  let music = await rpc("music.list");
  assert(
    music.map((m) => m.uri).join() === "dialedin:liked,spotify:album:0000000000000000000002,spotify:playlist:0000000000000000000001",
    "pasted links add their music after Liked Songs, newest first",
  );
  assert((await linkBox.inputValue()) === "", "the link box is empty again");
  assert((await cursorOf(linkBox)) === "text" && (await cursorOf(add)) === "default", "the pointer is a text cursor over the link box and an arrow over the button next to it");
  await shot("02-music");
  await tile("Spotify album").hover();
  await tile("Spotify album").getByRole("button", { name: "Remove Spotify album" }).click();
  await eventually(async () => (await rpc("music.list")).length === 2, "music can be taken off the page again");

  console.log("the demo");
  await aside.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "dialedin" }).waitFor();
  await shot("03-settings");
  await page.locator(".page").getByRole("button", { name: "Try the demo" }).click();
  await aside.getByText(/Demo: simulated music/).waitFor();
  await page.getByText("Make your first pomo to begin.").waitFor();
  assert((await rpc("music.list")).length === 18, "the demo has music of its own");
  await rpc("demo.start", { rate: RATE });

  console.log("make pomos");
  await main.getByRole("button", { name: "New pomo" }).click();
  await page.getByRole("button", { name: /Maker mode/ }).click({ button: "right" });
  await page.getByLabel("Preset focus minutes").fill("50");
  await page.getByRole("button", { name: "Save preset" }).click();
  await page.getByRole("button", { name: "Maker mode 50/15" }).waitFor();
  // The button shows the new numbers at once. The engine has them a moment later.
  await eventually(async () => (await rpc("app.status")).settings.presets[1].focus_min === 50, "a right-click changes a preset");

  await page.getByRole("button", { name: "Focus music" }).click();
  await page.getByText(/Choosing focus music/).waitFor();
  assert((await page.getByRole("button", { name: "Silence" }).count()) === 0, "a Focus Block is not offered Silence");
  await aside.getByRole("button", { name: "Settings" }).click();
  await musicItem.click();
  await page.getByRole("heading", { name: "Music" }).waitFor();
  assert((await page.getByText(/Choosing/).count()) === 0, "leaving the Music page ends picking");
  await sessionItem.click();

  await main.getByRole("button", { name: "New pomo" }).click();
  await page.getByRole("button", { name: /Deep Work 90\/25/ }).click();
  await page.getByLabel("Description").fill("One question at a time");
  await page.getByRole("button", { name: "Focus music" }).click();
  await shot("04-pick-focus-music");
  await use("Iron Hours");
  await page.getByRole("button", { name: "Recharge sounds" }).click();
  await page.getByText(/Choosing recharge sounds/).waitFor();
  await shot("05-pick-recharge-sounds");
  await tile("Ambient Drift").locator(".open").click();
  await page.getByRole("button", { name: "Save pomo" }).waitFor();
  await shot("06-new-pomo");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await bar.waitFor();
  const [research] = await rpc("pomos.list");
  assert(research.name === "Iron Hours", "a pomo without a name is called after its focus music");
  assert(research.recharge.source.name === "Ambient Drift", "while picking, a click on a tile chooses it");

  await main.getByRole("button", { name: "New pomo" }).click();
  await makePomo("Email", /Manager mode/, "Glass Corridors", "Bhakti Morning");

  console.log("a silent Recharge Block");
  await main.getByRole("button", { name: "New pomo" }).click();
  await fillPomo("Writing", /Maker mode/, "Ambient Drift");
  const silence = page.getByRole("button", { name: "Silence" });
  const [slot, hush] = [await page.getByRole("button", { name: "Recharge sounds" }).boundingBox(), await silence.boundingBox()];
  assert(hush.x >= slot.x + slot.width && Math.abs(hush.y - slot.y) < 2, "Silence sits next to the recharge sounds button");
  assert(await page.getByRole("button", { name: "Save pomo" }).isDisabled(), "a pomo cannot be saved before its Recharge Block is settled");
  await silence.click();
  assert((await silence.getAttribute("aria-pressed")) === "true", "Silence shows as chosen");
  await shot("07-silence");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await bar.waitFor();
  const writing = (await rpc("pomos.list")).find((p) => p.name === "Writing");
  assert(writing.recharge.source.kind === "silence" && writing.focus.source.name === "Ambient Drift", "the pomo is saved with a silent Recharge Block");
  await main.getByRole("button", { name: /Email/ }).click();
  assert((await bar.locator(".pomo").count()) === 4, "new pomos and clicked ones go to the end of the session");

  console.log("save the session as a schedule");
  const nameBox = page.getByPlaceholder("Name this schedule");
  const ids = Object.fromEntries((await rpc("pomos.list")).map((p) => [p.name, p.id]));
  const order = (...n) => n.map((x) => ids[x]).join();
  const schedule = async (name) => (await rpc("schedules.list")).find((s) => s.name === name)?.pomos.join();
  await nameBox.fill("Monday");
  await page.getByRole("button", { name: "Save schedule" }).click();
  await saved("Monday").waitFor();
  await eventually(async () => (await schedule("Monday")) === order("Iron Hours", "Email", "Writing", "Email"), "the schedule is saved in order");
  assert(await page.getByRole("button", { name: "Update schedule" }).isDisabled(), "once saved, there is nothing to save until something changes");

  const width = (await bar.boundingBox()).width;
  await drag(2, -width, 0);
  await drag(3, 0, 200, () => shot("08-drag-to-delete"));
  await page.getByRole("button", { name: "Update schedule" }).click();
  await page.getByText('Updated "Monday".').waitFor();
  await eventually(async () => (await schedule("Monday")) === order("Writing", "Iron Hours", "Email"), "under the same name, saving updates that schedule");
  assert((await rpc("schedules.list")).length === 1, "and makes no second one");

  await pomoAt(0).locator("button").first().focus();
  await page.keyboard.press("Alt+ArrowRight");
  await nameBox.fill("Tuesday");
  await page.getByRole("button", { name: "Save schedule" }).click();
  await saved("Tuesday").waitFor();
  await eventually(async () => (await schedule("Tuesday")) === order("Iron Hours", "Writing", "Email"), "under a new name, saving makes a new schedule");
  assert((await schedule("Monday")) === order("Writing", "Iron Hours", "Email"), "and leaves the first schedule as it was");
  await shot("09-two-schedules");

  await nameBox.fill("monday");
  await page.getByRole("button", { name: "Update schedule" }).waitFor();
  await nameBox.fill("Monday");
  await page.getByRole("button", { name: "Update schedule" }).click();
  await eventually(async () => (await schedule("Monday")) === order("Iron Hours", "Writing", "Email"), "typing a saved schedule's name goes back to updating it");
  await saved("Tuesday").click();
  await scheduleBar.waitFor();
  await page.getByRole("button", { name: "Delete this schedule" }).click();
  await bar.waitFor();
  await eventually(async () => (await rpc("schedules.list")).length === 1, "a schedule can be deleted from its page");
  assert((await bar.locator(".pomo").count()) === 3, "which leaves the session as it was");

  await saved("Email").click();
  await page.getByLabel("Recharge Block minutes").fill("10");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await bar.waitFor();
  await shot("10-session");

  console.log("a schedule's own page");
  await saved("Monday").click();
  await scheduleBar.waitFor();
  assert((await scheduleBar.getByRole("button", { name: /Recharge, 10 minutes/ }).count()) === 1, "a changed pomo changes the schedules that use it");
  assert((await scheduleBar.getByRole("button", { name: "Recharge, 15 minutes, Silence" }).count()) === 1, "a silent Recharge Block is called Silence");
  await drag(2, 0, 200, undefined, scheduleBar);
  await eventually(async () => (await schedule("Monday")) === order("Iron Hours", "Writing"), "a schedule's page saves its changes");
  assert((await rpc("draft.get")).pomos.length === 3, "changing a schedule leaves the session alone");
  await carry(saved("Email"), main.locator(".board"), () => shot("11-drag-a-pomo"));
  await eventually(async () => (await schedule("Monday")) === order("Iron Hours", "Writing", "Email"), "a pomo dragged from the sidebar onto a schedule joins it");
  await sessionItem.click();
  assert((await bar.locator(".pomo").count()) === 3, "the session kept its pomos while the schedule was open");
  await carry(saved("Monday"), main.locator(".board"));
  assert((await bar.locator(".pomo").count()) === 6, "a schedule dragged onto the session adds its pomos");
  await saved("Monday").click();
  await carry(saved("Monday"), sessionItem);
  await page.getByText('Added "Monday" to your session.').waitFor();
  await eventually(async () => (await rpc("draft.get")).pomos.length === 9, "the Session item in the sidebar takes drops too");
  assert((await schedule("Monday")) === order("Iron Hours", "Writing", "Email"), "adding a schedule to the session does not change the schedule");

  console.log("all pomos");
  await aside.getByRole("button", { name: "New pomo" }).click();
  await makePomo("Reading", /Manager mode/, "Night Shift Lo-fi", "Ambient Drift");
  await scheduleBar.waitFor();
  assert((await aside.getByRole("region", { name: "Pomos" }).locator(".entry").count()) === 3, "the sidebar shows the newest three");
  await aside.getByRole("button", { name: "Show more" }).click();
  await page.getByRole("heading", { name: "Pomos" }).waitFor();
  assert((await main.getByRole("button", { name: "Add to session" }).count()) === 4, "Show more opens a page with every pomo");
  await shot("12-all-pomos");
  await main.getByRole("button", { name: /Reading/ }).click();
  await page.getByRole("button", { name: "Save pomo" }).waitFor();
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("heading", { name: "Pomos" }).waitFor();

  console.log("start a schedule");
  await saved("Monday").click();
  await page.getByRole("button", { name: "Start schedule" }).click();
  await page.getByText("This replaces your current session.").waitFor();
  await shot("13-start-schedule");
  await page.getByRole("button", { name: "Cancel" }).click();
  assert((await rpc("app.snapshot")).session === null, "Cancel starts nothing");
  await page.getByRole("button", { name: "Start schedule" }).click();
  await page.getByRole("button", { name: "Start new session" }).click();

  console.log("focus");
  let snap = await until("focus running", (s) => s.session?.status === "running" && s.playback?.is_playing);
  assert(names(snap).join() === "Iron Hours,Writing,Email" && snap.session.phases.length === 6, "the started schedule is the session");
  assert(playingFrom(snap) === "Iron Hours", "the Focus Block's playlist is what plays");
  await eventually(async () => (await rpc("draft.get")).pomos.join() === order("Iron Hours", "Writing", "Email"), "the Session page now holds a copy of it");
  await page.getByRole("button", { name: "Go to recharge" }).waitFor();
  assert((await page.getByRole("img", { name: /Then/ }).textContent()) === "25:00", "the second number is the recharge that follows");
  const upNext = page.getByRole("region", { name: "Up next" });
  await upNext.locator(".block").nth(4).waitFor();
  const [fifth, view] = [await upNext.locator(".block").nth(4).boundingBox(), await main.boundingBox()];
  assert((await upNext.locator(".block").count()) === 5 && fifth.y + fifth.height <= view.y + view.height, "Up next lists the five blocks that follow, all in view");
  assert(/Ambient Drift.*Recharge Block, 25 min/s.test(await upNext.locator(".block").first().textContent()), "each with its music, its kind and its length");
  assert((await upNext.getByText("Silence").count()) === 1, "a silent block among them");
  await page.locator("footer").getByText("Iron Hours").waitFor();
  await shot("14-focus");

  await saved("Monday").click();
  await page.getByRole("button", { name: "Start schedule" }).click();
  await page.getByText("This replaces your current session.").waitFor();
  await page.getByRole("button", { name: "Cancel" }).click();
  assert(names(await rpc("app.snapshot")).join() === "Iron Hours,Writing,Email", "over a running session, Start schedule asks first");
  await sessionItem.click();

  for (const i of [0, 1]) await pomoAt(i).locator("button").last().click();
  await page.getByText(/Music is locked in/).first().waitFor();
  assert((await page.getByText(/Choosing/).count()) === 0, "no block's music can change during focus");
  await musicItem.click();
  await tile("Glass Corridors").hover();
  await shot("15-music-during-focus");
  await tile("Glass Corridors").getByRole("button", { name: "Play Glass Corridors", exact: true }).click();
  await sleep(500);
  assert(playingFrom(await rpc("app.snapshot")) === "Iron Hours", "playing other music during focus is refused");
  await sessionItem.click();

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
  await until("recharge", (s) => s.session.current === 1 && s.playback?.is_playing && playingFrom(s) === "Ambient Drift");
  for (let i = 0; i < 3; i++) await page.getByRole("button", { name: "+5 min" }).click();
  await shot("16-recharge");
  await pomoAt(0).locator("button").last().click();
  await page.getByText(/Choosing recharge sounds/).waitFor();
  await use("Bhakti Morning");
  await until("this block's music changed", (s) => s.playback?.is_playing && playingFrom(s) === "Bhakti Morning");

  await pomoAt(0).locator("button").last().click();
  await page.getByText(/Choosing recharge sounds/).waitFor();
  await page.getByRole("button", { name: "Silence" }).click();
  await page.getByText("That Recharge Block is now silent.").waitFor();
  snap = await until("silence", (s) => s.playback?.is_playing === false);
  assert(snap.session.phases[1].source.kind === "silence" && snap.session.status === "running", "Silence pauses the music for the block, and the session runs on");
  await pomoAt(0).locator("button").last().click();
  await use("Bhakti Morning");
  await until("music again", (s) => s.playback?.is_playing && playingFrom(s) === "Bhakti Morning");

  await pomoAt(1).locator("button").first().click();
  await use("Iron Hours");
  snap = await until("a later block's music changed", (s) => s.session.phases[2].source.name === "Iron Hours");
  assert(snap.session.phases[3].source.name === "Bhakti Morning", "only the clicked block changed");

  console.log("add a pomo");
  await page.getByRole("button", { name: "Add pomo" }).click();
  await page.getByText("Add one of your pomos, or make a new one.").waitFor();
  await shot("17-add-pomo");
  await main.getByRole("button", { name: /Writing/ }).click();
  await until("pomo added", (s) => names(s).join() === "Iron Hours,Email,Writing");
  await drag(2, 0, 200);
  await until("pomo deleted", (s) => names(s).length === 2);
  await carry(saved("Reading"), main.locator(".board"));
  await until("pomo dragged in", (s) => names(s).join() === "Iron Hours,Email,Reading");
  await drag(2, 0, 200);
  await until("pomo deleted", (s) => names(s).length === 2);

  console.log("finish");
  await page.getByRole("button", { name: "Go to focus" }).click();
  const focus = await until("second focus", (s) => s.session.current === 2);
  snap = await until("last block", (s) => s.session.current === 3);
  const ran = (snap.session.phases[2].end_ms - focus.session.phases[2].start_ms) / 60_000;
  assert(ran >= 23.7 && ran <= 27.6, `a focus block left alone ran ${ran.toFixed(1)} min, inside the 25 min window`);
  await upNext.getByText("This is the last block of your session.").waitFor();
  assert(heard.bells === 0, "no block inside the session rings the bell");
  snap = await until("done", (s) => s.session?.status === "done");
  assert(snap.playback.is_playing === false, "music is paused at the end");
  await until("volume back", (s) => s.playback?.volume_percent === 70, 5_000);
  await eventually(async () => heard.bells === 1, "the bell rings once, when the session is over");
  console.log("  ok  volume is back after the fade");
  await page.getByRole("heading", { name: "Session complete" }).waitFor();
  await shot("18-done");
  await page.getByRole("button", { name: "Done", exact: true }).click();

  console.log("leave the demo");
  await aside.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "dialedin" }).waitFor();
  await shot("19-settings-in-the-demo");
  await aside.getByRole("button", { name: "Leave the demo" }).click();
  await aside.getByText(/Demo: simulated music/).waitFor({ state: "detached" });
  await eventually(async () => (await rpc("pomos.list")).length === 0 && (await rpc("schedules.list")).length === 0, "what was made in the demo stays in the demo");
  await eventually(async () => (await aside.getByRole("region", { name: "Pomos" }).locator(".entry").count()) === 0, "and the sidebar shows none of it");
  music = await rpc("music.list");
  assert(music.length === 2 && music[1].uri === "spotify:playlist:0000000000000000000001", "the music added before the demo is back");
  await rpc("demo.start", { rate: RATE });
  await eventually(async () => (await aside.getByRole("region", { name: "Pomos" }).locator(".entry").count()) === 3, "going back in finds the demo's pomos again");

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
