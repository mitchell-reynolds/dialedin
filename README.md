# dialedin

**Two playlists. One timer.** dialedin is a minimalist pomodoro timer for macOS that plays your Spotify music: one sound for focus, another to recharge. When the music changes, the block changed. No alarms between blocks.

![dialedin during a Focus Block](docs/screenshots/focus.png)

## What it does

- **Pomos.** A pomo is a Focus Block & a Recharge Block, each with its own playlist, album, artist, or Liked Songs. Save up to 10: metal 45/15, neoclassical 25/5, whatever fits the work.
- **Schedules.** A schedule is a saved row of pomos, eg one for Mondays. Save up to 10. Each has its own page: change it there, & nothing else changes until you press Start schedule. When you change a pomo, every schedule that uses it changes too.
- **Sessions.** The session is what runs now: a schedule you started, or pomos you put together on the Session page, which keeps them while you look at other pages. Drag pomos into order, or drag one down to delete it, also while the session runs. Drag a pomo or a schedule from the sidebar onto the session to add it.
- **Song-aware timing.** A block never chops a song at a random second. It ends on a song boundary inside a tolerance window, usually a little over. Skip as many songs as you want; the block still lands in the window.
- **Locked focus.** During a Focus Block you can play, pause & skip, but the music of every block is locked in. During a Recharge Block you can change the music of that block & all later ones.
- **An ending time.** Have a call at 17:00? Set it. The remaining blocks rescale so the last one ends exactly then: the music fades out over a couple of minutes, then one soft bell.
- **A small Spotify browser.** Library, search, playlists, albums, artists, a device picker, & transport controls, so the Spotify window can stay hidden.
- **Menu bar timer.** The whole minutes left in the block, eg `24m`.

| Setting up a session | Recharge Block | New pomo |
| --- | --- | --- |
| ![Setting up a session](docs/screenshots/session.png) | ![Recharge Block](docs/screenshots/recharge.png) | ![New Pomo page](docs/screenshots/pomo.png) |

## How a block ends

Each block has a target end `T` & a window around it:

```text
             early                    late
  ------------[==========T=====================]---------->
           T - early                        T + late

  early = 5% of the block, at most 2:30
  late  = 10% of the block, at least 0:45, at most 5:00
```

So a 45 minute block ends between 42:45 & 49:30, & a 25 minute block between 23:45 & 27:30.

dialedin lets Spotify play the playlist natively & only decides where to land:

1. If the current song ends inside the window, the block ends with it.
2. If the next song would end inside the window, nothing needs to happen yet.
3. If the next song would overshoot, dialedin queues a "landing song" from the same playlist whose length puts a boundary inside the window (shuffle mode only; "in order" is never reordered).
4. If nothing fits, eg a 12 minute ambient piece, the block fades out for 5 seconds & cuts at `T`.

Running over is cheap & ending early costs double, so "one more song" usually wins. The decision is re-made every time something changes, which is why skipping never breaks it. The logic is a pure function with its own tests: [`landing.rs`](crates/dialedin-core/src/landing.rs).

## Vocabulary

| Word | Meaning |
| --- | --- |
| **Pomo** | A Focus Block plus a Recharge Block. Written like a time signature, 45 over 15. |
| **Focus music** / **Recharge sounds** | What each of the two blocks plays. |
| **Schedule** | A saved row of pomos. Starting it makes it the session. |
| **Session** | The pomos that run now, or are being put together on the Session page. It ends when they are done, or at the time you set. |

## Presets

The New Pomo page starts from these. Right-click one to change it.

| Preset | Minutes | For |
| --- | --- | --- |
| Manager mode | 25/5 | Short turns, as in the original Pomodoro Technique (Francesco Cirillo). |
| Maker mode | 45/15 | A lesson-length block with a real break. The default. |
| Deep Work | 90/25 | Your most demanding tasks. |

## Requirements

- macOS 11 or later (Apple silicon or Intel).
- **Spotify Premium.** Spotify only allows playback control for Premium accounts.
- A Spotify device to play on: the Spotify app on the same Mac (it can stay hidden) or any Spotify Connect device.
- Your own Spotify Client ID. It is free & takes about two minutes: see [Connect Spotify](#connect-spotify).

## Install

### Download

Release builds are made by GitHub Actions when a version tag is pushed. If the [Releases page](https://github.com/mitchell-reynolds/dialedin/releases) has a `.dmg`, open it & drag dialedin to Applications.

The build is not notarized by Apple yet, so macOS blocks the first launch. Open System Settings, go to Privacy & Security, scroll down, & choose **Open Anyway**. If macOS says the app is damaged instead, run `xattr -cr /Applications/dialedin.app` in Terminal once.

### Build from source

You need [Rust](https://rustup.rs) 1.92 or later, [Node](https://nodejs.org/en/download) 20.19+, 22.12+, or 24+, & the Xcode command line tools (`xcode-select --install`).

```sh
git clone https://github.com/mitchell-reynolds/dialedin.git
cd dialedin
./scripts/build.sh
open target/release/bundle/macos/dialedin.app
```

The script checks those requirements first & tells you how to fix anything missing, then runs `npm install` & `npm run tauri build`. `./scripts/build.sh --check` only checks. The first build takes a few minutes. Drag `dialedin.app` to Applications if you want to keep it.

### Try it without an account

On the connect screen, choose **Try it without an account**. dialedin then runs against a simulated Spotify at 30x speed with no sound, which is enough to click through everything. From a terminal: `DIALEDIN_DEMO=30 npm run tauri dev`.

## Connect Spotify

Spotify caps a personal app's key at five people, so dialedin cannot ship with one that works for everybody. Each person brings their own; it is free.

1. Open the [Spotify developer dashboard](https://developer.spotify.com/dashboard) & create an app. Any name & description work. Tick **Web API**.
2. Add this Redirect URI exactly: `http://127.0.0.1:8888/callback`
3. Copy the app's **Client ID** into dialedin & press **Connect to Spotify**. Your browser opens, Spotify asks for permission, & dialedin picks up from there.

Sign-in uses OAuth with PKCE. There is no client secret, dialedin never sees your password, & the tokens Spotify issues stay on your Mac. More detail & troubleshooting: [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md).

## How it is built

```text
┌──────────────────── dialedin.app (Tauri) ─────────────────────┐
│  UI: Svelte + TypeScript                                      │
│        │ one command (`rpc`), one event stream                │
│  src-tauri: window, menu bar, bell              ~250 lines    │
│        │                                                      │
│  dialedin-core (Rust, no UI dependencies)                     │
│    engine    one async task that runs the session             │
│    landing   where a block ends (pure)                        │
│    timeline  pomos -> blocks, optional ending time (pure)     │
│    spotify   API trait, HTTP client, PKCE, simulator          │
└────────────────────────────┬──────────────────────────────────┘
                             │ Spotify Web API (HTTPS)
                     Spotify Connect device
                (the Spotify app on this Mac, a phone, a speaker)
```

A few decisions worth knowing about:

- **dialedin controls Spotify, it does not replace it.** It uses only the official Web API & Spotify Connect. The Web Playback SDK needs DRM support that macOS webviews do not have, & unofficial clients (librespot) sit outside Spotify's terms. The Spotify app plays the audio; dialedin can launch it hidden.
- **Spotify drives, dialedin lands.** Each block plays its playlist as a normal Spotify context, so shuffle, repeat, & skipping work from any device or media key. The engine polls gently (every 5 s, plus once right after each predicted song end) & intervenes only at the end of a block.
- **Everything is testable without Spotify.** The engine talks to a trait. A simulated Spotify implements it, with a play queue, shuffle, devices, & a clock that tests can fast-forward. Whole multi-hour sessions run in milliseconds in `cargo test`.
- **The shell is thin.** The UI calls one command & listens to one event stream. The same core runs behind a small HTTP server so the interface can be developed & checked in a browser.

The longer write-up, including what changed in Spotify's API in 2026 & how dialedin works around it, is in [docs/DESIGN.md](docs/DESIGN.md).

## Development

```sh
npm install

# Desktop app with hot reload
npm run tauri dev

# UI in a browser against the real engine & a simulated Spotify (30x speed)
npm run build && npm run demo        # then open http://127.0.0.1:4747

# Tests
cargo test -p dialedin-core             # engine, landing, schedules, auth, API mapping
./scripts/build.test.sh              # the build script, against fake tools
npm run check                        # Svelte & TypeScript
npm run build && cargo build -p dialedin-devserver && npm run e2e
```

`npm run e2e` drives the real UI in Chrome through a whole session (make pomos, save & start schedules, drag them into order & onto the session, skip songs, try to break the focus lock, swap recharge sounds, run to the bell) & saves screenshots to `e2e/out`.

The version number is written in one place, `[workspace.package]` in [`Cargo.toml`](Cargo.toml). Settings, the About window & the packaged app read it from there.

## Limits

- Spotify shares a playlist's song list only when you own the playlist. Followed playlists still play & still work for focus or recharge; dialedin just cannot list their songs.
- Volume fades need a device that accepts volume commands. The Spotify desktop app does; some phones & speakers do not, & then blocks end without a fade.
- A Spotify app in development mode allows five users. To share your build with friends, add them under User Management in the dashboard, or have them create their own Client ID.
- Spotify's queue cannot be edited by apps, only appended to. dialedin works with that: it queues at most one landing song per block, as late as it can.

## Roadmap

- Signed & notarized release builds.
- Global hotkeys for pause & skip.
- Per-pomo volume, & a gentler fade between blocks.
- History: what you focused on & for how long.

## License

MIT. See [LICENSE](LICENSE). dialedin is not affiliated with Spotify.
