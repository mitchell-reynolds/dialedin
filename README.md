# DialedIn

**Two playlists. One timer.** DialedIn is a Pomodoro timer for macOS that runs on your Spotify playlists: one soundtrack for focus, another for rest. When the music changes, the block changed. No alarms between blocks.

![DialedIn during a focus block](docs/screenshots/focus.png)

## What it does

- **Splits.** A split is a focus block & a rest block, each with its own playlist, album, artist, or Liked Songs. Save as many as you like: metal 45/15, neoclassical 25/5, whatever fits the work.
- **Stacks.** Line up splits to fill your time, eg three 45/15 splits, then two 25/5. Add more while a stack is running.
- **Song-aware timing.** A block never chops a song at a random second. It ends on a song boundary inside a tolerance window, usually a little over. Skip as many songs as you want; the block still lands in the window.
- **Locked focus.** While a focus block runs you can skip & queue songs, but you cannot switch to other music. Rest music can change any time, & so can anything that has not started yet.
- **A finish time.** Have a call at 17:00? Set it. The remaining blocks rescale so the last one ends exactly then: the music fades out over a couple of minutes, then one soft bell.
- **A small Spotify browser.** Library, search, playlists, albums, artists, a device picker, & transport controls, so the Spotify window can stay hidden.
- **Menu bar countdown.** `● 32m` in focus, `○ 4m` in rest.

| Stack | Rest | Split editor |
| --- | --- | --- |
| ![Stack builder](docs/screenshots/stack.png) | ![Rest block](docs/screenshots/rest.png) | ![Split editor](docs/screenshots/editor.png) |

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

DialedIn lets Spotify play the playlist natively & only decides where to land:

1. If the current song ends inside the window, the block ends with it.
2. If the next song would end inside the window, nothing needs to happen yet.
3. If the next song would overshoot, DialedIn queues a "landing song" from the same playlist whose length puts a boundary inside the window (shuffle mode only; "in order" is never reordered).
4. If nothing fits, eg a 12 minute ambient piece, the block fades out for 5 seconds & cuts at `T`.

Running over is cheap & ending early costs double, so "one more song" usually wins. The decision is re-made every time something changes, which is why skipping never breaks it. The logic is a pure function with its own tests: [`landing.rs`](crates/dialedin-core/src/landing.rs).

## Vocabulary

| Word | Meaning |
| --- | --- |
| **Focus** / **Rest** | The two sides of a split. "Rest" is also what sheet music calls a measured silence. |
| **Split** | One focus block plus one rest block: a pomodoro with a soundtrack. Written like a time signature, 45 over 15. |
| **Stack** | An ordered run of splits. |
| **Session** | A stack while it is running. |

## Rhythms

The split editor offers these starting points. All of them are editable.

| Split | Where it comes from |
| --- | --- |
| 25/5 | The original Pomodoro Technique (Francesco Cirillo). |
| 45/15 | A lesson-length block with a real break. The default. |
| 52/17 | What the most productive 10% of users did in DeskTime's 2014 data. |
| 75/33 | DeskTime's 2025 repeat of that study: longer stretches, much longer breaks. |
| 90/20 | One ultradian cycle (Kleitman's basic rest-activity cycle). |

## Requirements

- macOS 11 or later (Apple silicon or Intel).
- **Spotify Premium.** Spotify only allows playback control for Premium accounts.
- A Spotify device to play on: the Spotify app on the same Mac (it can stay hidden) or any Spotify Connect device.
- Your own Spotify Client ID. It is free & takes about two minutes: see [Connect Spotify](#connect-spotify).

## Install

### Download

Release builds are made by GitHub Actions when a version tag is pushed. If the [Releases page](https://github.com/mitchell-reynolds/dialedin/releases) has a `.dmg`, open it & drag DialedIn to Applications.

The build is not notarized by Apple yet, so macOS blocks the first launch. Open System Settings, go to Privacy & Security, scroll down, & choose **Open Anyway**. If macOS says the app is damaged instead, run `xattr -cr /Applications/DialedIn.app` in Terminal once.

### Build from source

You need [Rust](https://rustup.rs) 1.92 or later, [Node](https://nodejs.org/en/download) 20.19+, 22.12+, or 24+, & the Xcode command line tools (`xcode-select --install`).

```sh
git clone https://github.com/mitchell-reynolds/dialedin.git
cd dialedin
./scripts/build.sh
open target/release/bundle/macos/DialedIn.app
```

The script checks those requirements first & tells you how to fix anything missing, then runs `npm install` & `npm run tauri build`. `./scripts/build.sh --check` only checks. The first build takes a few minutes. Drag `DialedIn.app` to Applications if you want to keep it.

### Try it without an account

On the connect screen, choose **Try it without an account**. DialedIn then runs against a simulated Spotify at 30x speed with no sound, which is enough to click through everything. From a terminal: `DIALEDIN_DEMO=30 npm run tauri dev`.

## Connect Spotify

Spotify caps a personal app's key at five people, so DialedIn cannot ship with one that works for everybody. Each person brings their own; it is free.

1. Open the [Spotify developer dashboard](https://developer.spotify.com/dashboard) & create an app. Any name & description work. Tick **Web API**.
2. Add this Redirect URI exactly: `http://127.0.0.1:8888/callback`
3. Copy the app's **Client ID** into DialedIn & press **Connect to Spotify**. Your browser opens, Spotify asks for permission, & DialedIn picks up from there.

Sign-in uses OAuth with PKCE. There is no client secret, DialedIn never sees your password, & the tokens Spotify issues stay on your Mac. More detail & troubleshooting: [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md).

## How it is built

```text
┌──────────────────── DialedIn.app (Tauri) ─────────────────────┐
│  UI: Svelte + TypeScript                                      │
│        │ one command (`rpc`), one event stream                │
│  src-tauri: window, menu bar, bell              ~250 lines    │
│        │                                                      │
│  dialedin-core (Rust, no UI dependencies)                     │
│    engine    one async task that runs the session             │
│    landing   where a block ends (pure)                        │
│    schedule  stack -> timeline, optional finish time (pure)   │
│    spotify   API trait, HTTP client, PKCE, simulator          │
└────────────────────────────┬──────────────────────────────────┘
                             │ Spotify Web API (HTTPS)
                     Spotify Connect device
                (the Spotify app on this Mac, a phone, a speaker)
```

A few decisions worth knowing about:

- **DialedIn controls Spotify, it does not replace it.** It uses only the official Web API & Spotify Connect. The Web Playback SDK needs DRM support that macOS webviews do not have, & unofficial clients (librespot) sit outside Spotify's terms. The Spotify app plays the audio; DialedIn can launch it hidden.
- **Spotify drives, DialedIn lands.** Each block plays its playlist as a normal Spotify context, so shuffle, repeat, & skipping work from any device or media key. The engine polls gently (every 5 s, plus once right after each predicted song end) & intervenes only at the end of a block.
- **Everything is testable without Spotify.** The engine talks to a trait. A simulated Spotify implements it, with a play queue, shuffle, devices, & a clock that tests can fast-forward. Whole multi-hour stacks run in milliseconds in `cargo test`.
- **The shell is thin.** The UI calls one command & listens to one event stream. The same core runs behind a small HTTP server so the interface can be developed & checked in a browser.

The longer write-up, including what changed in Spotify's API in 2026 & how DialedIn works around it, is in [docs/DESIGN.md](docs/DESIGN.md).

## Development

```sh
npm install

# Desktop app with hot reload
npm run tauri dev

# UI in a browser against the real engine & a simulated Spotify (30x speed)
npm run build && npm run demo        # then open http://127.0.0.1:4747

# Tests
cargo test -p dialedin-core             # engine, landing, schedule, auth, API mapping
./scripts/build.test.sh              # the build script, against fake tools
npm run check                        # Svelte & TypeScript
npm run build && cargo build -p dialedin-devserver && npm run e2e
```

`npm run e2e` drives the real UI in Chrome through a whole session (create a split, build a stack, skip songs, try to break the focus lock, swap rest music, run to the bell) & saves screenshots to `e2e/out`.

## Limits

- Spotify shares a playlist's song list only when you own the playlist. Followed playlists still play & still work for focus or rest; DialedIn just cannot list their songs.
- Volume fades need a device that accepts volume commands. The Spotify desktop app does; some phones & speakers do not, & then blocks end without a fade.
- A Spotify app in development mode allows five users. To share your build with friends, add them under User Management in the dashboard, or have them create their own Client ID.
- Spotify's queue cannot be edited by apps, only appended to. DialedIn works with that: it queues at most one landing song per block, as late as it can.

## Roadmap

- Signed & notarized release builds.
- Global hotkeys for pause & skip.
- Per-split volume, & a gentler fade between blocks.
- Session history: what you focused on & for how long.

## License

MIT. See [LICENSE](LICENSE). DialedIn is not affiliated with Spotify.
