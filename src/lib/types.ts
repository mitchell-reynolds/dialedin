// Shapes shared with the Rust core (crates/dialedin-core). Field names match the
// JSON the core produces, so nothing is renamed on the way in or out.

/** `silence` is no music at all: a Recharge Block can be silent. */
export type SourceKind = "playlist" | "album" | "artist" | "liked" | "silence";
export type PlayOrder = "shuffle" | "in_order";
export type PhaseKind = "focus" | "recharge";

export interface Source {
  uri: string;
  kind: SourceKind;
  name: string;
  image_url?: string | null;
  subtitle?: string | null;
}

export interface Side {
  secs: number;
  source: Source | null;
  order: PlayOrder;
}

export interface Pomo {
  id: string;
  name: string;
  description: string;
  focus: Side;
  recharge: Side;
}

/** Pomos by id, so an edited pomo changes every schedule it is in. */
export interface Schedule {
  /** Empty until the schedule is saved. */
  id: string;
  name: string;
  pomos: string[];
}

export interface SessionPlan {
  pomos: Pomo[];
  finish_at_ms?: number | null;
}

export interface Preset {
  name: string;
  focus_min: number;
  recharge_min: number;
}

export interface Settings {
  presets: Preset[];
  wind_down_secs: number;
  bell: boolean;
  lead_ms: number;
  cut_fade_secs: number;
  launch_spotify: boolean;
  pause_at_end: boolean;
  tutorial_seen: boolean;
}

export interface Track {
  uri: string;
  name: string;
  artist: string;
  album: string;
  duration_ms: number;
  image_url?: string | null;
}

/** What the Spotify app on this Mac is doing. */
export interface Playback {
  is_playing: boolean;
  progress_ms: number;
  item?: Track | null;
  /** The Spotify app's own volume, 0 to 100. */
  volume_percent: number;
  shuffle: boolean;
  repeat: boolean;
  fetched_at_ms: number;
}

export type LandingMode = "open" | "song" | "cut" | "final";

export type NoticeCode = "not_running" | "not_allowed" | "not_installed" | "unsupported" | "no_answer" | "not_started" | "error";

export interface PhaseView {
  index: number;
  /** Which pomo of the session this is. It stays the same when pomos move. */
  entry: number;
  pomo_id: string;
  pomo_name: string;
  kind: PhaseKind;
  source: Source;
  order: PlayOrder;
  nominal_ms: number;
  start_ms: number;
  end_ms: number;
  state: "done" | "current" | "upcoming";
}

export interface SessionView {
  id: number;
  status: "running" | "done";
  phases: PhaseView[];
  current: number;
  started_at_ms: number;
  ends_at_ms: number;
  anchored: boolean;
  target_ms: number;
  /** What every countdown counts down to. */
  timer_ends_ms: number;
  window: { early_ms: number; late_ms: number };
  landing: { mode: LandingMode; at_ms: number | null; track_uri: string | null };
  locked: boolean;
}

export interface Snapshot {
  seq: number;
  now_ms: number;
  rate: number;
  /** Null while the Spotify app is not open. */
  playback: Playback | null;
  session: SessionView | null;
  notice: { code: NoticeCode; message: string } | null;
}

export interface Status {
  /** True while the music is simulated. */
  demo: boolean;
  settings: Settings;
  version: string;
  platform: string;
}

export interface PreviewBlock {
  kind: PhaseKind;
  pomo_name: string;
  entry: number;
  start_ms: number;
  end_ms: number;
  nominal_ms: number;
}

export interface Preview {
  blocks: PreviewBlock[];
  start_ms: number;
  end_ms: number;
  nominal_ms: number;
  scale: number;
  fits: boolean;
}

export type AppEvent =
  | { type: "status"; status: Status }
  | { type: "snapshot"; snapshot: Snapshot }
  | { type: "bell" }
  | { type: "toast"; level: string; message: string }
  | { type: "phase_changed"; kind: PhaseKind; pomo_name: string; source_name: string; index: number }
  | { type: "session_done" };

export type Route =
  | { name: "session" }
  | { name: "schedule"; id: string }
  | { name: "schedules" }
  | { name: "pomos" }
  | { name: "music" }
  | { name: "editor" }
  | { name: "settings" };
