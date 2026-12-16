# dialedin 1.0.0: save point and plan

Saved 2026-12-16, mid-investigation, to stop spending credits. **No product code has changed.** Nothing is running.

Each finding is marked **measured**, **read** (in the code), **sourced** (a research agent found it in the linked page; its double-check never ran) or **open**.

## To resume cheaply

Start a new session on a cheaper model, without multi-agent workflows, and say: "Read /Users/msr/msr/dialedin/implementation_plan.md and build phase 1." Everything needed is in this file.

## Decisions waiting on you

1. **Queue:** replace today's logic with a fitted queue that is worked out again at each click on Next. Recommended.
2. **Standalone:** keep the hidden Spotify app as the player for 1.0.0, and spend one small test on Spotify's own web player. Recommended.

## Question 1: the queue

**Today (read).** A block plays the playlist in Spotify's own shuffle. In the last 60 seconds of a song the engine may queue one better-fitting song (`decide()` in landing.rs). Next plays whatever Spotify has next, whatever its length. If that song runs past the window, it fades and is cut at the target time.

**Stress test (measured, simulated Spotify).** 4 normal playlists, blocks of 5 to 90 minutes, 40 runs each. "Backup queue" is my reading of your idea: prepared 30 seconds after a skip, used at the next one.

| Blocks cut off mid-song | Today | Backup queue made ahead | Fitted again at each click |
| --- | --- | --- | --- |
| 25 to 90 min, with skips | 10% | 68% | 0% |
| 5 to 15 min, with skips | 68% | 39% | 25% |
| Any length, no skips | 13% | 0% | 0% |
| Spotify commands per block, with skips | 8 to 9 | 4 to 6 | 5 to 6 |

- Your idea is right. Only the "prepare it ahead" part fails: the time left keeps changing, so a queue made earlier no longer fits.
- Fitting takes 0.02 ms for 500 songs, so no backup queue, waiting period or skip limit is needed.
- Short blocks still get cut when no song is short enough. Rule: if nothing fits and under about 10% of the block is left, go to the next block; otherwise play the closest song and fade.
- Today always ends inside the window, because it cuts. The fitted version must repeat songs when a playlist is shorter than the block; the test model did not.

**Design.** One pure function replaces the one-song logic. Block start, Next, resume, "+5 min" and a music change all call it, then send one `PUT /me/player/play` with the list of songs (`uris`), shuffle off.

```text
fit(time_left, window, songs):
  up to 200 times: shuffle; add each song that still fits under time_left + late;
                   stop at time_left - early; keep the list that lands closest
```

- In order stays in order. It ends on the best song boundary, or fades.
- Playlists whose songs Spotify will not share: start the playlist, read the 20 songs in Spotify's queue, fit from those. The test with 20 known songs did almost as well.
- A skip made outside the app is corrected at the end of that song.

## Question 2: standalone, media keys, strangers

| Route | Finding | Status |
| --- | --- | --- |
| Hidden Spotify app (today) | Works now | read |
| Spotify's Web Playback SDK inside the app | The official route. The Mac web view has Apple's DRM (FairPlay), not Widevine. Nobody found yet who confirms the SDK plays there | open, needs one real test |
| librespot (unofficial) | Ruled out for a public release. Its README warns that accounts created after about 2024/2025 cannot play at all, on any version, with no known workaround ([issue 1649](https://github.com/librespot-org/librespot/issues/1649)) | sourced |

- **Rules (sourced, [Developer Policy](https://developer.spotify.com/policy)).** Do not "replicate or attempt to replace a core user experience of Spotify" without written permission. Do not mix Spotify audio with other audio, so the bell must ring only after the music stops, as it does now. Alarm features need approval. Call it a focus timer, not a Spotify replacement.
- **Strangers (sourced, Spotify developer docs).** A personal key covers the owner plus five people. Covering everyone needs a registered business, verification and approval. Until then each person makes their own Client ID.
- **No-key start (sourced).** Spotify's Mac app accepts "play track … in context <playlist>" through AppleScript, with no key. That could be the zero-setup first run: paste a playlist link and go. It cannot list or search the library. Needs a test.
- **Media keys (sourced).** macOS sends them to the app that is making the sound. While Spotify makes it, dialedin can only take them with Accessibility permission. If dialedin plays the audio, they come to it normally.

## One-click download

`/Users/msr/msr/dialedin/.github/workflows/release.yml` already builds a .dmg for Apple and Intel Macs (read). Missing:

1. You: join the [Apple Developer Program](https://developer.apple.com/programs/enroll/), 99 USD a year, so macOS opens the app without a warning. Add the certificate and API key as GitHub secrets.
2. Code: pass `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_API_ISSUER`, `APPLE_API_KEY`, `APPLE_API_KEY_PATH` to the build ([Tauri guide](https://v2.tauri.app/distribute/sign/macos/)).
3. Code: give the .dmg a fixed name, so one `releases/latest/download/…` link always gets the newest version, and put that link on a one-button page.
4. Code: automatic updates with the [Tauri updater](https://v2.tauri.app/plugin/updater/).

## Hidden state machines (read; the independent check was stopped)

| What it tracks | Spread over today | Target |
| --- | --- | --- |
| Session life | `Option<Session>`, `status`, `restart_at_ms`, `paused_by_user`, `paused_since_ms`, `wind_from_ms`, `deadline_ms` | One enum: idle, running, done. Pausing music is not a session state |
| How a block ends | `plan`, `pending`, `switch_at_ms`, `cut`, `precision_done`, `seen`, `played` | The fitted list and the position in it |
| Fade and who owns the volume | `fade`, its kind, `status`, volume mirror | One three-step fade for every case |
| Block start failed, retrying | `restart_at_ms` plus `Paused` | A named state |
| Freshness of what we know of Spotify | `playback`, `last_ok_sync_ms`, `queue_stale`, `grace_until_ms`, `backoff_until_ms` | Leave; delete the parts the fitted list no longer needs |
| Shuffle/repeat check | `modes_check_at_ms` | Delete; shuffle is off with a fitted list |
| Connection and sign-in | `conn`, `login`, `auth_error`, demo flag, `notice.code` strings | One enum shared with the UI |
| Time left | Worked out separately in SessionView.svelte, PlayerBar.svelte and tray.rs | One function. This is your Settings timer bug |
| Navigation and picking music | `route`, `trail`, `editor`, `picking` in store.svelte.ts | One union; picking belongs to the page that opened it |
| Schedule builder vs. running | Two screens | One screen, two states |
| Loading flags | Library, Search and Collection, separately | One small helper |

**Likely bugs, not reproduced yet.** Write a failing test for each first.

1. "+5 min" during the final fade leaves the music nearly silent.
2. Changing rest music while paused, then Play, resumes the old playlist.
3. Pausing during the final fade does not pause the timer, unlike elsewhere. Phase 1 removes the difference.
4. Skipping a block during a finish-time fade restores the volume and never fades again.
5. The "picking music" state survives leaving the page.

## Phase 1: your UX list and the timer fixes (no decision needed)

- **Words.** App name `dialedin`. Splits → Pomos. Stack and session → Schedule. A pomo has a Focus Block and a Rest Block.
- **Schedule, one screen.** Keep click-to-add and reorder. While running: very large timer; under it the song and its playlist with a small lock icon; then go to focus/rest, +5 min, end. Next five songs on the left. Click a later bar in the timeline to change its music. Upcoming pomos stay visible below. End time bottom right. Focus white/gray, rest blue. Remove "Coming up", "Locked for this block", "Shuffled, …", "Rest starts around …" and Resume. "Finish at a set time" always starts unchecked.
- **Timer.** Keeps running when music is paused. One shared time-left value everywhere. If music is paused when a block ends, the next block still starts its music (my default).
- **New pomo.** Three presets, changeable by right-click: Manager mode 25/5, Maker mode 45/15, Deep work. Placeholder "New pomo". Optional description, shown under a larger title in place of the automatic playlist line. Buttons "Pick Focus Block music" and "Pick Rest Block music". Explanations move to How it works.
- **Deep work.** No option has strong evidence (research unfinished): 52/17 and 75/33 are one company's usage data, and a 90-minute waking cycle is not established. Provisional: 75/33.
- **Spotify page.** Library and Search merge, search box on top. Load every playlist: today only the first 50 show, with "Show more" at the very bottom (read). Open: whether Spotify lists its own playlists, such as "ambient relaxation", to apps. It does not share their songs.
- **Sidebar.** Name plus focus/rest numbers, centered in their columns.
- **Settings.** Heading "dialedin". Fade slider in 30-second steps, up to 5 min. Fade is three steps of × 0.8 (100, 80, 64, 51), spread over that time.
- **Bell.** Same sound, longer ring: it is generated by make_bell.py, so lengthen the decay there.
- **Menu bar.** Logo and whole minutes rounded down, for example `24m`.
- **Timer font.** Try Fraunces, Instrument Serif and Martian Mono side by side; you pick.

## Files

Core, in `/Users/msr/msr/dialedin/crates/dialedin-core/`:
- Modify `src/engine.rs`, `src/landing.rs`, `src/model.rs`, `src/app.rs`, `tests/session.rs`.
- Modify `src/store.rs`: read the old `splits` key as well as `pomos`, or saved data is lost.

Mac shell:
- Modify `/Users/msr/msr/dialedin/src-tauri/src/tray.rs`.
- Modify `/Users/msr/msr/dialedin/src-tauri/tauri.conf.json`: name only. Changing the identifier would lose saved data and sign-in.
- Modify `/Users/msr/msr/dialedin/assets/make_bell.py`, then regenerate `/Users/msr/msr/dialedin/src-tauri/resources/bell.wav`.

UI, in `/Users/msr/msr/dialedin/src/`:
- Create `components/Schedule.svelte`, `components/PomoEditor.svelte`, `components/Spotify.svelte`.
- Delete `components/SessionView.svelte`, `components/StackBuilder.svelte`, `components/SplitEditor.svelte`, `components/Library.svelte`, `components/Search.svelte`.
- Modify `App.svelte`, `app.css`, `lib/store.svelte.ts`, `lib/time.ts`, `lib/types.ts`, and in `components/`: `Sidebar`, `PlayerBar`, `PickBar`, `SettingsPage`, `HowItWorks`, `Timeline`, `Signature`, `Collection` (all `.svelte`).

Other: modify `/Users/msr/msr/dialedin/package.json` (font), `/Users/msr/msr/dialedin/e2e/run.mjs` and `/Users/msr/msr/dialedin/.github/workflows/release.yml`.

## Order

1. Phase 1: the list above, with a test for each bug.
2. Phase 2: the fitted queue, after decision 1.
3. Phase 3: signed download, one-button page, updates. Needs your Apple account.
4. Phase 4: the Web Playback SDK test, then media keys and first run, after decision 2.

## Plugins

- **Useful here:** pstack `how`, `architect` and `interrogate`; ponytail `ponytail-audit` (stopped before it finished). pstack `statechart` needs Java, which is not installed.
- **Conflict:** superpowers, pstack and ponytail each add their own rules at every session start, and they disagree (superpowers waits for approval, pstack says just do it). Keep one as the default. That also saves credits.

## Requirements

| Tool | Version | Check | Docs |
| --- | --- | --- | --- |
| Rust | 1.92 or later | `rustc --version` | https://rustup.rs |
| Node | 20.19+, 22.12+ or 24+ | `node --version` | https://nodejs.org/en/download |
| Xcode command line tools | any current | `xcode-select -p` | https://developer.apple.com/xcode/resources/ |
| Python (bell only) | 3.x | `python3 --version` | https://www.python.org/downloads/ |

All four at once: `/Users/msr/msr/dialedin/scripts/build.sh --check` (all but Python).

## Checks so far

- In a scratch copy, the 14 whole-session tests pass. 38 of 39 core unit tests pass; the last needs a local port, which this sandbox blocks.
- Not run: the UI, the end-to-end test, anything against real Spotify.
- The stress test is `/private/tmp/claude-501/s/646817266753/scratchpad/lab/crates/dialedin-core/tests/stress.rs`. A restart may delete it.
