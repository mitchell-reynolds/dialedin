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
  Route,
  Snapshot,
  Source,
  Pomo,
  ScheduleDraft,
  SchedulePlan,
  Status,
} from "./types";

export interface Toast {
  id: number;
  level: "info" | "error";
  message: string;
}

/** Choosing music for a side of the pomo being edited, or for block `index` of the running schedule. */
export type Picking = { side: PhaseKind } & ({ target: "editor" } | { target: "session"; index: number });

export interface Editor {
  pomo: Pomo;
  isNew: boolean;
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
  draft: { entries: [] } as ScheduleDraft,
  editor: null as Editor | null,
  picking: null as Picking | null,
  toasts: [] as Toast[],
  help: false,
  starting: false,
});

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
    app.draft = await rpc<ScheduleDraft>("schedule.get");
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

/** Seconds left in the running block: the one countdown every view shows. Negative while a last song runs over. */
export function secsLeft(): number {
  const s = session();
  return s && s.status !== "done" ? Math.ceil((s.timer_ends_ms - app.now) / 1000) : 0;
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

// ---- Pomos ----

export function editPomo(pomo?: Pomo) {
  const blank: Pomo = {
    id: "",
    name: "",
    description: "",
    focus: { secs: 45 * 60, source: null, order: "shuffle" },
    rest: { secs: 15 * 60, source: null, order: "shuffle" },
  };
  app.editor = pomo ? { pomo: $state.snapshot(pomo) as Pomo, isNew: false } : { pomo: blank, isNew: true };
  go({ name: "editor" });
}

export function closeEditor() {
  app.editor = null;
  goHome();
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
  // A pomo nobody named is called after its focus music.
  const name = ed.pomo.name.trim() || ed.pomo.focus.source?.name;
  const pomo = { ...$state.snapshot(ed.pomo), name };
  const saved = await call<Pomo>("pomos.save", { pomo });
  if (!saved) return false;
  const i = app.pomos.findIndex((s) => s.id === saved.id);
  if (i >= 0) app.pomos[i] = saved;
  else app.pomos.push(saved);
  if (ed.isNew && app.draft.entries.length === 0) addToDraft(saved.id);
  closeEditor();
  toast("info", `Saved "${saved.name}".`);
  return true;
}

export async function deletePomo(id: string) {
  if ((await call("pomos.delete", { id })) === undefined) return;
  app.pomos = app.pomos.filter((s) => s.id !== id);
  app.draft.entries = app.draft.entries.filter((e) => e.pomo_id !== id);
}

// ---- The schedule being built ----

function persistDraft() {
  clearTimeout(saveDraftTimer);
  saveDraftTimer = setTimeout(() => void call("schedule.set", { schedule: $state.snapshot(app.draft) }, true), 300);
}

function addToDraft(pomoId: string) {
  const last = app.draft.entries[app.draft.entries.length - 1];
  if (last && last.pomo_id === pomoId) last.repeat += 1;
  else app.draft.entries.push({ pomo_id: pomoId, repeat: 1 });
  persistDraft();
}

/** Add a pomo to the end: of the running schedule if there is one, else of the one being built. */
export async function addToSchedule(pomoId: string) {
  if (!session() || session()!.status === "done") return addToDraft(pomoId);
  const pomo = app.pomos.find((p) => p.id === pomoId);
  if (!pomo) return;
  const entries = [{ pomo: $state.snapshot(pomo), repeat: 1 }];
  if ((await call("session.append", { entries })) !== undefined) toast("info", `Added "${pomo.name}" to the end.`);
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

export function clearSchedule() {
  app.draft.entries = [];
  persistDraft();
}

/** The draft with real pomos filled in, ready to preview or start. `finishAt` is "HH:MM". */
export function buildPlan(finishAt: string | null = null): SchedulePlan {
  const entries = app.draft.entries
    .map((e) => ({ pomo: app.pomos.find((s) => s.id === e.pomo_id), repeat: e.repeat }))
    .filter((e): e is { pomo: Pomo; repeat: number } => !!e.pomo)
    .map((e) => ({ pomo: $state.snapshot(e.pomo) as Pomo, repeat: e.repeat }));
  return { entries, finish_at_ms: finishAt ? nextClockTime(finishAt, app.now) : null };
}

export async function startSchedule(finishAt: string | null = null) {
  app.starting = true;
  const ok = await call("session.start", { plan: buildPlan(finishAt) });
  app.starting = false;
  if (ok !== undefined) goHome();
}

// ---- Picking music for a block ----

export function pickFor(picking: Picking) {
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
    toast("info", `That ${p.side === "focus" ? "Focus" : "Rest"} Block now plays "${source.name}".`);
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
