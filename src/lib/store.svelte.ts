// App state and the actions that change it. Components read `app` and call
// these functions; nothing else talks to the backend.

import { isTauri, listen, rpc } from "./backend";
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
  /** On the Session page: the schedule it was saved as or started from, if any. */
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

function onEvent(e: AppEvent) {
  switch (e.type) {
    case "status": {
      const was = app.status?.connection;
      app.status = e.status;
      if (e.status.connection !== "connected") {
        takeSnapshot(null);
      } else if (was !== "connected") {
        if (!e.status.settings.tutorial_seen) app.help = true;
        goSession();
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
    app.pomos = await rpc<Pomo[]>("pomos.list");
    const known = (s: Schedule) => ({ ...s, pomos: s.pomos.filter((id) => app.pomos.some((p) => p.id === id)) });
    app.schedules = (await rpc<Schedule[]>("schedules.list")).map(known);
    app.draft.schedule = known(await rpc<Schedule>("draft.get"));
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

/** Whether the Session page's pomos differ from the schedule they came from, or never were one. */
export function draftChanged(): boolean {
  const d = app.draft.schedule;
  const saved = app.schedules.find((s) => s.id === d.id);
  return !saved || saved.name !== d.name.trim() || saved.pomos.join() !== d.pomos.join();
}

/** Save the Session page's pomos as a schedule: the one they came from, or a new one. */
export async function saveDraft() {
  const d = app.draft.schedule;
  const saved = await call<Schedule>("schedules.save", { schedule: { ...$state.snapshot(d), name: d.name.trim() } });
  if (!saved) return;
  putFirst(app.schedules, saved);
  // A change made while it was on its way stays, as a change.
  if (app.draft.schedule === d) {
    d.id = saved.id;
    keep(app.draft);
  }
  if (app.open?.schedule.id === saved.id) app.open.schedule = structuredClone(saved);
  toast("info", `Saved "${saved.name}".`);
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
  if (app.draft.schedule.id === id) {
    app.draft.schedule.id = "";
    keep(app.draft);
  }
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

/** Whether starting a schedule throws a session away: one that runs, or pomos on the Session page that were never saved. */
export function startReplaces(): boolean {
  return !!live() || (app.draft.schedule.pomos.length > 0 && draftChanged());
}

/** Run the Session page's pomos, or a schedule. A schedule becomes the session, in place of any other. */
export async function start(setup: Setup) {
  app.starting = true;
  const ok = await call("session.start", { plan: planOf(setup) });
  app.starting = false;
  if (ok === undefined) return;
  if (setup.kind === "schedule") {
    app.draft.schedule = $state.snapshot(setup.schedule) as Schedule;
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
    toast("info", `That ${p.side === "focus" ? "Focus" : "Recharge"} Block now plays "${source.name}".`);
  }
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
