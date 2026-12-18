// Shapes shared with the Rust core (crates/dialedin-core). Field names match the
// JSON the core produces, so nothing is renamed on the way in or out.

/** `silence` is no music at all: a Recharge Block can be silent. */
export type SourceKind = "playlist" | "album" | "artist" | "liked" | "silence";
export type PlayOrder = "shuffle" | "in_order";
export type PhaseKind = "focus" | "recharge";
export type RepeatMode = "off" | "context" | "track";

export interface Source {
  uri: string;
  kind: SourceKind;
  name: string;
  image_url?: string | null;
  subtitle?: string | null;
  total?: number | null;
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
  /** The time its sessions end, "HH:MM". Without one they end when the pomos do. */
  ends_at?: string | null;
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

export interface ArtistRef {
  id: string;
  name: string;
}

export interface Track {
  uri: string;
  id: string;
  name: string;
  artists: ArtistRef[];
  album?: { id: string; name: string } | null;
  duration_ms: number;
  image_url?: string | null;
  explicit: boolean;
  playable: boolean;
}

export interface Device {
  id: string;
  name: string;
  kind: string;
  is_active: boolean;
  volume_percent?: number | null;
  supports_volume: boolean;
  is_restricted: boolean;
}

export interface Playback {
  device: Device;
  is_playing: boolean;
  progress_ms: number;
  item?: Track | null;
  context_uri?: string | null;
  shuffle: boolean;
  repeat: RepeatMode;
  fetched_at_ms: number;
}

export type LandingMode = "open" | "song" | "cut" | "final";

export type NoticeCode = "unauthorized" | "premium" | "no_device" | "rate_limited" | "network" | "error";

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
  playback: Playback | null;
  upcoming: Track[];
  devices: Device[];
  /** Which of `devices` is the Spotify app on this computer. */
  here_device: string | null;
  /** The device picked in dialedin: what plays next plays there. */
  chosen_device: string | null;
  /** The device the music is on its way to. */
  moving_to: string | null;
  session: SessionView | null;
  notice: { code: NoticeCode; message: string } | null;
}

export interface UserProfile {
  id: string;
  name: string;
  image_url?: string | null;
}

export interface Status {
  connection: "disconnected" | "connecting" | "connected";
  demo: boolean;
  user: UserProfile | null;
  client_id: string | null;
  redirect_uri: string;
  auth_url: string | null;
  auth_error: string | null;
  settings: Settings;
  version: string;
  platform: string;
}

export interface PlaylistSummary {
  id: string;
  uri: string;
  name: string;
  description?: string | null;
  owner_name?: string | null;
  owner_id?: string | null;
  image_url?: string | null;
  total?: number | null;
  readable: boolean;
}

export interface AlbumSummary {
  id: string;
  uri: string;
  name: string;
  artists: ArtistRef[];
  image_url?: string | null;
  year?: string | null;
  total?: number | null;
}

export interface ArtistSummary {
  id: string;
  uri: string;
  name: string;
  image_url?: string | null;
}

export interface Page<T> {
  items: T[];
  total: number;
  offset: number;
  next?: string | null;
}

export interface SearchResults {
  tracks: Track[];
  artists: ArtistSummary[];
  albums: AlbumSummary[];
  playlists: PlaylistSummary[];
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
  /** A saved schedule's page, or with an empty id the one being made. */
  | { name: "schedule"; id: string }
  | { name: "schedules" }
  | { name: "pomos" }
  | { name: "spotify" }
  | { name: "liked" }
  | { name: "playlist"; id: string }
  | { name: "album"; id: string }
  | { name: "artist"; id: string }
  | { name: "editor" }
  | { name: "settings" };
