# Design notes

Why DialedIn is built the way it is. Written Dec 2026.

## The brief

A lightweight Mac app to keep open instead of Spotify: pick one playlist for focus & one for rest, run them as Pomodoro-style blocks, queue several of those blocks to fill an afternoon, & end on time with a fade & a bell. Blocks may run a little long so songs can finish. Skipping songs must not break the timing. Focus music is locked while a focus block runs.

## Names

| Thing | Name | Why |
| --- | --- | --- |
| The work block | **Focus** | The word everyone already uses. |
| The break block | **Rest** | One syllable. In sheet music a rest is a measured silence, & the sleep-research term for the ~90 minute rhythm is the basic *rest*-activity cycle. |
| Focus + rest pair | **Split** | A stopwatch split is one timed segment. A split record has one artist per side. & "45/15 split" is how people already say it. |
| A run of splits | **Stack** | Plain, & free of baggage. Cirillo's book calls four pomodoros a "set", but "set" is overloaded in software & in music. |
| A stack that is running | **Session** | |
| The app | **DialedIn** | What focus feels like when it works. It is also what you do to a sound, & the timer ring in the icon is a dial. |

A split is displayed like a time signature, focus minutes over rest minutes, in a Didone face, the way time signatures are engraved. The stack timeline is drawn as measures: a barline between splits & a final double barline where the bell rings. The app icon is a half note whose head is a timer ring divided 45 to 15.

## How playback works

Three ways exist to make Spotify play from a third-party Mac app.

| Option | Verdict |
| --- | --- |
| **Web API + Spotify Connect** (control a Spotify device) | Chosen. Official, stable, works with every device. Needs the Spotify app running somewhere, which DialedIn can launch hidden. |
| **Web Playback SDK** (the app becomes the player) | Not possible. It needs Encrypted Media Extensions, which macOS webviews (WKWebView) do not provide. Spotify does not support it in Electron either. |
| **librespot** (unofficial client library) | Rejected. It would make DialedIn a true single app, but it reverse-engineers Spotify's protocol, breaks when Spotify changes things, & sits outside the developer terms. Not something to put a name on. |

So DialedIn is a remote control with opinions. The audio path is Spotify's own.

## What Spotify's API allows in 2026

Spotify narrowed its Web API for development-mode apps in Feb 2026. What matters here:

- The app owner needs **Premium**, & each Client ID allows **five users**. A public Client ID baked into the app is therefore not an option: everyone brings their own.
- Playlist contents come from `GET /playlists/{id}/items` & only for playlists the user **owns or collaborates on**. Followed & editorial playlists return metadata only.
- Search returns at most **10** results per type.
- `GET /artists/{id}/top-tracks`, the bulk "several" endpoints, & several fields (`popularity`, `product`, `country`, ...) are gone.
- **All player endpoints remain**: playback state, queue (read & append), devices, transfer, play, pause, next, previous, seek, volume, shuffle, repeat.
- Redirect URIs must be HTTPS or a loopback IP literal. `http://127.0.0.1:PORT/callback` is allowed, `localhost` is not. With PKCE any port matches a registered loopback URI.
- The play queue is append-only. Apps cannot remove or reorder queued songs.

The engine is designed around the last point & the second one.

## The engine: Spotify drives, DialedIn lands

The first design that comes to mind is a "DJ" engine: compute the full list of songs for a block so they sum to the target, play that list, & recompute when the person skips. It does not survive contact with the API. A computed list cannot be edited once queued, replacing it restarts the current song, & it needs every playlist's contents, which Spotify no longer shares for followed playlists.

DialedIn inverts it:

1. **Start a block** by playing its playlist as a normal Spotify context (`PUT /me/player/play` with `context_uri`), with shuffle or in-order as chosen. Spotify advances songs natively, so skipping from the app, a media key, headphones, or a phone all just work.
2. **Mirror** what Spotify is doing: poll `GET /me/player` every 5 s during a session, & once more just after each predicted song end. Read `GET /me/player/queue` when the song changes.
3. **Decide the landing** with a pure function ([`landing.rs`](../crates/dialedin-core/src/landing.rs)) each time something changes. Inputs: now, the block's target & window, when the current song ends, the next song, & candidate songs seen in the queue. Output: keep going, end with this song, end after the next one, queue this landing song, or cut at the target.
4. **Switch** by starting the next block's context about 700 ms before the song boundary, so the change falls in the last second of the song.

Because the candidates come from the queue Spotify reports, landing songs work even for playlists whose contents the API will not list.

A landing song is queued only in the last 60 s of the current song. If the person skips before that, nothing was wasted, & the decision simply runs again.

### Tolerance

`early = min(5%, 2:30)`, `late = clamp(10%, 0:45, 5:00)`. Landing cost is 1 per ms over & 2 per ms under, so a block prefers ending a little late to ending early, & never ends earlier than the window allows. Examples: 45 min ends in 42:45 to 49:30; 25 min ends in 23:45 to 27:30 (so "23 minutes" is refused, as it should be).

### Finish times

Without a finish time, each block's target is its start plus its nominal length, & the stack drifts a little long. With one ("finish at 17:00"), every time a block starts the remaining blocks are rescaled to fit the time left ([`schedule.rs`](../crates/dialedin-core/src/schedule.rs)). Drift from one block is spread over the rest instead of accumulating, the last block ends exactly on the anchor, & pauses eat into the remaining blocks rather than moving the end. The scale is clamped to 50% to 150%; beyond that the stack simply stops at the anchor.

### The end

The last block ignores song boundaries. Its end is a time. The volume ramps down over the wind-down (150 s by default, eased in & out), playback pauses, the volume is restored only after the pause, & the bell rings. There is no bell anywhere else: the change of music is the signal.

### Things that go wrong

- **No device**: starting a stack opens the Spotify app in the background, waits for it to register, & retries.
- **Network or API failure at a boundary**: the block retries every 5 s; the session is never dropped.
- **Paused from outside the app**: noticed on the next poll & treated like a pause in the app.
- **The laptop sleeps**: all timing reads the wall clock, so a finish time is still right after waking.
- **Rate limiting**: `Retry-After` is honored.
- **A long piece that cannot land**: 5 s fade, cut at the target, volume restored.

## Testing without Spotify

`SpotifyApi` is a trait. `HttpSpotify` implements it over HTTPS; `Sim` implements it in memory with a play context, shuffle, repeat, an append-only queue, devices, volume, & playback that advances with an injected clock. The engine cannot tell them apart.

- `cargo test -p dialedin-core`: 53 tests. The session tests run whole stacks on a paused tokio clock & assert every block boundary: landing songs, skips, long pieces, finish times, pauses, the focus lock, outages at a boundary, the fade & bell ordering.
- The HTTP layer is tested on recorded-shape JSON: the `item` vs `track` rename, null entries, missing fields, error mapping. PKCE is checked against the RFC 7636 test vector.
- `npm run e2e`: the real UI in Chrome against the real engine & the simulator at 60x to 120x speed, start to bell.

What the simulator cannot prove is Spotify's real-world latency & quirks. Those need a real account; see the README for status.

## UI

- **Two zones.** The app's own screens (stack, session, editor) use warm near-blacks with bone text. The Spotify zone (library, search, player bar) sits on Spotify's canvas color `#121212` with their grays.
- **One selection style**: gray fill, thin bone outline.
- **Two tones**: bone for focus, a pewter blue for rest. No other color.
- **One loud element**: the numerals.
- System font for everything else, so it feels like a Mac app & ships no extra weight beyond one small display font.

## Layout of the code

```text
crates/dialedin-core/        engine & everything testable (no UI dependencies)
  src/landing.rs             where a block ends (pure)
  src/schedule.rs            stack -> timeline (pure)
  src/engine.rs              the session task
  src/spotify/               trait, HTTP client, PKCE, simulator
  src/app.rs                 persistence & the JSON command surface
  tests/session.rs           whole sessions in virtual time
crates/dialedin-devserver/   the core behind HTTP, for browsers & e2e
src-tauri/                   macOS shell: window, menu bar, bell
src/                         Svelte UI
e2e/run.mjs                  end-to-end script
assets/                      icon source & the bell synthesizer
```
