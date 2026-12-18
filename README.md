# dialedin

**Two playlists. One timer.** dialedin is a minimalist pomodoro timer for macOS that plays your Spotify music: one sound for focus, another to recharge. When the music changes, the block changed. No alarms between blocks.

![A Focus Block in dialedin](docs/screenshots/focus.png)

## Download

[Download dialedin.dmg](https://github.com/mitchell-reynolds/dialedin/releases/latest/download/dialedin.dmg), open it & drag dialedin to Applications. That link is always the newest build. GitHub Actions makes it from `main`.

The build is not notarized by Apple, so macOS blocks the first launch. Open System Settings, go to Privacy & Security, scroll down, & choose **Open Anyway**. If macOS says the app is damaged instead, run `xattr -cr /Applications/dialedin.app` in Terminal once.

You need:

- macOS 11 or later, on Apple silicon or Intel.
- Spotify Premium. Spotify only lets Premium accounts control playback.
- Something for Spotify to play on: the Spotify app on the same Mac, which can stay hidden, or any Spotify Connect device.
- Your own Spotify Client ID. It is free & takes about two minutes.

To uninstall, open Settings in dialedin & choose **Uninstall**. It removes your pomos, schedules, settings & Spotify sign-in from the Mac & moves the app to the Trash. Dragging the app to the Trash yourself leaves those files behind. To take back dialedin's access on Spotify's side as well, remove the app at <https://www.spotify.com/account/apps/>.

## Set up Spotify

![The first screen, Connect Spotify](docs/screenshots/connect.png)

Spotify asks every personal app to use its own key, so there is a one-time setup. The first screen walks you through it. The full text is in [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md): the steps, what dialedin asks permission for, where it keeps things, & what to do when something goes wrong.

No account at hand? **Try it without an account** runs dialedin against a simulated Spotify at 30x speed with no sound, which is enough to click through everything.

## How it works

![The How it works dialog](docs/screenshots/how-it-works.png)

dialedin explains itself in the **How it works** dialog. It opens on the first run, & from the sidebar after that. Its words are [docs/How_dialedin_works.md](docs/How_dialedin_works.md), shown as they are written there.

## A tour

### Pomos

A pomo is a Focus Block & a Recharge Block, written like a time signature: 45 over 15.

![The New pomo page](docs/screenshots/new-pomo.png)

- Start from a preset, or set the minutes yourself. The presets are Manager mode 25/5, Maker mode 45/15 & Deep Work 90/25. Right-click one to change it.
- Give each block its music: a playlist, an album, an artist or Liked Songs, shuffled or in order. A Recharge Block can also be silent.
- Save up to 10 pomos. The sidebar shows the newest three, & **Show more** lists them all.

### Music

| Choosing focus music | Music by its link | The device menu |
| --- | --- | --- |
| ![Choosing focus music from your playlists](docs/screenshots/music.png) | ![The Links tab](docs/screenshots/links.png) | ![The device menu](docs/screenshots/devices.png) |

- The Spotify page has your playlists, albums & artists, & a search box.
- Playlists made by Spotify do not show up in what Spotify shares with other apps. To use one, or anything else that is missing, copy its link in Spotify (Share, then Copy link) & paste it under **Links**. A link can be a playlist, an album or an artist.
- The device menu moves the music to another speaker. **This Mac** is always on it: when the Spotify app is closed, dialedin opens it in the background. When Spotify is already open, dialedin leaves its window alone & just plays.

### Schedules

A schedule is a row of pomos, eg one for Mondays.

| New schedule | Add a pomo | Drag a pomo in |
| --- | --- | --- |
| ![An empty new schedule](docs/screenshots/new-schedule.png) | ![The plus at the end of the bar lists the saved pomos](docs/screenshots/add-a-pomo.png) | ![A pomo dragged in from the sidebar](docs/screenshots/drag-a-pomo.png) |

1. **New schedule** opens an empty one, listed under Schedules in the sidebar.
2. Add pomos with the plus at the right end of the bar, or drag them in from the sidebar. Drag a pomo sideways to move it, or down to delete it.
3. **Save schedule** asks for a name. Once saved, the schedule is listed under that name.

| Name it | A saved schedule |
| --- | --- |
| ![Save schedule asks for a name](docs/screenshots/name-the-schedule.png) | ![A saved schedule with Edit, End at a set time & Start schedule](docs/screenshots/saved-schedule.png) |
| **Edit** | **End at a set time** |
| ![A schedule being edited, with Cancel, Save & Delete](docs/screenshots/edit-a-schedule.png) | ![A schedule with an ending time](docs/screenshots/ending-time.png) |

- A saved schedule stays as it is until you press **Edit**. Save, Cancel & Delete show up while you edit.
- **Start schedule** makes it the session.
- Tick **End at a set time** when the session has to be over at a time of day. The blocks then stretch or shrink, by up to half, to end at that time. When the time is too far off for that, the page says when the pomos end instead. Without an ending time, the session ends when its pomos do.
- Save up to 10 schedules. When you change a pomo, every schedule that uses it changes too.

### The session

The Session page shows what runs now. The large number is the time left in this block, & the smaller one is the length of the next block. White is focus, blue is recharge. The bar is the whole session, one pomo after another, & **Up next** lists the blocks that follow with the time each one starts.

| Go to the next block | Five minutes more, or less |
| --- | --- |
| ![Hovering the second number offers Go to next Recharge](docs/screenshots/go-to-next.png) | ![A right-click on the first number offers +5min & -5min](docs/screenshots/five-minutes.png) |
| **A Recharge Block** | **Session complete** |
| ![A Recharge Block](docs/screenshots/recharge.png) | ![The summary of a finished session](docs/screenshots/done.png) |

- Click the second number to go to the next block.
- Right-click the first number for **+5min** or **-5min**.
- The plus at the end of the bar adds a pomo. So does dragging one in from the sidebar.
- During a Recharge Block, drag the pomos that follow sideways to move them or down to delete them, & click a block to change its music.
- During a Focus Block you can play, pause & skip songs, & add pomos. Nothing else changes: the music of every block is locked in, & the pomos that follow cannot be moved, changed or deleted until the Recharge Block starts.
- When the session is over, the music fades out & one soft bell rings. Blocks inside a session never ring.

| No session | The smallest window |
| --- | --- |
| ![With no session both numbers are zeros](docs/screenshots/no-session.png) | ![The session in a window of 640 by 440](docs/screenshots/small-window.png) |

- With no session, both numbers are zeros. Click the box, or drag a pomo onto it, to start a schedule.
- The window goes down to 640 by 440.
- The menu bar shows the whole minutes left in the block, eg `24m`, with a menu to pause, skip a song or quit.

### Settings

![Settings](docs/screenshots/settings.png)

How a session ends (the fade, the bell, whether the music stops), the Spotify sign-in, & Uninstall.

## How a block ends

A block never chops a song at a random second. Each block has a target end `T` & a window around it:

```text
             early                    late
  ------------[==========T=====================]---------->
           T - early                        T + late

  early = 5% of the block, at most 2:30
  late  = 10% of the block, at least 0:45, at most 5:00
```

So a 45 minute block ends between 42:45 & 49:30, & a 25 minute block between 23:45 & 27:30.

Spotify plays the music & dialedin only decides where to land:

1. It looks at the song that is playing & the next five.
2. If a song ends inside the window, the block ends with it.
3. If none does & the block plays shuffled, the songs after the next one are put in another order so that one does. The next song is never touched: whoever presses Next hears the song they were shown. A block that plays in order is never reordered.
4. If nothing fits, eg a 12 minute ambient piece, the block fades out & cuts at `T`.

Running over is cheap & ending early costs double, so "one more song" usually wins. The decision is made again every time something changes, which is why skipping never breaks it. The logic is a pure function with its own tests: [`landing.rs`](crates/dialedin-core/src/landing.rs).

## Build from source

You need [Rust](https://rustup.rs) 1.92 or later, [Node](https://nodejs.org/en/download) 20.19+, 22.12+, or 24+, & the Xcode command line tools (`xcode-select --install`).

```sh
git clone https://github.com/mitchell-reynolds/dialedin.git
cd dialedin
./scripts/build.sh
open target/release/bundle/macos/dialedin.app
```

The script checks those requirements first & tells you how to fix anything missing, then runs `npm install` & `npm run tauri build`. `./scripts/build.sh --check` only checks. The first build takes a few minutes.

## How it is built

```text
┌──────────────────── dialedin.app (Tauri) ─────────────────────┐
│  UI: Svelte + TypeScript                                      │
│        │ one command (`rpc`), one event stream                │
│  src-tauri: window, menu bar, bell, uninstall   ~270 lines    │
│        │                                                      │
│  dialedin-core (Rust, no UI dependencies)                     │
│    app       the commands the UI calls                        │
│    engine    one async task that runs the session             │
│    landing   where a block ends (pure)                        │
│    timeline  pomos -> blocks, optional ending time (pure)     │
│    spotify   API trait, HTTP client, PKCE, links, simulator   │
│    store     what is saved on this Mac                        │
└────────────────────────────┬──────────────────────────────────┘
                             │ Spotify Web API (HTTPS)
                     Spotify Connect device
                (the Spotify app on this Mac, a phone, a speaker)
```

A few decisions worth knowing about:

- **dialedin controls Spotify, it does not replace it.** It uses only the official Web API & Spotify Connect. The Web Playback SDK needs DRM support that macOS webviews do not have, & unofficial clients (librespot) sit outside Spotify's terms. The Spotify app plays the audio, & dialedin can launch it hidden.
- **Spotify drives, dialedin lands.** Each block plays its music as Spotify would, so shuffle, repeat & skipping work from any device or media key. The engine polls gently (every 5 s, plus once right after each predicted song end) & steps in only near the end of a block.
- **Everything is testable without Spotify.** The engine talks to a trait. A simulated Spotify implements it, with a play queue, shuffle, devices, & a clock that tests can fast-forward. Whole multi-hour sessions run in milliseconds in `cargo test`.
- **The shell is thin.** The UI calls one command & listens to one event stream. The same core runs behind a small HTTP server so the interface can be developed & checked in a browser.

The longer write-up is in [docs/DESIGN.md](docs/DESIGN.md).

## Development

```sh
npm install

# Desktop app with hot reload
npm run tauri dev

# The same, against a simulated Spotify at 30x speed
DIALEDIN_DEMO=30 npm run tauri dev

# UI in a browser against the real engine & a simulated Spotify (30x speed)
npm run build && npm run demo        # then open http://127.0.0.1:4747

# Tests
cargo test -p dialedin-core          # engine, landing, schedules, auth, API mapping
./scripts/build.test.sh              # the build script, against fake tools
npm run check                        # Svelte & TypeScript
npm run build && cargo build -p dialedin-devserver && npm run e2e && npm run e2e:devices
```

`npm run e2e` drives the real UI in Chrome through a whole session (make pomos, save & start schedules, drag them into order, skip songs, try to break the focus lock, swap recharge sounds, run to the bell) & saves a picture of every screen to `e2e/out`. The pictures in this README were taken that way, with `DIALEDIN_E2E_SCALE=2` & the messages at the bottom of the window hidden.

The version number is written in one place, `[workspace.package]` in [`Cargo.toml`](Cargo.toml). Settings, the About window & the packaged app read it from there. Every push to `main` builds `dialedin.dmg` & publishes it as the newest release.

### The words people read

| Text | File |
| --- | --- |
| The How it works dialog | [docs/How_dialedin_works.md](docs/How_dialedin_works.md). The dialog shows this file word for word, & `npm run e2e` checks that. |
| Setting up Spotify, the guide | [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md) |
| Setting up Spotify, the steps on the first screen | [src/components/Connect.svelte](src/components/Connect.svelte) |

## Limits

- Spotify shares a playlist's song list only when you own the playlist. Other playlists still play & still work for focus or recharge. dialedin just cannot list their songs.
- Volume fades need a device that accepts volume commands. The Spotify desktop app does. Some phones & speakers do not, & then blocks end without a fade.
- Spotify limits how many people can use one Client ID. See "Sharing with someone else" in [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md).

## Roadmap

- Signed & notarized release builds.
- Global hotkeys for pause & skip.
- Per-pomo volume, & a gentler fade between blocks.
- History: what you focused on & for how long.

## License

MIT. See [LICENSE](LICENSE). dialedin is not affiliated with Spotify.
