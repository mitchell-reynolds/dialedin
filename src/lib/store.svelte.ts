// App state and the actions that change it. Components read `app` and call
// these functions; nothing else talks to the backend.

import { isTauri, listen, rpc } from "./backend";
import { menuUnder } from "./menu.svelte";
import { nextClockTime } from "./time";
import type {
  AlbumSummary,
  AppEvent,
  ArtistSummary,
  PhaseKind,
  PlaylistSummary,
  Pomo,
  Route,
  Schedule,
  SessionPlan,
  Snapshot,
  Source,
  Status,
} from "./types";

interface Toast {
  id: number;
  level: "info" | "error";
  message: string;
}

/** Choosing music for a side of the pomo being edited, or for block `index` of the running session. */
export type Picking = { side: PhaseKind } & ({ target: "editor" } | { target: "session"; index: number });

interface Editor {
  /** Without an id until it is saved. */
  pomo: Pomo;
  /** Whether the pomo, once saved, is added where it was asked for: the schedule on the page, or the session. */
  add: boolean;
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

/** No music at all. A Recharge Block can be silent, a Focus Block cannot. */
export const SILENCE: Source = { uri: "dialedin:silence", kind: "silence", name: "Silence", image_url: null, subtitle: null, total: null };

function blankSchedule(): Schedule {
  return { id: "", name: "", pomos: [], ends_at: null };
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
  /** Playlists, albums and artists added by their Spotify link, newest first. */
  music: [] as Source[],
  /** The schedule being made. It has no id and no name until it is saved. */
  draft: blankSchedule(),
  /** A copy of the saved schedule being changed. The schedule stays as it was until the copy is saved. */
  edit: null as Schedule | null,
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

/** The engine's clock, extrapolated from the last snapshot. */
function engineNow(): number {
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

/** Everything that is saved. */
async function load() {
  app.pomos = await rpc<Pomo[]>("pomos.list");
  const known = (s: Schedule) => ({ ...s, pomos: s.pomos.filter((id) => app.pomos.some((p) => p.id === id)) });
  app.schedules = (await rpc<Schedule[]>("schedules.list")).map(known);
  app.draft = { ...known(await rpc<Schedule>("draft.get")), id: "", name: "" };
  app.music = await rpc<Source[]>("music.list");
}

function onEvent(e: AppEvent) {
  switch (e.type) {
    case "status": {
      const was = app.status?.connection;
      app.status = e.status;
      if (e.status.connection !== "connected") {
        takeSnapshot(null);
      } else if (was !== "connected") {
        // The demo keeps pomos, schedules and music of its own, so what is saved is read again.
        clearTimeout(draftTimer);
        app.edit = null;
        app.editor = null;
        goSession();
        load().catch((err: Error) => toast("error", err.message));
        if (!e.status.settings.tutorial_seen) app.help = true;
      }
      break;
    }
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
    if (app.status.connection === "connected" && !app.status.settings.tutorial_seen) app.help = true;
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

const BROWSING: Route["name"][] = ["spotify", "liked", "playlist", "album", "artist"];

export function isBrowsing(): boolean {
  return BROWSING.includes(app.route.name);
}

/** The one place the page changes. Leaving the Spotify pages ends picking. */
function show(route: Route) {
  app.route = route;
  if (!isBrowsing()) app.picking = null;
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

function goSession() {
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

// ---- Sources ----

export const sourceOf = {
  playlist: (p: PlaylistSummary): Source => ({
    uri: p.uri,
    kind: "playlist",
    name: p.name,
    image_url: p.image_url ?? null,
    subtitle: p.owner_name ?? null,
    total: p.total ?? null,
  }),
  album: (a: AlbumSummary): Source => ({
    uri: a.uri,
    kind: "album",
    name: a.name,
    image_url: a.image_url ?? null,
    subtitle: a.artists.map((x) => x.name).join(", "),
    total: a.total ?? null,
  }),
  artist: (a: ArtistSummary): Source => ({
    uri: a.uri,
    kind: "artist",
    name: a.name,
    image_url: a.image_url ?? null,
    subtitle: "Artist",
    total: null,
  }),
  liked: (total?: number | null): Source => ({
    uri: "dialedin:liked",
    kind: "liked",
    name: "Liked Songs",
    image_url: null,
    subtitle: "Your saved songs",
    total: total ?? null,
  }),
};

/** The page that shows a source: a playlist, album or artist by the id that ends its uri, or else Liked Songs. */
export function routeOf(source: Source): Route {
  const kind = source.kind;
  return kind === "playlist" || kind === "album" || kind === "artist" ? { name: kind, id: source.uri.split(":").pop()! } : { name: "liked" };
}

// ---- Music added by link ----

/** Add the playlist, album or artist a pasted Spotify link leads to. True once it is added. */
export async function addMusic(link: string): Promise<boolean> {
  const added = await call<{ source: Source; named: boolean }>("music.add", { link });
  if (!added) return false;
  app.music = (await call<Source[]>("music.list", {}, true)) ?? app.music;
  // The pomos that play it show its name and cover as they are now.
  if (added.named) app.pomos = (await call<Pomo[]>("pomos.list", {}, true)) ?? app.pomos;
  toast("info", added.named ? `Added "${added.source.name}".` : "Added. Spotify did not tell its name: add the link again later to get it.");
  return true;
}

/** Take it off the list. Pomos that play it keep playing it. */
export async function removeMusic(source: Source) {
  if ((await call("music.remove", { uri: source.uri })) === undefined) return;
  app.music = app.music.filter((m) => m.uri !== source.uri);
}

// ---- Player ----

export async function play(source: Source, trackUri?: string) {
  names[source.uri] = source.name;
  await call("player.play", { source, track_uri: trackUri ?? null });
}

export async function togglePlay() {
  const pb = playback();
  await call(pb?.is_playing ? "player.pause" : "player.resume");
}

/** Names of what was played, by uri. Null: Spotify was asked and does not say. */
const names = $state<Record<string, string | null>>({});

/** The playlist, album or artist behind the current song. */
export function playingFrom(): string {
  const pb = playback();
  const s = live();
  const block = s?.phases[s.current].source;
  const uri = pb?.context_uri;
  // Liked Songs play as a plain list of songs, so Spotify names no context.
  if (block && (block.uri === uri || (block.kind === "liked" && !uri))) return block.name;
  return (uri && names[uri]) || (pb?.item?.album?.name ?? "");
}

/** Find out what music started outside dialedin is called. */
export async function learnName(uri: string) {
  if (uri in names) return;
  names[uri] = null;
  names[uri] = (await call<string | null>("catalog.name", { uri }, true)) ?? null;
}

// ---- Pomos ----

/** Open a pomo, or a new one. With `add`, saving it also adds it to the schedule on this page, or else to the session. */
export function editPomo(pomo?: Pomo, add = false) {
  // During a Focus Block a pomo can be made. None can be changed.
  if (pomo && live()?.locked) return toast("info", "Pomos are locked in until this Focus Block ends.");
  const blank: Pomo = {
    id: "",
    name: "",
    description: "",
    focus: { secs: 45 * 60, source: null, order: "shuffle" },
    recharge: { secs: 15 * 60, source: null, order: "shuffle" },
  };
  const from = app.route.name === "editor" ? app.editor?.from : ($state.snapshot(app.route) as Route);
  app.editor = { pomo: pomo ? ($state.snapshot(pomo) as Pomo) : blank, add, from: from ?? { name: "session" } };
  go({ name: "editor" });
}

export function closeEditor() {
  const from = app.editor?.from ?? { name: "session" };
  app.editor = null;
  show(from);
}

/** Whether a save is on its way. A second press meanwhile, as from a double click, saves nothing more. */
let saving = false;

async function saveOnce<T>(method: string, params: Record<string, unknown>): Promise<T | undefined> {
  if (saving) return undefined;
  saving = true;
  const saved = await call<T>(method, params);
  saving = false;
  return saved;
}

export async function saveEditor() {
  const ed = app.editor;
  if (!ed) return;
  // A pomo nobody named is called after its focus music.
  const name = ed.pomo.name.trim() || ed.pomo.focus.source?.name;
  const pomo = { ...$state.snapshot(ed.pomo), name };
  const saved = await saveOnce<Pomo>("pomos.save", { pomo });
  if (!saved) return;
  const firstEver = app.pomos.length === 0;
  putFirst(app.pomos, saved);
  closeEditor();
  const schedule = ed.add && ed.from.name === "schedule" ? changing(ed.from.id) : null;
  if (schedule) addTo(schedule, refOf.pomo(saved));
  else if (ed.add || firstEver) await addToSession(refOf.pomo(saved));
  else toast("info", `Saved "${saved.name}".`);
}

/** Show a saved pomo or schedule: in place, or at the top if it is new. */
function putFirst<T extends { id: string }>(list: T[], item: T) {
  const i = list.findIndex((x) => x.id === item.id);
  if (i >= 0) list[i] = item;
  else list.unshift(item);
}

/** Under the box that adds a pomo: the saved pomos to choose from, and a new one. */
export function addPomoMenu(box: Element, add: (pomo: Pomo) => void) {
  if (app.pomos.length === 0) return editPomo(undefined, true);
  menuUnder(box, "Add a pomo", [
    ...app.pomos.map((p) => ({ label: p.name, detail: `${Math.round(p.focus.secs / 60)}/${Math.round(p.recharge.secs / 60)}`, onpick: () => add(p) })),
    { label: "New pomo", onpick: () => editPomo(undefined, true) },
  ]);
}

export async function deletePomo(id: string) {
  if ((await call("pomos.delete", { id })) === undefined) return;
  app.pomos = app.pomos.filter((s) => s.id !== id);
  for (const s of [app.draft, app.edit, ...app.schedules]) {
    if (s) s.pomos = s.pomos.filter((p) => p !== id);
  }
}

// ---- Schedules: the one being made, and the saved ones ----

/** A schedule's pomos, filled in. */
export function pomosOf(schedule: Schedule): Pomo[] {
  return schedule.pomos.flatMap((id) => app.pomos.find((p) => p.id === id) ?? []);
}

/** The pomos a saved pomo or schedule adds. */
function idsOf(ref: Ref): string[] {
  if (ref.kind === "pomo") return app.pomos.some((p) => p.id === ref.id) ? [ref.id] : [];
  return pomosOf(app.schedules.find((s) => s.id === ref.id) ?? blankSchedule()).map((p) => p.id);
}

/** What changes on the page of schedule `id`: the schedule being made, or the copy of a saved one that is being changed. */
export function changing(id: string): Schedule | null {
  if (id === "") return app.draft;
  return app.edit?.id === id ? app.edit : null;
}

/** The schedule being made is kept on disk as it grows. A copy being changed is kept when it is saved. */
function keep(schedule: Schedule) {
  if (schedule.id !== "") return;
  clearTimeout(draftTimer);
  draftTimer = setTimeout(writeDraft, 300);
}

function writeDraft() {
  void call("draft.set", { draft: $state.snapshot(app.draft) }, true);
}

/** Add a saved pomo, or a schedule's pomos, at the end. */
export function addTo(schedule: Schedule, ref: Ref) {
  schedule.pomos.push(...idsOf(ref));
  keep(schedule);
}

/** Move pomo `at`, or drop it when `to` is null. */
export function rearrange(schedule: Schedule, at: number, to: number | null) {
  const [id] = schedule.pomos.splice(at, 1);
  if (to != null) schedule.pomos.splice(to, 0, id);
  keep(schedule);
}

export function newSchedule() {
  go({ name: "schedule", id: "" });
}

export function openSchedule(schedule: Schedule) {
  go({ name: "schedule", id: schedule.id });
}

/** Start changing a saved schedule, or stop and drop the changes. */
export function editSchedule(schedule: Schedule | null) {
  app.edit = schedule ? ($state.snapshot(schedule) as Schedule) : null;
}

/** Save the schedule being made, or the changes to a saved one, under `name`. True once it is saved. */
export async function saveSchedule(from: Schedule, name: string): Promise<boolean> {
  const before = app.schedules.find((s) => s.id === from.id);
  const schedule: Schedule = { id: from.id, name: name.trim(), pomos: [...from.pomos], ends_at: before?.ends_at ?? null };
  const saved = await saveOnce<Schedule>("schedules.save", { schedule });
  if (!saved) return false;
  putFirst(app.schedules, saved);
  if (from.id === "") {
    app.draft = blankSchedule();
    // At once: quitting now must not leave the saved pomos in the schedule being made.
    clearTimeout(draftTimer);
    writeDraft();
    // Its own page takes the place of the page it was made on.
    if (app.route.name === "schedule" && app.route.id === "") show({ name: "schedule", id: saved.id });
  } else if (app.edit?.id === saved.id) {
    app.edit = null;
  }
  toast("info", `Saved "${saved.name}".`);
  return true;
}

/** Have a saved schedule's sessions end at a time of day, "HH:MM", or with null when its pomos do. */
export async function setEndsAt(id: string, endsAt: string | null) {
  const schedule = app.schedules.find((s) => s.id === id);
  if (!schedule) return;
  const before = schedule.ends_at;
  schedule.ends_at = endsAt;
  if ((await call("schedules.save", { schedule: $state.snapshot(schedule) })) === undefined) schedule.ends_at = before;
}

export async function deleteSchedule(id: string) {
  if ((await call("schedules.delete", { id })) === undefined) return;
  app.schedules = app.schedules.filter((s) => s.id !== id);
  if (app.edit?.id === id) app.edit = null;
  if (app.route.name === "schedule" && app.route.id === id) goSession();
}

// ---- The session ----

/**
 * Add to the end of the running session. With no session running, a pomo goes
 * into the schedule being made, and a schedule's own page opens: a session
 * starts from a saved schedule.
 */
export async function addToSession(ref: Ref) {
  if (live()) {
    const pomos = idsOf(ref).map((id) => $state.snapshot(app.pomos.find((p) => p.id === id)) as Pomo);
    if (pomos.length === 0 || (await call("session.append", { pomos })) === undefined) return;
    // On the Session page the bar shows it.
    if (app.route.name !== "session") toast("info", `Added "${ref.name}" to your session.`);
    return;
  }
  const schedule = ref.kind === "schedule" && app.schedules.find((s) => s.id === ref.id);
  if (schedule) return openSchedule(schedule);
  addTo(app.draft, ref);
  newSchedule();
}

/** Move a pomo of the running session, or take it out when `to` is null. `to` counts only the pomos that have not started. */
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

/** What a schedule runs: its pomos, and its ending time if it has one. */
export function planOf(schedule: Schedule, now = app.now): SessionPlan {
  const pomos = pomosOf(schedule).map((p) => $state.snapshot(p) as Pomo);
  return { pomos, finish_at_ms: schedule.ends_at ? nextClockTime(schedule.ends_at, now) : null };
}

async function run(plan: SessionPlan) {
  app.starting = true;
  const ok = await call("session.start", { plan });
  app.starting = false;
  if (ok !== undefined) goSession();
}

/** Start a saved schedule. It becomes the session, in place of any other. */
export async function start(schedule: Schedule) {
  await run(planOf(schedule));
}

/** Run the pomos of the session that just ended once more. */
export async function runAgain() {
  const ended = session();
  if (!ended) return;
  const ids = [...new Map(ended.phases.map((p) => [p.entry, p.pomo_id])).values()];
  const pomos = ids.flatMap((id) => app.pomos.find((p) => p.id === id) ?? []).map((p) => $state.snapshot(p) as Pomo);
  await run({ pomos, finish_at_ms: null });
}

// ---- Picking music for a block ----

export function pickFor(picking: Picking) {
  if (picking.target === "session" && session()?.locked) {
    return toast("info", "Music is locked in until this Focus Block ends.");
  }
  go({ name: "spotify" });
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

// ---- Settings ----

export async function updateSettings(patch: Partial<Status["settings"]>) {
  if (!app.status) return;
  const settings = { ...$state.snapshot(app.status.settings), ...patch };
  app.status.settings = settings;
  await call("settings.set", { settings }, true);
}

/** Take dialedin off this Mac, with everything it saved. The app quits. */
export async function uninstall() {
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("uninstall");
  } catch (e) {
    toast("error", String(e));
  }
}

export function closeHelp() {
  app.help = false;
  if (app.status && !app.status.settings.tutorial_seen) void updateSettings({ tutorial_seen: true });
}

// ---- Bell (browser fallback; the desktop app plays a bundled sound) ----

function ringBell() {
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
