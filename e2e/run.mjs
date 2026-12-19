// End-to-end check of the real UI against the real engine.
//
// Starts dialedin-devserver (simulated Spotify, sped up), drives the interface in
// Chrome the way a person would, asserts on what the engine reports, and saves
// screenshots to e2e/out. Run with
// `npm run build && cargo build -p dialedin-devserver && npm run e2e`.

import { readFileSync } from "node:fs";
import { assert, eventually, run, sleep } from "./harness.mjs";

const RATE = Number(process.env.DIALEDIN_E2E_RATE ?? 60);
const FIVE_MIN = 300_000;
const squeeze = (text) => text.replace(/\s+/g, " ").trim();

/** The words of a Markdown file, block by block, without the Markdown around them. */
function wordsOf(markdown) {
  const plain = (block) =>
    block
      .replace(/^#+\s+/, "")
      .replace(/\[([^\]]+)\]\([^)\s]+\)/g, "$1")
      .replace(/(?<!\\)\*/g, "")
      .replace(/\\(.)/g, "$1");
  return markdown
    .split(/\n\s*\n/)
    .map((block) => squeeze(plain(block)))
    .filter(Boolean);
}

/** "14:05" some minutes later, or earlier. */
function shift(hhmm, minutes) {
  const [h, m] = hhmm.split(":").map(Number);
  const t = (h * 60 + m + minutes + 1440) % 1440;
  return `${String(Math.floor(t / 60)).padStart(2, "0")}:${String(t % 60).padStart(2, "0")}`;
}

function clock(ms) {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

await run("e2e", Number(process.env.DIALEDIN_E2E_PORT ?? 4748), async ({ page, base, rpc, until, shot }) => {
  /** How often the engine rang the bell, read from the same event stream the UI listens to. */
  const heard = { bells: 0 };
  (async () => {
    const res = await fetch(`${base}/events`);
    let text = "";
    for await (const chunk of res.body) {
      text += Buffer.from(chunk).toString();
      const frames = text.split("\n\n");
      text = frames.pop();
      for (const frame of frames) if (/^data:.*"type":"bell"/m.test(frame)) heard.bells += 1;
    }
  })().catch(() => {});

  // Shared steps. Nothing below may depend on how long it takes: blocks that are
  // looked at for a while are long, and the numbers at the top move the session on.
  const main = page.locator("main");
  const aside = page.locator("aside");
  const bar = page.getByRole("group", { name: "Session" });
  const scheduleBar = page.getByRole("group", { name: "Schedule" });
  const board = main.locator(".board");
  const sessionItem = aside.getByRole("button", { name: "Session", exact: true });
  const spotifyItem = aside.getByRole("button", { name: "Spotify", exact: true });
  const saved = (name) => aside.getByRole("button", { name: new RegExp(`^${name}`) });
  /** The schedule being made, as the sidebar lists it. */
  const making = aside.locator(".entry", { hasText: "New schedule" });
  /** Whether the sidebar shows this as the page that is open. */
  const lit = (loc) => loc.evaluate((el) => el.classList.contains("on") || el.getAttribute("aria-current") === "page");
  const pomoAt = (i, inBar = bar) => inBar.locator(".pomo").nth(i);
  const count = (inBar = bar) => inBar.locator(".pomo").count();
  const names = (snap) => [...new Map(snap.session.phases.map((p) => [p.entry, p.pomo_name])).values()];
  const tile = (name) => page.locator(".tile", { hasText: name });
  const cursorOf = (loc) => loc.evaluate((el) => getComputedStyle(el).cursor);
  const hintShows = (loc) => loc.evaluate((el) => getComputedStyle(el, "::after").opacity === "1");
  const place = async (loc) => Object.values(await loc.boundingBox()).map(Math.round).join();

  const now = main.locator(".times .now");
  const then = main.getByRole("img", { name: /^Then/ });
  const next = main.getByRole("button", { name: /^Go to next/ });
  const addBox = main.getByRole("button", { name: "Add a pomo" });
  const pomoMenu = page.getByRole("menu", { name: "Add a pomo" });
  const timeMenu = page.getByRole("menu", { name: "This block's time" });
  const upNext = page.getByRole("region", { name: "Up next" });
  const nameBox = page.getByPlaceholder("Name this schedule");
  const timeBox = main.getByLabel("Ending time, in 24-hour time");
  const endAtATime = main.getByRole("checkbox", { name: "End at a set time" });
  const button = (name) => main.getByRole("button", { name, exact: true });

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

  async function addFromMenu(name) {
    await addBox.click();
    await pomoMenu.getByRole("menuitem", { name }).click();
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

  /** Toasts are in the way of a picture. A click sends one away. */
  const clearToasts = () => page.evaluate(() => document.querySelectorAll(".toast").forEach((toast) => toast.click()));

  console.log("connect screen");
  await page.goto(base);
  await page.getByRole("heading", { name: "One-time Spotify Setup" }).waitFor();
  await shot("01-connect");

  console.log("how it works");
  await rpc("demo.start", { rate: RATE });
  const help = page.getByRole("dialog", { name: "How dialedin Works" });
  await help.waitFor();
  const said = (await help.locator(".words > *").allTextContents()).map(squeeze);
  const written = wordsOf(readFileSync("docs/How_dialedin_works.md", "utf8"));
  assert(JSON.stringify(said) === JSON.stringify(written), "How it works says the words of docs/How_dialedin_works.md, all of them and nothing else");
  await shot("02-how-it-works");
  await page.getByRole("button", { name: "Got it" }).click();

  console.log("no session yet");
  await main.getByText("Make your first pomo to begin.").waitFor();
  assert((await now.textContent()) === "0:00" && (await then.textContent()) === "0:00", "with no session, both numbers are zeros");
  assert((await main.getByRole("button").count()) === 1 && (await main.getByRole("textbox").count()) === 0, "and the box that takes a pomo is all there is to press");
  await shot("03-first-run");

  console.log("music by its link");
  const lists = Object.fromEntries((await rpc("library.playlists")).items.map((p) => [p.uri, p.name]));
  const playingFrom = (snap) => lists[snap.playback?.context_uri] ?? null;
  await spotifyItem.click();
  await page.getByRole("tab", { name: "Links" }).click();
  const linkBox = page.getByLabel("Spotify link");
  await linkBox.fill("not a link");
  await linkBox.press("Enter");
  await page.getByText(/That is not a Spotify link/).waitFor();
  await linkBox.fill("https://open.spotify.com/track/0000000000000000000009");
  await linkBox.press("Enter");
  await page.getByText(/A block plays a playlist, an album or an artist/).waitFor();
  await linkBox.fill("Listen: https://open.spotify.com/intl-de/playlist/simown0?si=0123456789abcdef");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await tile("Still Water Focus").waitFor();
  assert((await linkBox.inputValue()) === "", "a pasted link adds its playlist, and the box is empty again");
  assert(!("spotify:playlist:simown0" in lists), "a playlist that is in nobody's library");
  await shot("04-links");
  await tile("Still Water Focus").hover();
  await tile("Still Water Focus").getByRole("button", { name: "Play Still Water Focus" }).click();
  await until("the linked playlist plays", (s) => s.playback?.is_playing && s.playback.context_uri === "spotify:playlist:simown0");
  await tile("Still Water Focus").locator(".open").click();
  await page.getByRole("heading", { name: "Still Water Focus" }).waitFor();
  await page.getByText(/dialedin just cannot show its songs here/).waitFor();
  await page.locator("footer").getByRole("button", { name: "Pause" }).click();

  console.log("make pomos");
  await sessionItem.click();
  await addBox.click();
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
  await spotifyItem.click();
  await page.getByLabel("Search Spotify").waitFor();
  assert((await page.getByText(/Choosing/).count()) === 0, "leaving the Spotify pages ends picking");
  await sessionItem.click();

  await addBox.click();
  await page.getByRole("button", { name: /Deep Work 90\/25/ }).click();
  await page.getByLabel("Description").fill("One question at a time");
  await page.getByRole("button", { name: "Focus music" }).click();
  await shot("05-pick-focus-music");
  await use("Iron Hours");
  await page.getByRole("button", { name: "Recharge sounds" }).click();
  await tile("Ambient Drift").locator(".open").click();
  await page.getByRole("heading", { name: "Ambient Drift" }).waitFor();
  await shot("06-playlist-while-picking");
  await page.getByRole("button", { name: "Use for this Recharge Block" }).click();
  await page.getByRole("button", { name: "Save pomo" }).waitFor();
  await shot("07-new-pomo");
  await page.getByRole("button", { name: "Save pomo" }).click();

  console.log("a new schedule");
  await scheduleBar.waitFor();
  assert((await rpc("pomos.list"))[0].name === "Iron Hours", "a pomo without a name is called after its focus music");
  assert((await lit(making)) && !(await lit(sessionItem)), "the first pomo starts a new schedule, listed under Schedules and not lit as the session");
  const [strip, plus] = [await scheduleBar.boundingBox(), await addBox.boundingBox()];
  assert(plus.x >= strip.x + strip.width && plus.y === strip.y && plus.height === strip.height, "a box with a plus sits at the right end of the bar");

  await addFromMenu("New pomo");
  await makePomo("Email", /Manager mode/, "Glass Corridors", "Bhakti Morning");
  await pomoAt(1, scheduleBar).waitFor();

  await addFromMenu("New pomo");
  await fillPomo("Writing", /Maker mode/, "Ambient Drift");
  const silence = page.getByRole("button", { name: "Silence" });
  assert(await page.getByRole("button", { name: "Save pomo" }).isDisabled(), "a pomo cannot be saved before its Recharge Block is settled");
  await silence.click();
  assert((await silence.getAttribute("aria-pressed")) === "true", "Silence shows as chosen");
  await shot("08-silence");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await pomoAt(2, scheduleBar).waitFor();
  const writing = (await rpc("pomos.list")).find((p) => p.name === "Writing");
  assert(writing.recharge.source.kind === "silence" && writing.focus.source.name === "Ambient Drift", "the pomo is saved with a silent Recharge Block");

  await addBox.click();
  await pomoMenu.waitFor();
  assert((await pomoMenu.getByRole("menuitem").count()) === 4, "the plus offers every saved pomo, and a new one");
  await shot("09-add-a-pomo");
  await pomoMenu.getByRole("menuitem", { name: /Email/ }).click();
  await carry(saved("Writing"), board, () => shot("10-drag-a-pomo"));
  assert((await count(scheduleBar)) === 5, "a pomo joins the schedule from the plus, or dragged in from the sidebar");

  const ids = Object.fromEntries((await rpc("pomos.list")).map((p) => [p.name, p.id]));
  const order = (...n) => n.map((x) => ids[x]).join();
  const draft = async () => (await rpc("draft.get")).pomos.join();
  const width = (await scheduleBar.boundingBox()).width;
  await drag(2, -width, 0, undefined, scheduleBar);
  await drag(4, 0, 200, () => shot("11-drag-to-delete"), scheduleBar);
  await eventually(async () => (await draft()) === order("Writing", "Iron Hours", "Email", "Email"), "dragging reorders the pomos, and dragging one down deletes it");
  await pomoAt(0, scheduleBar).locator("button").first().focus();
  await page.keyboard.press("Alt+ArrowRight");
  for (const i of [3, 2]) {
    await pomoAt(i, scheduleBar).locator("button").first().focus();
    await page.keyboard.press("Delete");
  }
  await eventually(async () => (await draft()) === order("Iron Hours", "Writing"), "the keyboard moves and deletes pomos too");

  console.log("save the schedule");
  const schedule = async (name) => (await rpc("schedules.list")).find((s) => s.name === name);
  assert((await nameBox.inputValue()) === "", "the name is typed on the page, where it shows, and starts empty");
  await button("Save schedule").dblclick();
  assert(
    (await rpc("schedules.list")).length === 0 && (await nameBox.evaluate((el) => el === document.activeElement)),
    "Save schedule with no name saves nothing and leads to the name, on a double click too",
  );
  await nameBox.fill("Monday");
  await clearToasts();
  await shot("12-name-the-schedule");
  await nameBox.press("Enter");
  await saved("Monday").waitFor();
  await eventually(async () => (await schedule("Monday"))?.pomos.join() === order("Iron Hours", "Writing"), "Save schedule asks for a name, then saves the pomos in order");
  assert((await lit(saved("Monday"))) && (await making.count()) === 0 && !(await lit(sessionItem)), "once saved, it is listed under Schedules by its name and lit only there");
  await eventually(async () => (await draft()) === "", "and the schedule that was being made is empty again");

  console.log("a saved schedule");
  assert((await main.getByRole("textbox").count()) === 0 && (await addBox.count()) === 0, "a saved schedule shows no name box and takes no pomos");
  assert((await scheduleBar.locator("button:enabled").count()) === 0 && (await cursorOf(pomoAt(1, scheduleBar))) !== "grab", "its pomos are not for pressing or moving");
  await drag(1, 0, 200, undefined, scheduleBar);
  await carry(saved("Email"), board);
  assert((await count(scheduleBar)) === 2 && (await board.getAttribute("data-dropzone")) === null, "dragging changes nothing, and the page does not offer itself to a dragged pomo");
  const [e, t, s] = [await button("Edit").boundingBox(), await endAtATime.boundingBox(), await button("Start schedule").boundingBox()];
  assert(e.x < t.x && t.x < s.x && (await main.locator("button:enabled").count()) === 2, "below it: Edit, the ending time, and Start schedule");
  await clearToasts();
  await shot("13-saved-schedule");

  console.log("edit a schedule");
  const fixed = async () => [await place(endAtATime), await place(button("Start schedule"))].join(" ");
  const before = await fixed();
  await button("Edit").dblclick();
  await sleep(300);
  assert((await button("Delete").isVisible()) && (await board.getAttribute("data-dropzone")) === "", "Edit opens the schedule to changes, on a double click too");
  assert((await fixed()) === before, "editing adds Save and Delete, and the ending time and Start schedule stay where they were");
  await addFromMenu(/Email/);
  await drag(1, 0, 200, undefined, scheduleBar);
  await shot("14-edit-a-schedule");
  assert((await button("Start schedule").isDisabled()) && (await endAtATime.isDisabled()), "a schedule with changes that are not saved cannot be started, or given an ending time");
  assert((await schedule("Monday")).pomos.join() === order("Iron Hours", "Writing"), "the saved schedule stays as it was meanwhile");
  await button("Cancel").click();
  await eventually(async () => (await scheduleBar.getByRole("button", { name: /Silence/ }).count()) === 1 && (await count(scheduleBar)) === 2, "Cancel drops the changes");

  await button("Edit").click();
  await carry(saved("Email"), board);
  assert((await nameBox.inputValue()) === "Monday", "Edit shows the name the schedule has, where it can be changed");
  await button("Save schedule").click();
  await eventually(async () => (await schedule("Monday")).pomos.join() === order("Iron Hours", "Writing", "Email"), "and keeps the changes");
  assert((await rpc("schedules.list")).length === 1 && (await fixed()) === before, "under the same schedule, with everything back in its place");

  console.log("a second schedule, renamed and deleted");
  await aside.getByRole("region", { name: "Schedules" }).locator("header").getByRole("button", { name: "New schedule" }).click();
  await main.getByText("Click or drag a pomo here").waitFor();
  assert((await lit(making)) && (await now.textContent()) === "0:00" && (await button("Save schedule").isDisabled()), "New schedule opens an empty one below Schedules");
  await shot("15-new-schedule");
  await addFromMenu(/Email/);
  await button("Save schedule").click();
  await nameBox.fill("Tuesday");
  await button("Save schedule").dblclick();
  await saved("Tuesday").waitFor();
  await sleep(300);
  assert((await rpc("schedules.list")).length === 2, "a double click on Save schedule saves the schedule once");
  await button("Edit").click();
  await nameBox.fill("Wednesday");
  await nameBox.press("Enter");
  await saved("Wednesday").waitFor();
  assert((await rpc("schedules.list")).map((x) => x.name).sort().join() === "Monday,Wednesday", "saving under another name renames the schedule");
  await button("Edit").click();
  await drag(0, 0, 200, undefined, scheduleBar);
  await main.getByText("Click or drag a pomo here").waitFor();
  assert(await button("Save schedule").isDisabled(), "a schedule with no pomos left cannot be saved");
  await button("Delete").click();
  await eventually(async () => (await rpc("schedules.list")).length === 1, "a schedule is deleted from its page, while it is edited");

  console.log("a pomo that changes");
  await saved("Email").click();
  await page.getByLabel("Recharge Block minutes").fill("10");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await aside.getByRole("region", { name: "Pomos" }).locator("header").getByRole("button", { name: "New pomo" }).click();
  await page.getByPlaceholder("New pomo").fill("Reading");
  await page.getByRole("button", { name: /Manager mode/ }).click();
  await page.getByRole("button", { name: "Focus music" }).click();
  await page.getByRole("tab", { name: "Links" }).click();
  await use("Still Water Focus");
  await page.getByRole("button", { name: "Recharge sounds" }).click();
  await use("Ambient Drift");
  await page.getByRole("button", { name: "Save pomo" }).click();
  await page.getByText('Saved "Reading".').waitFor();
  assert((await rpc("pomos.list")).find((p) => p.name === "Reading").focus.source.uri === "spotify:playlist:simown0", "music added by its link is there to choose for a block");
  assert((await aside.getByRole("region", { name: "Pomos" }).locator(".entry").count()) === 3, "the sidebar shows the newest three pomos");
  await saved("Monday").click();
  await scheduleBar.waitFor();
  assert((await scheduleBar.getByRole("button", { name: /Recharge, 10 minutes/ }).count()) === 1, "a changed pomo changes the schedules that use it");
  assert((await scheduleBar.getByRole("button", { name: "Recharge, 15 minutes, Silence" }).count()) === 1, "a silent Recharge Block is called Silence");

  console.log("an ending time");
  assert((await schedule("Monday")).ends_at == null && (await timeBox.count()) === 0, "a schedule ends when its pomos do, unless it is told a time");
  await endAtATime.check();
  await timeBox.waitFor();
  const natural = await timeBox.inputValue();
  await eventually(async () => (await schedule("Monday")).ends_at === natural, "End at a set time starts from the time the pomos end by themselves");
  await timeBox.fill("7pm");
  await timeBox.blur();
  await main.getByText("Use 24-hour time, like 17:00.").waitFor();
  assert((await button("Start schedule").isDisabled()) && (await schedule("Monday")).ends_at === natural, "what is no time of day is not saved, and nothing starts until it is one");
  await timeBox.fill(shift(natural, 600));
  await timeBox.blur();
  await main.getByText(/^These pomos end at \d\d:\d\d, before \d\d:\d\d\.$/).waitFor();
  assert((await now.textContent()) === "90:00", "an ending time too far off to fill leaves the pomos their length");
  await clearToasts();
  await shot("16-ending-time");
  await timeBox.fill(shift(natural, -170));
  await timeBox.blur();
  await main.getByText(/of pomos will not fit\. The session stops at/).waitFor();
  await timeBox.fill(shift(natural, 40));
  await timeBox.blur();
  await main.getByText(/^Blocks run 1\d\d% of their length to fit\.$/).waitFor();
  const endsAt = shift(natural, 40);
  await eventually(async () => (await schedule("Monday")).ends_at === endsAt, "the ending time is kept with the schedule");

  await button("Start schedule").click();
  let snap = await until("a session with an ending time", (x) => x.session?.status === "running" && x.playback?.is_playing);
  assert(snap.session.anchored && clock(snap.session.ends_at_ms) === endsAt, "started with an ending time, the session ends at that time");
  assert((await lit(sessionItem)) && !(await lit(saved("Monday"))), "a started schedule is the session, and only Session is lit");
  await main.getByText(`Session ends ${endsAt}`).waitFor();

  console.log("start a schedule over a session");
  await saved("Monday").click();
  await endAtATime.uncheck();
  await eventually(async () => (await schedule("Monday")).ends_at == null, "the ending time comes off again");
  await button("Start schedule").click();
  await page.getByText("This replaces your current session.").waitFor();
  await shot("17-start-schedule");
  await button("Cancel").click();
  assert((await rpc("app.snapshot")).session.id === snap.session.id, "over a running session, Start schedule asks first, and Cancel starts nothing");
  await button("Start schedule").click();
  await button("Start new session").click();

  console.log("focus");
  snap = await until("focus running", (x) => x.session?.status === "running" && x.session.id !== snap.session.id && x.playback?.is_playing);
  assert(names(snap).join() === "Iron Hours,Writing,Email" && snap.session.phases.length === 6, "the started schedule is the session");
  // A block ends with a song, so the end is within minutes of the sum.
  const planned = (snap.session.ends_at_ms - snap.session.started_at_ms) / 60_000;
  assert(!snap.session.anchored && Math.abs(planned - 215) < 6, `with no ending time, it ends when its pomos do: ${planned.toFixed(1)} min for 215 min of pomos`);
  assert(playingFrom(snap) === "Iron Hours", "the Focus Block's playlist is what plays");
  assert((await draft()) === "", "starting a schedule leaves the one being made alone");
  await next.waitFor();
  assert((await next.textContent()) === "25:00" && (await next.getAttribute("aria-label")) === "Go to next Recharge, 25 minutes", "the second number is the recharge that follows");
  await upNext.locator(".block").nth(4).waitFor();
  const [fifth, view] = [await upNext.locator(".block").nth(4).boundingBox(), await main.boundingBox()];
  assert((await upNext.locator(".block").count()) === 5 && fifth.y + fifth.height <= view.y + view.height, "Up next lists the five blocks that follow, all in view");
  assert(/Ambient Drift.*Recharge Block, 25 min/s.test(await upNext.locator(".block").first().textContent()), "each with its music, its kind and its length");
  assert((await upNext.getByText("Silence").count()) === 1, "a silent block among them");
  const pressable = await main.locator("button:not(.block)").evaluateAll((all) => all.map((el) => el.getAttribute("aria-label") ?? el.textContent.trim()));
  assert(/^\d+:\d\d left\. Add or take off 5 minutes \| Go to next Recharge, 25 minutes \| Add a pomo \| End session$/.test(pressable.join(" | ")), `besides the bar there are the two numbers, the plus and End session to press: ${pressable.join(" | ")}`);
  await page.locator("footer").getByText("Iron Hours").first().waitFor();
  await clearToasts();
  await shot("18-focus");

  console.log("the numbers at the top");
  await next.hover();
  assert((await cursorOf(next)) === "pointer", "the pointer changes over the second number");
  await eventually(() => hintShows(next), "which says where a click goes: Go to next Recharge");
  await shot("19-go-to-next");
  await now.hover();
  await eventually(() => hintShows(now), "resting on the timer says: Right-click to add 5 minutes");
  assert((await now.getAttribute("data-tip")) === "Right-click to add 5 minutes" && (await next.getAttribute("data-tip")) === "Go to next Recharge", "in those words");
  await clearToasts();
  await now.click({ button: "right" });
  await timeMenu.waitFor();
  assert((await timeMenu.getByRole("menuitem").allTextContents()).map(squeeze).join() === "+5min,-5min", "a right-click on the timer offers +5min and -5min");
  await shot("20-five-minutes");
  const ends = (await rpc("app.snapshot")).session.timer_ends_ms;
  await timeMenu.getByRole("menuitem", { name: "+5min" }).click();
  await until("five minutes more", (x) => x.session.timer_ends_ms === ends + FIVE_MIN);
  await now.click({ button: "right" });
  await timeMenu.getByRole("menuitem", { name: "-5min" }).click();
  await until("five minutes fewer", (x) => x.session.timer_ends_ms === ends);
  await now.click({ button: "right" });
  await timeMenu.waitFor();
  await main.getByRole("heading", { name: "Up next" }).click();
  await timeMenu.waitFor({ state: "detached" });
  assert((await rpc("app.snapshot")).session.timer_ends_ms === ends, "+5min adds five minutes, -5min takes them off, and a press elsewhere closes the menu");
  await now.click();
  assert((await timeMenu.count()) === 0, "a plain click on the timer does nothing");
  await now.press("Enter");
  await timeMenu.waitFor();
  await page.keyboard.press("Escape");
  await timeMenu.waitFor({ state: "detached" });
  assert(await now.evaluate((el) => el === document.activeElement), "the keyboard opens the same menu, and Escape gives the timer its focus back");
  await now.press("Enter");
  await timeMenu.waitFor();
  await page.keyboard.press("Tab");
  await timeMenu.waitFor({ state: "detached" });
  console.log("  ok  Tab closes the menu on its way on");

  console.log("the focus lock");
  for (const i of [0, 1]) await pomoAt(i).locator("button").last().click();
  await page.getByText("Music is locked in until this Focus Block ends.").first().waitFor();
  assert((await page.getByText(/Choosing/).count()) === 0, "no block's music can change during focus");
  await spotifyItem.click();
  await tile("Glass Corridors").hover();
  await tile("Glass Corridors").getByRole("button", { name: "Play Glass Corridors" }).click();
  await sleep(500);
  assert(playingFrom(await rpc("app.snapshot")) === "Iron Hours", "playing other music during focus is refused");
  await sessionItem.click();

  assert((await cursorOf(pomoAt(2))) !== "grab", "during focus the pomos that follow are not for moving");
  await drag(2, -width, 0);
  await drag(2, 0, 200);
  await pomoAt(2).locator("button").first().focus();
  await page.keyboard.press("Alt+ArrowLeft");
  await page.keyboard.press("Delete");
  const refused = await rpc("session.move", { entry: snap.session.phases[4].entry, to: 0 }).then(
    () => "",
    (err) => err.message,
  );
  assert(refused.endsWith("Pomos are locked in until this Focus Block ends."), "the engine refuses to move them as well");
  assert(names(await rpc("app.snapshot")).join() === "Iron Hours,Writing,Email", "dragging and the keyboard leave them as they are");

  await addFromMenu(/Reading/);
  await until("pomo added from the plus", (x) => names(x).join() === "Iron Hours,Writing,Email,Reading");
  await aside.getByRole("button", { name: "Show more" }).click();
  await page.getByRole("heading", { name: "Pomos" }).waitFor();
  assert((await main.getByRole("button", { name: "Add to session" }).count()) === 4, "Show more opens a page with every pomo");
  await shot("21-all-pomos");
  await main.locator(".row", { hasText: "Writing" }).getByRole("button", { name: "Add to session" }).dblclick();
  await page.getByText('Added "Writing" to your session.').waitFor();
  snap = await until("pomo added from the list", (x) => names(x).join() === "Iron Hours,Writing,Email,Reading,Writing");
  await sleep(300);
  assert(names(await rpc("app.snapshot")).length === 5, "a double click on Add to session adds the pomo once");
  assert(snap.session.current === 0, "pomos can still be added during focus");
  await sessionItem.click();
  await saved("Email").click();
  await page.getByText("Pomos are locked in until this Focus Block ends.").waitFor();
  assert((await page.getByLabel("Name").count()) === 0, "a saved pomo does not open to be changed during focus");

  console.log("the timer ignores a pause");
  await page.locator("footer").getByRole("button", { name: "Pause" }).click();
  await until("paused", (x) => x.playback?.is_playing === false);
  const shown = await now.textContent();
  await sleep(1_000);
  assert(shown !== (await now.textContent()), "the timer runs while paused");
  assert(ends === (await rpc("app.snapshot")).session.timer_ends_ms, "the pause does not move the end");
  await page.locator("footer").getByRole("button", { name: "Play" }).click();
  snap = await until("playing", (x) => x.playback?.is_playing);
  await page.locator("footer").getByRole("button", { name: "Next" }).click();
  await until("song changed", (x) => x.playback?.item?.uri !== snap.playback.item.uri);

  console.log("the smallest window");
  await page.setViewportSize({ width: 640, height: 440 });
  const within = async (loc) => {
    const [box, room] = [await loc.boundingBox(), await main.boundingBox()];
    return box.x >= room.x && box.y >= room.y && box.x + box.width <= room.x + room.width && box.y + box.height <= room.y + room.height;
  };
  assert((await within(now)) && (await within(next)) && (await within(bar)) && (await within(addBox)) && (await within(button("End session"))), "at 640 by 440 the session fits: both numbers, the bar, the plus and End session");
  const sizes = await Promise.all([now, next, upNext.locator(".name").first()].map((loc) => loc.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))));
  assert(sizes[0] >= 3.5 * sizes[2] && sizes[1] >= 2 * sizes[2], `the numbers are still the largest things there: ${sizes.join(", ")} px`);
  await clearToasts();
  await shot("22-smallest-window");
  await page.setViewportSize({ width: 1180, height: 760 });

  console.log("recharge");
  await next.dblclick();
  await until("recharge", (x) => x.session.current === 1 && x.playback?.is_playing && playingFrom(x) === "Ambient Drift");
  await sleep(500);
  assert((await rpc("app.snapshot")).session.current === 1, "a double click on the second number goes one block on, not two");
  assert((await next.getAttribute("data-tip")) === "Go to next Focus", "from a Recharge Block the second number goes to the next Focus Block");
  await saved("Email").click();
  await page.getByLabel("Name").waitFor();
  await page.getByRole("button", { name: "Cancel" }).click();
  await next.waitFor();
  console.log("  ok  during recharge a saved pomo opens again");
  for (let i = 0; i < 3; i++) {
    await now.click({ button: "right" });
    await timeMenu.getByRole("menuitem", { name: "+5min" }).click();
  }
  await until("fifteen minutes more", (x) => x.session.timer_ends_ms - x.now_ms > 30 * 60_000);
  await clearToasts();
  await shot("23-recharge");
  // What follows needs this Recharge Block to last, on a slow machine too.
  await rpc("session.extend", { ms: 90 * 60_000 });

  assert((await cursorOf(pomoAt(2))) === "grab", "during recharge the pomos that follow can be moved");
  await drag(2, -width, 0);
  await until("pomos moved", (x) => names(x).join() === "Iron Hours,Email,Writing,Reading,Writing");
  await drag(0, width, 0);
  await drag(0, 0, 200);
  assert(names(await rpc("app.snapshot")).join() === "Iron Hours,Email,Writing,Reading,Writing", "the running pomo stays where it is");
  await drag(4, 0, 200);
  await until("the last pomo deleted", (x) => names(x).join() === "Iron Hours,Email,Writing,Reading");
  await pomoAt(3).locator("button").first().focus();
  await page.keyboard.press("Delete");
  await until("pomo deleted by the keyboard", (x) => names(x).join() === "Iron Hours,Email,Writing");
  await carry(saved("Reading"), board);
  await until("pomo dragged in", (x) => names(x).join() === "Iron Hours,Email,Writing,Reading");
  for (const i of [3, 2]) {
    await drag(i, 0, 200);
    await until(`pomo ${i + 1} deleted`, (x) => names(x).length === i);
  }

  await pomoAt(0).locator("button").last().click();
  await page.getByText(/Choosing recharge sounds/).waitFor();
  await use("Bhakti Morning");
  await until("this block's music changed", (x) => x.playback?.is_playing && playingFrom(x) === "Bhakti Morning");
  await pomoAt(0).locator("button").last().click();
  await page.getByText(/Choosing recharge sounds/).waitFor();
  await page.getByRole("button", { name: "Silence" }).click();
  await page.getByText("That Recharge Block is now silent.").waitFor();
  snap = await until("silence", (x) => x.playback?.is_playing === false);
  assert(snap.session.phases[1].source.kind === "silence" && snap.session.status === "running", "Silence pauses the music for the block, and the session runs on");
  await pomoAt(0).locator("button").last().click();
  await use("Bhakti Morning");
  await until("music again", (x) => x.playback?.is_playing && playingFrom(x) === "Bhakti Morning");
  await pomoAt(1).locator("button").first().click();
  await use("Iron Hours");
  snap = await until("a later block's music changed", (x) => x.session.phases[2].source.name === "Iron Hours");
  assert(snap.session.phases[3].source.name === "Bhakti Morning", "only the clicked block changed");

  console.log("finish");
  await next.click();
  const focus = await until("second focus", (x) => x.session.current === 2);
  snap = await until("last block", (x) => x.session.current === 3);
  const ran = (snap.session.phases[2].end_ms - focus.session.phases[2].start_ms) / 60_000;
  assert(ran >= 23.7 && ran <= 27.6, `a focus block left alone ran ${ran.toFixed(1)} min, inside the 25 min window`);
  await upNext.getByText("This is the last block of your session.").waitFor();
  assert((await next.count()) === 0, "after the last block there is no next one to go to");
  assert(heard.bells === 0, "no block inside the session rings the bell");
  snap = await until("done", (x) => x.session?.status === "done");
  assert(snap.playback.is_playing === false, "music is paused at the end");
  await until("volume back", (x) => x.playback?.device.volume_percent === 70, 5_000);
  await eventually(async () => heard.bells === 1, "the bell rings once, when the session is over");
  await page.getByRole("heading", { name: "Session complete" }).waitFor();
  await shot("24-done");

  console.log("after a session");
  await button("Run it again").click();
  snap = await until("the same pomos again", (x) => x.session?.status === "running" && x.playback?.is_playing);
  assert(names(snap).join() === "Iron Hours,Email" && !snap.session.anchored, "Run it again starts the pomos that just ran");
  await button("End session").click();
  await until("no session", (x) => x.session === null);
  await main.getByText("Click or drag a pomo here").waitFor();
  assert((await now.textContent()) === "0:00" && (await then.textContent()) === "0:00" && (await main.getByRole("button").count()) === 1, "with no session the page is two zeros and the box again");
  await clearToasts();
  await shot("25-no-session");
  await carry(saved("Monday"), sessionItem);
  await button("Start schedule").waitFor();
  assert(await lit(saved("Monday")), "a schedule dropped on Session opens, ready to start");
  await sessionItem.click();
  await carry(saved("Writing"), board);
  await scheduleBar.waitFor();
  assert(await lit(making), "a pomo dropped on the empty session starts a new schedule");
  await eventually(async () => (await draft()) === order("Writing"), "with that pomo in it");
  await sessionItem.click();
  await addBox.click();
  await scheduleBar.waitFor();
  assert(await lit(making), "and a click on the box goes to the schedule being made");

  console.log("other pages");
  await aside.getByRole("button", { name: "How it works" }).click();
  await help.waitFor();
  await page.keyboard.press("Escape");
  await aside.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("heading", { name: "dialedin" }).waitFor();
  await button("Uninstall").click();
  assert((await button("Uninstall and quit").isVisible()) && (await button("Cancel").evaluate((el) => el === document.activeElement)), "Uninstall asks once more before anything goes, with the keyboard on Cancel");
  await page.keyboard.press("Enter");
  await clearToasts();
  await button("Uninstall").dblclick();
  await sleep(300);
  assert((await button("Uninstall and quit").isVisible()) && (await page.locator(".toast").count()) === 0, "and a double click on Uninstall is no answer");
  await shot("26-settings");
  await button("Cancel").click();
  assert((await button("Uninstall and quit").count()) === 0 && (await button("Uninstall").isVisible()), "and Cancel leaves everything as it is");
  await spotifyItem.click();
  await page.getByRole("tab", { name: "Artists" }).click();
  await tile("Anvil Choir").locator(".open").click();
  await page.getByRole("heading", { name: "Albums and singles" }).waitFor();
  await shot("27-artist");

  console.log("a double click in a song list");
  await spotifyItem.click();
  await page.getByRole("tab", { name: "Playlists" }).click();
  await tile("Ambient Drift").locator(".open").click();
  await page.getByRole("heading", { name: "Ambient Drift" }).waitFor();
  await clearToasts();
  const song = main.locator(".list .row").first();
  await song.hover();
  await song.getByRole("button", { name: /to queue$/ }).dblclick();
  await sleep(300);
  assert((await page.locator(".toast", { hasText: "Queued" }).count()) === 1, "a double click on a song's queue button queues the song once");
});
