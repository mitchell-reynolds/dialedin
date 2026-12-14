// Time formatting. Clock times are always 24-hour.

const pad = (n: number) => String(n).padStart(2, "0");

/** 17:05 */
export function clock(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 3:07 or 1:02:03, for song lengths and positions. */
export function dur(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(sec)}` : `${m}:${pad(sec)}`;
}

/** Countdown split into the minutes and seconds parts, e.g. ["31", "07"]. */
export function countdown(ms: number): [string, string] {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return [String(Math.floor(s / 60)), pad(s % 60)];
}

/** 45 min, 1 h 30 min, 3 h */
export function span(secs: number): string {
  const m = Math.round(secs / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  const rest = m % 60;
  return rest === 0 ? `${h} h` : `${h} h ${rest} min`;
}

/** "45/15" for a split. */
export function ratio(focusSecs: number, restSecs: number): string {
  const f = Math.round(focusSecs / 60);
  const r = Math.round(restSecs / 60);
  return r > 0 ? `${f}/${r}` : `${f}`;
}

/** Parse "17:00" as the next time the wall clock shows it, relative to `now`. */
export function nextClockTime(hhmm: string, now: number): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm.trim());
  if (!m) return null;
  const h = Number(m[1]);
  const min = Number(m[2]);
  if (h > 23 || min > 59) return null;
  const d = new Date(now);
  d.setHours(h, min, 0, 0);
  if (d.getTime() <= now) d.setDate(d.getDate() + 1);
  return d.getTime();
}
