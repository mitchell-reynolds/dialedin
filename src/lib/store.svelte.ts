// App state and the actions that change it. Components read `app` and call
// these functions; nothing else talks to the backend.

import { isTauri, listen, rpc } from "./backend";
import { nextClockTime } from "./time";
import type {
  AlbumSummary,
  AppEvent,
  ArtistSummary,
  Day,
  DayPlan,
  PhaseKind,
  PlaylistSummary,
  Pomo,
  Route,
  Snapshot,
  Source,
  Status,
} from "./types";

export interface Toast {
  id: number;
  level: "info" | "error";
  message: string;
}

/** Choosing music for a side of the pomo being edited, or for block `index` of the running day. */
export type Picking = { side: PhaseKind } & ({ target: "editor" } | { target: "session"; index: number });

export interface Editor {
  /** Without an id until it is saved. */
  pomo: Pomo;
  /** Put the pomo at the end of the day once it is saved. */
  forDay: boolean;
}

/** How many pomos, and how many days, can be saved. The core enforces it. */
export const MAX_SAVED = 10;

function blankDay(): Day {
  return { id: "", name: "", pomos: [] };
}

export const app = $state({
  ready: false,
  offline: false,
  status: null as Status | null,
  snap: null as Snapshot | null,
  /** Engine clock in epoch millis, refreshed a few times per second. */
  now: Date.now(),
  route: { name: "home" } as Route,
  trail: [] as Route[],
  pomos: [] as Pomo[],
  days: [] as Day[],
  /** The day on the setup page, and the time it has to end ("HH:MM", or empty). */
  day: blankDay(),
  endsAt: "",
  editor: null as Editor | null,
  picking: null as Picking | null,
  toasts: [] as Toast[],
  help: false,
  starting: false,
});

let snapAt = performance.now();
let toastId = 0;
let ticker: ReturnType<typeof setInterval> | undefined;
let saveDayTimer: ReturnType<typeof setTimeout> | undefined;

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
        goHome();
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
    const known = (d: Day) => ({ ...d, pomos: d.pomos.filter((id) => app.pomos.some((p) => p.id === id)) });
    app.days = (await rpc<Day[]>("days.list")).map(known);
    app.day = known(await rpc<Day>("day.get"));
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

export function back() {
  show(app.trail.pop() ?? { name: "home" });
}

export function goHome() {
  app.trail = [];
  show({ name: "home" });
}

// ---- Things derived from the snapshot ----

export function session() {
  return app.snap?.session ?? null;
}

export function playback() {
  return app.snap?.playback ?? null;
}

/** The day that is running, if one is. */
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

/** Open a pomo, or a new one. */
export function editPomo(pomo?: Pomo, forDay = false) {
  const blank: Pomo = {
    id: "",
    name: "",
    description: "",
    focus: { secs: 45 * 60, source: null, order: "shuffle" },
    recharge: { secs: 15 * 60, source: null, order: "shuffle" },
  };
  app.editor = { pomo: pomo ? ($state.snapshot(pomo) as Pomo) : blank, forDay };
  go({ name: "editor" });
}

export function closeEditor() {
  app.editor = null;
  goHome();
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
  if (ed.forDay || firstEver) await addToDay(saved);
  else toast("info", `Saved "${saved.name}".`);
}

/** Show a saved pomo or day: in place, or at the top if it is new. */
function putFirst<T extends { id: string }>(list: T[], item: T) {
  const i = list.findIndex((x) => x.id === item.id);
  if (i >= 0) list[i] = item;
  else list.unshift(item);
}

export async function deletePomo(id: string) {
  if ((await call("pomos.delete", { id })) === undefined) return;
  app.pomos = app.pomos.filter((s) => s.id !== id);
  for (const day of [app.day, ...app.days]) day.pomos = day.pomos.filter((p) => p !== id);
}

// ---- Days ----

/** The setup page's day with its pomos filled in. */
export function dayPomos(): Pomo[] {
  return app.day.pomos.flatMap((id) => app.pomos.find((p) => p.id === id) ?? []);
}

function keepDay() {
  clearTimeout(saveDayTimer);
  saveDayTimer = setTimeout(() => void call("day.set", { day: $state.snapshot(app.day) }, true), 300);
}

/** Put a saved day, or an empty one, on the setup page. */
export function openDay(day: Day = blankDay()) {
  if (live()) return toast("info", "A day is running. End it to open another.");
  if (session()) void call("session.dismiss");
  app.day = $state.snapshot(day) as Day;
  app.endsAt = "";
  keepDay();
  goHome();
}

export function nameDay(name: string) {
  app.day.name = name;
  keepDay();
}

/** Whether the setup page's day differs from the saved one, or was never saved. */
export function dayChanged(): boolean {
  const saved = app.days.find((d) => d.id === app.day.id);
  return !saved || saved.name !== app.day.name.trim() || saved.pomos.join() !== app.day.pomos.join();
}

export async function saveDay() {
  const saved = await call<Day>("days.save", { day: { ...$state.snapshot(app.day), name: app.day.name.trim() } });
  if (!saved) return;
  putFirst(app.days, saved);
  app.day = structuredClone(saved);
  keepDay();
  toast("info", `Saved "${saved.name}".`);
}

export async function deleteDay() {
  const { id } = app.day;
  if ((await call("days.delete", { id })) === undefined) return;
  app.days = app.days.filter((d) => d.id !== id);
  openDay();
}

/** Add a pomo to the end: of the running day if there is one, else of the one being set up. */
export async function addToDay(pomo: Pomo) {
  if (live()) {
    if ((await call("session.append", { pomos: [$state.snapshot(pomo)] })) === undefined) return;
  } else {
    app.day.pomos.push(pomo.id);
    keepDay();
  }
  // On the setup page the bar shows it.
  if (session() || app.route.name !== "home") toast("info", `Added "${pomo.name}" to your day.`);
}

/** Move pomo `at` of the setup page's day, or drop it when `to` is null. */
export function rearrangeDay(at: number, to: number | null) {
  const [id] = app.day.pomos.splice(at, 1);
  if (to != null) app.day.pomos.splice(to, 0, id);
  keepDay();
}

/** The same for a pomo of the running day. `to` counts only the pomos that have not started. */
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

export function buildPlan(): DayPlan {
  const pomos = dayPomos().map((p) => $state.snapshot(p) as Pomo);
  return { pomos, finish_at_ms: nextClockTime(app.endsAt, app.now) };
}

export async function startDay() {
  app.starting = true;
  const ok = await call("session.start", { plan: buildPlan() });
  app.starting = false;
  if (ok === undefined) return;
  app.endsAt = "";
  goHome();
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
  show(app.picking?.target === "editor" ? { name: "editor" } : { name: "home" });
}

export async function choose(source: Source) {
  const p = app.picking;
  if (!p) return;
  if (p.target === "editor") {
    if (app.editor) app.editor.pomo[p.side].source = source;
    show({ name: "editor" });
  } else {
    if ((await call("session.set_source", { index: p.index, source })) === undefined) return;
    show({ name: "home" });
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
