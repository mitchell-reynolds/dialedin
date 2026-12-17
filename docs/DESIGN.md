# Design notes

Why dialedin is built the way it is. Written Dec 2026.

## The brief

A lightweight Mac app to keep open instead of Spotify: pick one playlist for focus & one to recharge, run them as Pomodoro-style blocks, line up several of those blocks to fill a session, & end on time with a fade & a bell. Blocks may run a little long so songs can finish. Skipping songs must not break the timing. Music is locked in while a Focus Block runs.

## Names

| Thing | Name | Why |
| --- | --- | --- |
| The work block | **Focus Block** | The word everyone already uses. It plays **focus music**. |
| The break block | **Recharge Block** | Says what the break is for. It plays **recharge sounds**. |
| Focus + recharge pair | **Pomo** | Short for pomodoro, the technique it comes from. |
| A saved run of pomos | **Schedule** | Pomos should fit around your schedule, not the other way round. |
| The pomos that run now | **Session** | A started schedule, or pomos put together on the Session page. |
| The app | **dialedin** | What focus feels like when it works. It is also what you do to a sound, & the timer ring in the icon is a dial. |

A pomo is displayed like a time signature, focus minutes over recharge minutes, in a Didone face, the way time signatures are engraved. A session or a schedule is a row of bars, one per pomo, split in two colors. The app icon is a half note whose head is a timer ring divided 45 to 15.

A schedule holds its pomos by id, not as copies, so changing a pomo changes every schedule it is in. Starting a schedule copies it into the session, so changing the schedule afterwards leaves the session alone, & a session that is already running keeps the pomos it started with.

## How playback works

Three ways exist to make Spotify play from a third-party Mac app.

| Option | Verdict |
| --- | --- |
| **Web API + Spotify Connect** (control a Spotify device) | Chosen. Official, stable, works with every device. Needs the Spotify app running somewhere, which dialedin can launch hidden. |
| **Web Playback SDK** (the app becomes the player) | Not possible. It needs Encrypted Media Extensions, which macOS webviews (WKWebView) do not provide. Spotify does not support it in Electron either. |
| **librespot** (unofficial client library) | Rejected. It would make dialedin a true single app, but it reverse-engineers Spotify's protocol, breaks when Spotify changes things, & sits outside the developer terms. Not something to put a name on. |

So dialedin is a remote control with opinions. The audio path is Spotify's own.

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

## The engine: Spotify drives, dialedin lands

The first design that comes to mind is a "DJ" engine: compute the full list of songs for a block so they sum to the target, play that list, & recompute when the person skips. It does not survive contact with the API. A computed list cannot be edited once queued, replacing it restarts the current song, & it needs every playlist's contents, which Spotify no longer shares for followed playlists.

dialedin inverts it:

1. **Start a block** by playing its playlist as a normal Spotify context (`PUT /me/player/play` with `context_uri`), with shuffle or in-order as chosen. Spotify advances songs natively, so skipping from the app, a media key, headphones, or a phone all just work.
2. **Mirror** what Spotify is doing: poll `GET /me/player` every 5 s during a session, & once more just after each predicted song end. Read `GET /me/player/queue` when the song changes.
3. **Decide the landing** with a pure function ([`landing.rs`](../crates/dialedin-core/src/landing.rs)) each time something changes. Inputs: now, the block's target & window, when the current song ends, the next song, & candidate songs seen in the queue. Output: keep going, end with this song, end after the next one, queue this landing song, or cut at the target.
4. **Switch** by starting the next block's context about 700 ms before the song boundary, so the change falls in the last second of the song.

Because the candidates come from the queue Spotify reports, landing songs work even for playlists whose contents the API will not list.

A landing song is queued only in the last 60 s of the current song. If the person skips before that, nothing was wasted, & the decision simply runs again.

### Tolerance

`early = min(5%, 2:30)`, `late = clamp(10%, 0:45, 5:00)`. Landing cost is 1 per ms over & 2 per ms under, so a block prefers ending a little late to ending early, & never ends earlier than the window allows. Examples: 45 min ends in 42:45 to 49:30; 25 min ends in 23:45 to 27:30 (so "23 minutes" is refused, as it should be).

### Ending times

Without an ending time, each block's target is its start plus its nominal length, & the session drifts a little long. With one ("ends 17:00"), every time a block starts the remaining blocks are rescaled to fit the time left ([`timeline.rs`](../crates/dialedin-core/src/timeline.rs)). Drift from one block is spread over the others instead of accumulating, & the last block ends exactly on the anchor. The scale is clamped to 50% to 150%; beyond that the session simply stops at the anchor. Deleting a pomo moves the anchor earlier by its length, so the others keep theirs.

### Changing a running session

Pomos that have not started can be moved, deleted or added at any moment. Music is stricter: while a Focus Block runs, no block's music changes, & songs cannot be queued. While a Recharge Block runs, its own music & that of every later block can.

### The end

The last block ignores song boundaries. Its end is a time. The volume goes down in three steps over the wind-down (150 s by default), each 20% quieter than the one before, then playback pauses, the volume is restored only after the pause, & the bell rings. There is no bell anywhere else: the change of music is the signal.

### Things that go wrong

- **No device**: starting a session opens the Spotify app in the background, waits for it to register, & retries.
- **Music that does not move**: Spotify accepts a request to move the music to another device & sometimes does nothing, most often for a device that woke up a moment ago. The engine looks at where the music is, asks a second time after 5 s, & says so if it still has not moved. The device picked in dialedin is named in the next play request for as long as the music is not on it; moving the music from Spotify itself ends that.
- **A device Spotify does not list**: the Web API lists only devices with a live Spotify session, so a Cast speaker nobody is playing on cannot be found or woken from here. This Mac is the exception: its own Spotify app can be started, so the device menu always offers it.
- **Network or API failure at a boundary**: the block retries every 5 s; the session is never dropped.
- **Paused, here or from outside the app**: only the music stops. The timer keeps going, & the next block still starts its music.
- **The laptop sleeps**: all timing reads the wall clock, so an ending time is still right after waking.
- **Rate limiting**: `Retry-After` is honored.
- **A long piece that cannot land**: 5 s fade, cut at the target, volume restored.

## Testing without Spotify

`SpotifyApi` is a trait. `HttpSpotify` implements it over HTTPS; `Sim` implements it in memory with a play context, shuffle, repeat, an append-only queue, devices, volume, & playback that advances with an injected clock. The engine cannot tell them apart.

- `cargo test -p dialedin-core`: the session tests run whole sessions on a paused tokio clock & assert every block boundary: landing songs, skips, long pieces, ending times, pauses, moved & deleted pomos, the focus lock, outages at a boundary, the fade & bell ordering.
- The HTTP layer is tested on recorded-shape JSON: the `item` vs `track` rename, null entries, missing fields, error mapping. PKCE is checked against the RFC 7636 test vector.
- `npm run e2e`: the real UI in Chrome against the real engine & the simulator at 60x to 120x speed, start to bell.
- `npm run e2e:devices`: the device menu at real speed, with the simulated Spotify app on the Mac closed, starting, & open.

What the simulator cannot prove is Spotify's real-world latency & quirks. Those need a real account; see the README for status.

## UI

- **One layout.** The Session page, before & while it runs, & a schedule's own page share it: the time now at the left, the time after it at the right, the pomos as a bar, a list below at the left & buttons at the right, the end in the corner. Color says which block is which, so the numbers carry no labels.
- **Separate flows.** A schedule's page changes only that schedule. The Session page keeps what is being put together while other pages are open. Start schedule replaces the session, & asks first in one line when that would end a running session or drop unsaved pomos.
- **Drag to add.** Saved pomos & schedules in the sidebar have no add buttons; they are dragged onto the Session page, the Session item, or a schedule's page. The sidebar shows the newest three of each, & Show more opens a page with all of them, one template for both.
- **The bar is the control.** Click a block to change it, hold a pomo to lift it, move it sideways to reorder, pull it down to delete. The same by keyboard: Alt with the arrow keys, & Delete.
- **Two zones.** The app's own screens (session, schedules, pomos, settings) use warm near-blacks with bone text. The Spotify zone (library, search, player bar) sits on Spotify's canvas color `#121212` with their grays.
- **One selection style**: gray fill, thin bone outline.
- **Two tones**: bone for focus, a pewter blue for recharge. The logo uses the same two. No other color.
- **One loud element**: the numerals. Every length & countdown uses the timer's font, whatever its size.
- System font for everything else, so it feels like a Mac app & ships no extra weight beyond one small display font.

## Layout of the code

```text
crates/dialedin-core/        engine & everything testable (no UI dependencies)
  src/landing.rs             where a block ends (pure)
  src/timeline.rs            pomos -> timeline (pure)
  src/engine.rs              the task that runs a session
  src/spotify/               trait, HTTP client, PKCE, simulator
  src/app.rs                 persistence & the JSON command surface
  tests/session.rs           whole sessions in virtual time
crates/dialedin-devserver/   the core behind HTTP, for browsers & e2e
src-tauri/                   macOS shell: window, menu bar, bell
src/                         Svelte UI
e2e/run.mjs                  end-to-end script
assets/                      icon source & the bell synthesizer
```
