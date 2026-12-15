// App state and the actions that change it. Components read `app` and call
// these functions; nothing else talks to the backend.

import { isTauri, listen, rpc } from "./backend";
import { nextClockTime, ratio } from "./time";
import type {
  AlbumSummary,
  AppEvent,
  ArtistSummary,
  PhaseKind,
  PlaylistSummary,
  Route,
  Snapshot,
  Source,
  Split,
  StackDraft,
  StackPlan,
  Status,
} from "./types";

export interface Toast {
  id: number;
  level: "info" | "error";
  message: string;
}

export interface Picking {
  side: PhaseKind;
  target: "editor" | "session";
  label: string;
}

export interface Editor {
  split: Split;
  isNew: boolean;
  /** The name follows the music and times until the person types one. */
  autoName: boolean;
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
  splits: [] as Split[],
  draft: { entries: [], finish_at: null } as StackDraft,
  editor: null as Editor | null,
  picking: null as Picking | null,
  toasts: [] as Toast[],
  help: false,
  starting: false,
});

/** Work and break lengths with some evidence or tradition behind them. */
export const PRESETS = [
  { focus: 25, rest: 5, name: "Classic", note: "The original Pomodoro. Short sprints that make it easy to start." },
  { focus: 45, rest: 15, name: "Long form", note: "Time to get absorbed, then a real break. The default here." },
  { focus: 52, rest: 17, name: "DeskTime", note: "The rhythm of the most productive 10% in DeskTime's 2014 data." },
  { focus: 75, rest: 33, name: "Balanced", note: "DeskTime's 2025 update: longer stretches, much longer breaks." },
  { focus: 90, rest: 20, name: "Ultradian", note: "One full 90-minute cycle of alertness, then recovery." },
];

let snapAt = performance.now();
let toastId = 0;
let ticker: ReturnType<typeof setInterval> | undefined;
let saveDraftTimer: ReturnType<typeof setTimeout> | undefined;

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
        app.route = { name: "home" };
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
    app.splits = await rpc<Split[]>("splits.list");
    app.draft = await rpc<StackDraft>("stack.get");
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

export function go(route: Route) {
  if (sameRoute(route, app.route)) return;
  app.trail.push($state.snapshot(app.route) as Route);
  if (app.trail.length > 40) app.trail.shift();
  app.route = route;
}

export function back() {
  const prev = app.trail.pop();
  app.route = prev ?? { name: "home" };
}

// ---- Things derived from the snapshot ----

export function session() {
  return app.snap?.session ?? null;
}

export function playback() {
  return app.snap?.playback ?? null;
}

/** Song position right now, in millis. */
export function progressMs(): number {
  const pb = app.snap?.playback;
  if (!pb?.item) return 0;
  if (!pb.is_playing) return pb.progress_ms;
  return Math.max(0, Math.min(pb.item.duration_ms, pb.progress_ms + (app.now - pb.fetched_at_ms)));
}

/** True while a focus block runs and its music cannot be swapped. */
export function focusLocked(): boolean {
  const s = app.snap?.session;
  return !!s && s.locked && s.status !== "done";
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
  await call("player.play", { source, track_uri: trackUri ?? null });
}

export async function togglePlay() {
  const pb = playback();
  await call(pb?.is_playing ? "player.pause" : "player.resume");
}

// ---- Splits ----

export function blankSplit(focusMin = 45, restMin = 15): Split {
  return {
    id: "",
    name: "",
    focus: { secs: focusMin * 60, source: null, order: "shuffle" },
    rest: { secs: restMin * 60, source: null, order: "shuffle" },
  };
}

export function autoName(s: Split): string {
  const base = s.focus.source?.name ?? "Split";
  return `${base} ${ratio(s.focus.secs, s.rest.secs)}`;
}

export function editSplit(split?: Split, preset?: { focus: number; rest: number }) {
  app.editor = split
    ? { split: $state.snapshot(split) as Split, isNew: false, autoName: split.name === autoName(split) }
    : { split: blankSplit(preset?.focus, preset?.rest), isNew: true, autoName: true };
  go({ name: "editor" });
}

/** The window a block of `secs` may end in: [earliest, latest] in seconds. */
export function landingWindow(secs: number): [number, number] {
  const early = Math.min(secs * 0.05, 150);
  const late = Math.min(Math.max(secs * 0.1, 45), 300);
  return [secs - early, secs + late];
}

export async function saveEditor(): Promise<boolean> {
  const ed = app.editor;
  if (!ed) return false;
  if (ed.autoName || !ed.split.name.trim()) ed.split.name = autoName(ed.split);
  const saved = await call<Split>("splits.save", { split: $state.snapshot(ed.split) });
  if (!saved) return false;
  const i = app.splits.findIndex((s) => s.id === saved.id);
  if (i >= 0) app.splits[i] = saved;
  else app.splits.push(saved);
  if (ed.isNew && app.draft.entries.length === 0) addToStack(saved.id);
  app.editor = null;
  app.route = { name: "home" };
  app.trail = [];
  toast("info", `Saved "${saved.name}".`);
  return true;
}

export async function deleteSplit(id: string) {
  if ((await call("splits.delete", { id })) === undefined) return;
  app.splits = app.splits.filter((s) => s.id !== id);
  app.draft.entries = app.draft.entries.filter((e) => e.split_id !== id);
}

// ---- The stack being built ----

function persistDraft() {
  clearTimeout(saveDraftTimer);
  saveDraftTimer = setTimeout(() => void call("stack.set", { stack: $state.snapshot(app.draft) }, true), 300);
}

export function addToStack(splitId: string) {
  const last = app.draft.entries[app.draft.entries.length - 1];
  if (last && last.split_id === splitId) last.repeat += 1;
  else app.draft.entries.push({ split_id: splitId, repeat: 1 });
  persistDraft();
}

export function setRepeat(index: number, repeat: number) {
  if (repeat <= 0) app.draft.entries.splice(index, 1);
  else app.draft.entries[index].repeat = Math.min(repeat, 24);
  persistDraft();
}

export function moveEntry(index: number, by: number) {
  const to = index + by;
  if (to < 0 || to >= app.draft.entries.length) return;
  const [e] = app.draft.entries.splice(index, 1);
  app.draft.entries.splice(to, 0, e);
  persistDraft();
}

export function setFinishAt(value: string | null) {
  app.draft.finish_at = value;
  persistDraft();
}

export function clearStack() {
  app.draft.entries = [];
  persistDraft();
}

/** The draft with real splits filled in, ready to preview or start. */
export function buildPlan(): StackPlan {
  const entries = app.draft.entries
    .map((e) => ({ split: app.splits.find((s) => s.id === e.split_id), repeat: e.repeat }))
    .filter((e): e is { split: Split; repeat: number } => !!e.split)
    .map((e) => ({ split: $state.snapshot(e.split) as Split, repeat: e.repeat }));
  const finish = app.draft.finish_at ? nextClockTime(app.draft.finish_at, app.now) : null;
  return { entries, finish_at_ms: finish };
}

export async function startStack() {
  app.starting = true;
  const ok = await call("session.start", { plan: buildPlan() });
  app.starting = false;
  if (ok !== undefined) {
    app.route = { name: "home" };
    app.trail = [];
  }
}

// ---- Picking music for a side ----

export function pickFor(side: PhaseKind, target: Picking["target"], label: string) {
  app.picking = { side, target, label };
  go({ name: "library" });
}

export function cancelPick() {
  const p = app.picking;
  app.picking = null;
  app.route = p?.target === "editor" ? { name: "editor" } : { name: "home" };
}

export async function choose(source: Source) {
  const p = app.picking;
  if (!p) return;
  if (p.target === "editor" && app.editor) {
    app.editor.split[p.side].source = source;
    app.picking = null;
    app.route = { name: "editor" };
  } else if (p.target === "session") {
    const ok = await call("session.set_source", { kind: p.side, source });
    if (ok === undefined) return;
    app.picking = null;
    app.route = { name: "home" };
    toast("info", `${p.side === "focus" ? "Focus" : "Rest"} music is now "${source.name}".`);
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
      [440, 1.0, 5.5],
      [441.2, 0.5, 5.0],
      [1192, 0.28, 3.2],
      [2266, 0.12, 1.8],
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
    setTimeout(() => void ctx.close(), 7000);
  } catch {
    // no audio available
  }
}
