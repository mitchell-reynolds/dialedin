// App state and the actions that change it. Components read `app` and call
// these functions; nothing else talks to the backend.

import { isTauri, listen, rpc } from "./backend";
import { nextClockTime } from "./time";
import type {
  AppEvent,
  PhaseKind,
  Pomo,
  Route,
  Schedule,
  SessionPlan,
  Snapshot,
  Source,
  Status,
} from "./types";

export interface Toast {
  id: number;
  level: "info" | "error";
  message: string;
}

/** Choosing music for a side of the pomo being edited, or for block `index` of the running session. */
export type Picking = { side: PhaseKind } & ({ target: "editor" } | { target: "session"; index: number });

/**
 * Pomos being put together, on one of two pages that look the same. The
 * Session page keeps its own until they run, also while other pages are open.
 * A saved schedule's page changes that schedule, and nothing else, until its
 * Start button copies it into the session.
 */
export interface Setup {
  kind: "session" | "schedule";
  /** On the Session page: pomos and a name, and no id. They are no schedule until they are saved as one. */
  schedule: Schedule;
  /** When the session has to end, "HH:MM", or empty. */
  endsAt: string;
}

export interface Editor {
  /** Without an id until it is saved. */
  pomo: Pomo;
  /** Where the pomo goes once it is saved: the session, the open schedule, or nowhere. */
  into: Setup["kind"] | null;
  /** The page to go back to. */
  from: Route;
}

/** A saved pomo or schedule, as something to add to a session or a schedule. */
export interface Ref {
  kind: "pomo" | "schedule";
  id: string;
  name: string;
}

export const refOf = {
  pomo: (p: Pomo): Ref => ({ kind: "pomo", id: p.id, name: p.name }),
  schedule: (s: Schedule): Ref => ({ kind: "schedule", id: s.id, name: s.name }),
};

/** How many pomos, and how many schedules, can be saved. The core enforces it. */
export const MAX_SAVED = 10;

/** How fast the demo runs. */
const DEMO_RATE = 30;

/** No music at all. A Recharge Block can be silent, a Focus Block cannot. */
export const SILENCE: Source = { uri: "dialedin:silence", kind: "silence", name: "Silence", image_url: null, subtitle: null };

/** Where macOS keeps the switch that lets dialedin control Spotify. */
export const AUTOMATION_SETTINGS = "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation";

function blankSchedule(): Schedule {
  return { id: "", name: "", pomos: [] };
}

export const app = $state({
  ready: false,
  offline: false,
  status: null as Status | null,
  snap: null as Snapshot | null,
  /** Engine clock in epoch millis, refreshed a few times per second. */
  now: Date.now(),
  route: { name: "session" } as Route,
  trail: [] as Route[],
  /** Newest first, as the core keeps them. */
  pomos: [] as Pomo[],
  schedules: [] as Schedule[],
  /** What a block can play: Liked Songs, and the playlists, albums and artists added by link. */
  music: [] as Source[],
  draft: { kind: "session", schedule: blankSchedule(), endsAt: "" } as Setup,
  /** The schedule whose page is open, or was last. */
  open: null as Setup | null,
  editor: null as Editor | null,
  picking: null as Picking | null,
  toasts: [] as Toast[],
  help: false,
  starting: false,
});

let snapAt = performance.now();
let toastId = 0;
let ticker: ReturnType<typeof setInterval> | undefined;
let draftTimer: ReturnType<typeof setTimeout> | undefined;
/** Schedules with a change on its way to the core, by id. */
const saving = new Map<string, ReturnType<typeof setTimeout>>();

/** The engine's clock, extrapolated from the last snapshot. */
export function engineNow(): number {
  const s = app.snap;
  if (!s) return Date.now();
  return s.now_ms + (performance.now() - snapAt) * s.rate;
}

function startTicker() {
  clearInterval(ticker);
  const fast = (app.snap?.rate ?? 1) > 1;
  ticker = setInterval(() => (app.now = engineNow()), fast ? 80 : 250);
}

function takeSnapshot(s: Snapshot | null) {
  const rateChanged = (s?.rate ?? 1) !== (app.snap?.rate ?? 1);
  app.snap = s;
  snapAt = performance.now();
  app.now = s ? s.now_ms : Date.now();
  if (rateChanged || !ticker) startTicker();
}

function takeStatus(status: Status) {
  const was = app.status;
  app.status = status;
  if (was && was.demo !== status.demo) void startOver();
}

/** Everything that is saved. */
async function load() {
  app.pomos = await rpc<Pomo[]>("pomos.list");
  const known = (s: Schedule) => ({ ...s, pomos: s.pomos.filter((id) => app.pomos.some((p) => p.id === id)) });
  app.schedules = (await rpc<Schedule[]>("schedules.list")).map(known);
  app.draft = { kind: "session", schedule: { ...known(await rpc<Schedule>("draft.get")), id: "" }, endsAt: "" };
  app.music = await rpc<Source[]>("music.list");
}

/** The demo keeps pomos, schedules and music of its own: going in or out of it starts on a fresh Session page. */
async function startOver() {
  clearTimeout(draftTimer);
  for (const t of saving.values()) clearTimeout(t);
  saving.clear();
  app.open = null;
  app.editor = null;
  goSession();
  try {
    await load();
  } catch (e) {
    toast("error", (e as Error).message);
  }
}

function onEvent(e: AppEvent) {
  switch (e.type) {
    case "status":
      takeStatus(e.status);
      break;
    case "snapshot":
      takeSnapshot(e.snapshot);
      break;
    case "bell":
      // The desktop shell rings a native bell. In a browser, synthesize one.
      if (!isTauri) ringBell();
      break;
    case "toast":
      toast(e.level === "error" ? "error" : "info", e.message);
      break;
  }
}

export async function init() {
  try {
    await listen(onEvent);
    app.status = await rpc<Status>("app.status");
    takeSnapshot(await rpc<Snapshot | null>("app.snapshot"));
    await load();
    if (!app.status.settings.tutorial_seen) app.help = true;
  } catch {
    app.offline = true;
  }
  app.ready = true;
  startTicker();
  document.addEventListener("visibilitychange", () => {
    void call("app.visible", { visible: !document.hidden }, true);
  });
}

// ---- Feedback ----

export function toast(level: Toast["level"], message: string) {
  const id = ++toastId;
  app.toasts.push({ id, level, message });
  setTimeout(() => dismissToast(id), level === "error" ? 7000 : 3500);
}

export function dismissToast(id: number) {
  const i = app.toasts.findIndex((t) => t.id === id);
  if (i >= 0) app.toasts.splice(i, 1);
}

/** Call the backend. Failures become a toast (unless `quiet`) and `undefined`. */
export async function call<T = null>(
  method: string,
  params: Record<string, unknown> = {},
  quiet = false,
): Promise<T | undefined> {
  try {
    return await rpc<T>(method, params);
  } catch (e) {
    if (!quiet) toast("error", (e as Error).message);
    return undefined;
  }
}

// ---- Navigation ----

function sameRoute(a: Route, b: Route) {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** The one place the page changes. Leaving the Music page ends picking. */
function show(route: Route) {
  app.route = route;
  if (route.name !== "music") app.picking = null;
}

export function go(route: Route) {
  if (sameRoute(route, app.route)) return;
  app.trail.push($state.snapshot(app.route) as Route);
  if (app.trail.length > 40) app.trail.shift();
  show(route);
}

/** The page before this one, skipping this one and an editor that was closed. */
export function back() {
  let to = app.trail.pop();
  while (to && (sameRoute(to, app.route) || (to.name === "editor" && !app.editor))) to = app.trail.pop();
  show(to ?? { name: "session" });
}

export function goSession() {
  app.trail = [];
  show({ name: "session" });
}

// ---- Things derived from the snapshot ----

export function session() {
  return app.snap?.session ?? null;
}

export function playback() {
  return app.snap?.playback ?? null;
}

/** The session that is running, if one is. */
export function live() {
  const s = session();
  return s && s.status !== "done" ? s : null;
}

/** Seconds left in the running block: the one countdown every view shows. Negative while a last song runs over. */
export function secsLeft(): number {
  const s = live();
  return s ? Math.ceil((s.timer_ends_ms - app.now) / 1000) : 0;
}

/** Song position right now, in millis. */
export function progressMs(): number {
  const pb = app.snap?.playback;
  if (!pb?.item) return 0;
  if (!pb.is_playing) return pb.progress_ms;
  return Math.max(0, Math.min(pb.item.duration_ms, pb.progress_ms + (app.now - pb.fetched_at_ms)));
}

// ---- Music: what a block can play ----

export async function loadMusic() {
  const music = await call<Source[]>("music.list", {}, true);
  if (music) app.music = music;
}

/** Add the playlist, album or artist a pasted Spotify link leads to. True once it is added. */
export async function addMusic(link: string): Promise<boolean> {
  const added = await call<{ source: Source; named: boolean }>("music.add", { link });
  if (!added) return false;
  await loadMusic();
  // The pomos that play it show its name and cover as they are now.
  if (added.named) app.pomos = (await call<Pomo[]>("pomos.list", {}, true)) ?? app.pomos;
  toast("info", added.named ? `Added "${added.source.name}".` : "Added. Spotify did not tell its name: add the link again later to get it.");
  return true;
}

/** Take it off the Music page. Pomos that play it keep playing it. */
export async function removeMusic(source: Source) {
  if ((await call("music.remove", { uri: source.uri })) === undefined) return;
  app.music = app.music.filter((m) => m.uri !== source.uri);
}

// ---- Player ----

export async function play(source: Source) {
  await call("player.play", { source });
}

export async function togglePlay() {
  const pb = playback();
  await call(pb?.is_playing ? "player.pause" : "player.resume");
}

/** What the song is playing from: the running block's music, or else its album. Spotify does not say more. */
export function playingFrom(): string {
  const s = live();
  const block = s?.phases[s.current].source;
  if (block && block.kind !== "silence") return block.name;
  return playback()?.item?.album ?? "";
}

// ---- Pomos ----

/** Open a pomo, or a new one that goes `into` the session or the open schedule once saved. */
export function editPomo(pomo?: Pomo, into: Editor["into"] = null) {
  const blank: Pomo = {
    id: "",
    name: "",
    description: "",
    focus: { secs: 45 * 60, source: null, order: "shuffle" },
    recharge: { secs: 15 * 60, source: null, order: "shuffle" },
  };
  const from = app.route.name === "editor" ? app.editor?.from : ($state.snapshot(app.route) as Route);
  app.editor = { pomo: pomo ? ($state.snapshot(pomo) as Pomo) : blank, into, from: from ?? { name: "session" } };
  go({ name: "editor" });
}

export function closeEditor() {
  const from = app.editor?.from ?? { name: "session" };
  app.editor = null;
  show(from);
}

export async function saveEditor() {
  const ed = app.editor;
  if (!ed) return;
  // A pomo nobody named is called after its focus music.
  const name = ed.pomo.name.trim() || ed.pomo.focus.source?.name;
  const pomo = { ...$state.snapshot(ed.pomo), name };
  const saved = await call<Pomo>("pomos.save", { pomo });
  if (!saved) return;
  const firstEver = app.pomos.length === 0;
  putFirst(app.pomos, saved);
  closeEditor();
  if (ed.into === "schedule" && app.open) addTo(app.open, refOf.pomo(saved));
  else if (ed.into === "session" || firstEver) await addToSession(refOf.pomo(saved));
  else toast("info", `Saved "${saved.name}".`);
}

/** Show a saved pomo or schedule: in place, or at the top if it is new. */
function putFirst<T extends { id: string }>(list: T[], item: T) {
  const i = list.findIndex((x) => x.id === item.id);
  if (i >= 0) list[i] = item;
  else list.unshift(item);
}

export async function deletePomo(id: string) {
  if ((await call("pomos.delete", { id })) === undefined) return;
  app.pomos = app.pomos.filter((s) => s.id !== id);
  for (const s of [app.draft.schedule, app.open?.schedule, ...app.schedules]) {
    if (s) s.pomos = s.pomos.filter((p) => p !== id);
  }
}

// ---- Putting pomos together: the Session page and a schedule's page ----

/** A schedule's pomos, filled in. */
export function pomosOf(schedule: Schedule): Pomo[] {
  return schedule.pomos.flatMap((id) => app.pomos.find((p) => p.id === id) ?? []);
}

/** The pomos a saved pomo or schedule adds. */
function idsOf(ref: Ref): string[] {
  if (ref.kind === "pomo") return app.pomos.some((p) => p.id === ref.id) ? [ref.id] : [];
  return pomosOf(app.schedules.find((s) => s.id === ref.id) ?? blankSchedule()).map((p) => p.id);
}

/** Keep a change: the Session page's pomos on disk, a schedule in the saved list. */
function keep(setup: Setup) {
  if (setup.kind === "session") {
    clearTimeout(draftTimer);
    draftTimer = setTimeout(() => void call("draft.set", { draft: $state.snapshot(app.draft.schedule) }, true), 300);
    return;
  }
  const schedule = { ...($state.snapshot(setup.schedule) as Schedule), name: setup.schedule.name.trim() };
  // A schedule keeps its old name while the field is empty.
  if (!schedule.name) return;
  putFirst(app.schedules, schedule);
  clearTimeout(saving.get(schedule.id));
  saving.set(
    schedule.id,
    setTimeout(() => {
      saving.delete(schedule.id);
      void call("schedules.save", { schedule });
    }, 300),
  );
}

/** Add a saved pomo, or a schedule's pomos, at the end. */
export function addTo(setup: Setup, ref: Ref) {
  setup.schedule.pomos.push(...idsOf(ref));
  keep(setup);
}

/** Move pomo `at`, or drop it when `to` is null. */
export function rearrange(setup: Setup, at: number, to: number | null) {
  const [id] = setup.schedule.pomos.splice(at, 1);
  if (to != null) setup.schedule.pomos.splice(to, 0, id);
  keep(setup);
}

export function rename(setup: Setup, name: string) {
  setup.schedule.name = name;
  keep(setup);
}

/** Put a schedule's saved name back in its field, if the field was left empty. */
export function settleName(setup: Setup) {
  const saved = app.schedules.find((s) => s.id === setup.schedule.id);
  if (setup.kind === "schedule" && saved && !setup.schedule.name.trim()) setup.schedule.name = saved.name;
}

/** The saved schedule called `name`, however it is capitalized. */
export function scheduleNamed(name: string): Schedule | undefined {
  const wanted = name.trim().toLowerCase();
  return wanted ? app.schedules.find((s) => s.name.trim().toLowerCase() === wanted) : undefined;
}

/** Whether saving the Session page's pomos under their name would change anything. */
export function draftChanged(): boolean {
  const d = app.draft.schedule;
  const saved = scheduleNamed(d.name);
  return !saved || saved.name !== d.name.trim() || saved.pomos.join() !== d.pomos.join();
}

/**
 * Save the Session page's pomos as a schedule. The name decides which one: a
 * new name makes a new schedule and leaves every other one alone, the name of
 * a saved schedule updates that schedule.
 */
export async function saveDraft() {
  const d = app.draft.schedule;
  const old = scheduleNamed(d.name);
  if (old) {
    // A change to it that is still on its way would undo this one.
    clearTimeout(saving.get(old.id));
    saving.delete(old.id);
  }
  const schedule: Schedule = { id: old?.id ?? "", name: d.name.trim(), pomos: [...d.pomos] };
  const saved = await call<Schedule>("schedules.save", { schedule });
  if (!saved) return;
  putFirst(app.schedules, saved);
  if (app.open?.schedule.id === saved.id) app.open.schedule = structuredClone(saved);
  toast("info", old ? `Updated "${saved.name}".` : `Saved "${saved.name}".`);
}

/** Empty the Session page. */
export function clearDraft() {
  app.draft.schedule = blankSchedule();
  app.draft.endsAt = "";
  keep(app.draft);
}

/** Open a saved schedule's page. It keeps its changes from the last visit. */
export function openSchedule(schedule: Schedule) {
  if (app.open?.schedule.id !== schedule.id) {
    app.open = { kind: "schedule", schedule: $state.snapshot(schedule) as Schedule, endsAt: "" };
  }
  go({ name: "schedule", id: schedule.id });
}

export async function deleteSchedule(id: string) {
  // A change still on its way would save it again.
  clearTimeout(saving.get(id));
  saving.delete(id);
  if ((await call("schedules.delete", { id })) === undefined) return;
  app.schedules = app.schedules.filter((s) => s.id !== id);
  if (app.open?.schedule.id === id) {
    app.open = null;
    if (app.route.name === "schedule") goSession();
  }
}

/** Add to the end of the running session, or of the one on the Session page. */
export async function addToSession(ref: Ref) {
  const ids = idsOf(ref);
  if (ids.length === 0) return;
  if (live()) {
    const pomos = ids.map((id) => $state.snapshot(app.pomos.find((p) => p.id === id)) as Pomo);
    if ((await call("session.append", { pomos })) === undefined) return;
  } else {
    app.draft.schedule.pomos.push(...ids);
    keep(app.draft);
  }
  // On the Session page the bar shows it.
  if (session() || app.route.name !== "session") toast("info", `Added "${ref.name}" to your session.`);
}

/** The same for a pomo of the running session. `to` counts only the pomos that have not started. */
export async function rearrangeSession(entry: number, to: number | null) {
  const s = live();
  if (!s) return;
  // Show it at once. The engine's next snapshot confirms it.
  const running = s.phases[s.current].entry;
  const first = s.phases.findIndex((p) => p.state === "upcoming" && p.entry !== running);
  const later = s.phases.slice(first);
  const order = [...new Set(later.map((p) => p.entry))].filter((e) => e !== entry);
  if (to != null) order.splice(to, 0, entry);
  s.phases = [...s.phases.slice(0, first), ...order.flatMap((e) => later.filter((p) => p.entry === e))].map((p, index) => ({ ...p, index }));
  const ok = await (to == null ? call("session.remove", { entry }) : call("session.move", { entry, to }));
  if (ok === undefined) takeSnapshot((await call<Snapshot | null>("app.snapshot", {}, true)) ?? null);
}

export function planOf(setup: Setup, now = app.now): SessionPlan {
  const pomos = pomosOf(setup.schedule).map((p) => $state.snapshot(p) as Pomo);
  return { pomos, finish_at_ms: nextClockTime(setup.endsAt, now) };
}

/** Whether starting a schedule throws a session away: one that runs, or pomos on the Session page that no schedule holds. */
export function startReplaces(): boolean {
  const mine = app.draft.schedule.pomos.join();
  return !!live() || (mine !== "" && !app.schedules.some((s) => s.pomos.join() === mine));
}

/** Run the Session page's pomos, or a schedule. A schedule becomes the session, in place of any other. */
export async function start(setup: Setup) {
  app.starting = true;
  const ok = await call("session.start", { plan: planOf(setup) });
  app.starting = false;
  if (ok === undefined) return;
  if (setup.kind === "schedule") {
    // A copy of it: changing the session does not change the schedule.
    app.draft.schedule = { ...($state.snapshot(setup.schedule) as Schedule), id: "" };
    keep(app.draft);
  }
  setup.endsAt = "";
  app.draft.endsAt = "";
  goSession();
}

// ---- Picking music for a block ----

export function pickFor(picking: Picking) {
  if (picking.target === "session" && session()?.locked) {
    return toast("info", "Music is locked in until this Focus Block ends.");
  }
  go({ name: "music" });
  app.picking = picking;
}

export function cancelPick() {
  show(app.picking?.target === "editor" ? { name: "editor" } : { name: "session" });
}

export async function choose(source: Source) {
  const p = app.picking;
  if (!p) return;
  if (p.target === "editor") {
    if (app.editor) app.editor.pomo[p.side].source = source;
    show({ name: "editor" });
  } else {
    if ((await call("session.set_source", { index: p.index, source })) === undefined) return;
    show({ name: "session" });
    const block = `That ${p.side === "focus" ? "Focus" : "Recharge"} Block`;
    toast("info", source.kind === "silence" ? `${block} is now silent.` : `${block} now plays "${source.name}".`);
  }
}

// ---- The demo ----

/** Go into the demo, where the music is simulated and time runs fast, or back out of it. */
export async function setDemo(on: boolean) {
  if ((await call(on ? "demo.start" : "demo.stop", on ? { rate: DEMO_RATE } : {})) === undefined) return;
  const status = await call<Status>("app.status", {}, true);
  if (status) takeStatus(status);
}

// ---- Settings ----

export async function updateSettings(patch: Partial<Status["settings"]>) {
  if (!app.status) return;
  const settings = { ...$state.snapshot(app.status.settings), ...patch };
  app.status.settings = settings;
  await call("settings.set", { settings }, true);
}

export function closeHelp() {
  app.help = false;
  if (app.status && !app.status.settings.tutorial_seen) void updateSettings({ tutorial_seen: true });
}

// ---- Bell (browser fallback; the desktop app plays a bundled sound) ----

export function ringBell() {
  try {
    const ctx = new AudioContext();
    const t0 = ctx.currentTime + 0.02;
    const out = ctx.createGain();
    out.gain.value = 0.22;
    out.connect(ctx.destination);
    // A few inharmonic partials with slow decay: closer to a small bowl than a beep.
    const partials: [number, number, number][] = [
      [440, 1.0, 11],
      [441.2, 0.5, 10],
      [1192, 0.28, 6.4],
      [2266, 0.12, 3.6],
    ];
    for (const [freq, amp, decay] of partials) {
      const osc = ctx.createOscillator();
      const g = ctx.createGain();
      osc.frequency.value = freq;
      g.gain.setValueAtTime(0, t0);
      g.gain.linearRampToValueAtTime(amp, t0 + 0.012);
      g.gain.exponentialRampToValueAtTime(0.0001, t0 + decay);
      osc.connect(g).connect(out);
      osc.start(t0);
      osc.stop(t0 + decay + 0.1);
    }
    setTimeout(() => void ctx.close(), 13000);
  } catch {
    // no audio available
  }
}
