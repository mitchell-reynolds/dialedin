# dialedin 1.0.0: save points and plan

## Save point 2026-12-18, later: the Web API again, links kept, new Session and Schedule pages

**The save point under this one (Spotify by AppleScript) is superseded.** The engine is the Web API engine of `45ce18e` again: sign-in with a Client ID, the library, the queue, devices. Kept from the AppleScript work: music added by a pasted link (`spotify/link.rs`, the Links tab on the Spotify page), Silence for a Recharge Block, the 200 ms pause before the bell, the demo's own `demo.json`.

**Built**, in one pull request on `claude/stoic-lovelace-pfpi2o`

- How it works is `docs/How_dialedin_works.md`, shown word for word (`src/lib/markdown.ts`, `HowItWorks.svelte`). `CLAUDE.md` says the file is never edited; `npm run e2e` checks the dialog against it.
- Session page: with no session, two zeros and one box that leads to a new schedule. Running: a click on the second number goes to the next block, a right-click on the timer offers +5min and -5min, a plus at the end of the bar adds a pomo. No buttons for those any more.
- Schedules: a new one is made on its own page (`SchedulePage.svelte`, listed under Schedules as "New schedule") and named when it is saved. A saved one is frozen until Edit. Each schedule has its own optional ending time (`Schedule.ends_at`); a session has one only when its schedule does.
- Engine: during a Focus Block pomos can be added, not moved or removed, and no music changes. With an ending time the last block is no longer padded: when the time is out of reach the pomos keep their length and the session ends early (`timeline::scale_for`). `Extend` takes minutes off as well as adding them. An open Spotify app is left as it is when a session starts (`launch_spotify_app` asks `pgrep` first).
- Download: `.github/workflows/release.yml` builds the .dmg on every push to `main` and publishes it under a fixed name, so `releases/latest/download/dialedin.dmg` is always the newest. Still ad hoc signed, not notarized.
- Uninstall: a button in Settings (`crates/dialedin-core/src/uninstall.rs`, `src-tauri/src/uninstall.rs`) removes what dialedin saved under `~/Library` for both identifiers it has had, moves the app to the Trash and quits.
- The window can be 640 by 440. The two numbers scale with it.

**Checked, on Linux only**

`cargo fmt --check`, `cargo clippy -D warnings` (core, dev server and the Tauri shell), `cargo test -p dialedin-core`, `npm run check`, `npm run build`, `npm run e2e`, `npm run e2e:devices`.

**Nothing ran on a Mac. To try there**

- The .dmg from the pull request's Release run: first launch (Open Anyway), sign-in, a session on the real Spotify.
- Starting a session with Spotify already open: it must stay where it is, behind.
- Uninstall: the folders under `~/Library` are gone afterwards, the app is in the Trash, and the next install starts at the Connect screen.
- A pasted link to one of Spotify's own playlists: it plays, and its name shows.

## Save point 2026-12-18: Spotify by AppleScript (handoff, docs still open)

Asked for after the first Mac test of 1.0.0: control the Spotify app by AppleScript and `spotify:` links in place of the Web API; a 200 ms pause before the last bell; a Silence choice for the Recharge Block; the pointer over the Redirect URI box; schedules that were saved over one another.

**Built**

- Core: sign-in, the Web API client, the library, the queue and devices are gone (`spotify/auth.rs`, `spotify/http.rs`, `lineup.rs` deleted). New: `spotify/script.rs` (runs `osascript`), `spotify/link.rs` (reads pasted links, asks Spotify's oEmbed for the name and cover), a smaller `spotify/sim.rs`.
- Engine: without a queue a block ends with a song when one ends inside the window, otherwise at its time with a 5 s fade. The last block ends on time with the fade, the pause, 200 ms of real time (`BELL_GAP_MS`), then the bell.
- Silence: `Source::silence()`, for Recharge Blocks only. The block start pauses Spotify.
- Store: version 3. Music added by link is kept in `music`. An old `auth.json` is deleted at launch. The demo keeps its pomos and schedules in `demo.json`, apart from the real ones.
- Shell: `src-tauri/Info.plist` (`NSAppleEventsUsageDescription`), `src-tauri/Entitlements.plist` (`com.apple.security.automation.apple-events`), `bundle.macOS.entitlements` in `tauri.conf.json`.
- UI: no Connect screen. A Music page where a Spotify link is pasted. A Silence button next to the recharge sounds button in the pomo editor, and in the bar shown while choosing recharge sounds. "Up next" (the blocks that follow) where the queue was. Settings: Open Spotify, the Automation permission, the demo.
- Schedules: on the Session page the name decides. A new name saves a new schedule ("Save schedule"). The name of a saved schedule updates that one ("Update schedule"). The session no longer carries a schedule's id, which is what made every save land on the same schedule.
- The pointer: the screen in the photo is gone with the Client ID. The `.selectable` rule that put a text cursor on a button is deleted.
- `dialedin-devserver --offline` for the end-to-end run: no link is opened, no name is asked for.

**Checked, on Linux only**

`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test -p dialedin-core` (50 unit tests, 34 session tests), `npm run check`, `npm run build`, `npm run e2e` (rewritten; `e2e/devices.mjs` and its CI step removed).

**Not done**

1. `README.md` still tells about the Client ID setup and links `docs/SPOTIFY_SETUP.md`, which is deleted. Rewrite it.
2. `docs/DESIGN.md` still describes the Web API engine. `docs/SPOTIFY_PAGE.md` needs a line saying it is about the Web API time.
3. `docs/screenshots/connect.png` and `library.png` show screens that no longer exist. New ones: `DIALEDIN_E2E_SCALE=2 npm run e2e`, then pick from `e2e/out`.
4. See the end of this save point's commit for whether `cargo check` of `src-tauri` ran.

**Nothing ran on a Mac. To try there**

- The AppleScript texts in `spotify/script.rs` were written from memory of Spotify's dictionary: `play track "<playlist or artist uri>"`, `play track X in context Y` followed by `next track`, `duration` in milliseconds, shuffle set before the play.
- Liked Songs plays as `spotify:collection:tracks`. Not known to work.
- The Automation prompt on first use, the error when it is refused, and the System Settings link.
- The app is signed ad hoc, so macOS may ask for the permission again after each new build.
- `open -g -j -b com.spotify.client` starting Spotify hidden.
- Names and covers from `open.spotify.com/oembed`, for a playlist, an album and an artist.

**Known limits of this approach**

- Spotify does not tell what comes next, so there is no queue and nothing is reordered. A block ends with a song only when one happens to end inside the window.
- A play request that Spotify ignores exactly at a song's end cannot be noticed.
- Without Premium, ads play inside blocks.

## Save point 2026-12-17, devices and the Spotify page

On branch `claude/inspiring-planck-42hab9`, in one pull request, on top of Session and Schedules. Nothing is running.

### What you tested, and what it was

- The bar at the bottom is not Spotify's web player. It is a remote control: Spotify itself plays, on the Mac (dialedin starts its app hidden) or on a speaker. There is no Web Playback SDK in the code.
- Why the Mac was missing from the list: Spotify only lists devices it has a live session with. The music was on the Google Home group, so nothing had started the Spotify app on the Mac, and a closed app is not a device.

### Built

- **This Mac is always in the device menu.** With its Spotify app closed, one click starts the app in the background, waits until Spotify lists it (25 s at most) and moves the music there. dialedin knows which device is this Mac by the computer's name. If Spotify lists it under another name, it is the one computer that shows up after the app was started.
- **A move is checked.** Spotify sometimes accepts a move and does nothing, mostly for a device that woke up a moment ago. The engine looks where the music is, asks once more after 5 s, and says so in one line if it still has not moved.
- **The device you pick stays picked.** While the music is not on it, the next thing that plays is started there. Moving the music from Spotify itself ends that. A picked device that will not play gets one try.
- **The list stays fresh.** It is read again every 3 s while the menu is open.
- **What cannot be built:** finding or waking a speaker that Spotify does not list. The menu says how to get one listed: start the music on it from the Spotify app.

### Checked

- Pass: `cargo fmt`, `cargo clippy -D warnings`, `cargo test -p dialedin-core` (58 unit tests, 43 session tests, 14 of them on devices), `npm run check`, `npm run build`, `npm run e2e`, the new `npm run e2e:devices` (also in CI now), `cargo check` of the Mac shell on Linux.
- Each new rule was broken on purpose once, to see its test fail: 14 of 14 did.
- **Not run: anything on a Mac or against real Spotify.** The commands that find and start the Spotify app (`pgrep`, `open`, `scutil`) only run on a Mac.

### To try on the Mac

1. Music on the Google Home group, Spotify quit on the Mac. Open the device menu and click This Mac. Expected: "Starting Spotify", then the music is on the Mac within some seconds, and no Spotify window comes to the front.
2. The same with Spotify open on the Mac. Expected: the row shows the Mac's name and moves at once.
3. From the Mac back to the group while the group is in the list.
4. With the menu open, start music on a speaker from the phone. Expected: the speaker shows up within a few seconds.

### Research: the Spotify page

In [docs/SPOTIFY_PAGE.md](docs/SPOTIFY_PAGE.md). Nothing of it is built. In short:

- Nobody browses Spotify through the web player. It only makes sound; every app builds its pages from the Web API, as dialedin does.
- A copy of the Spotify app is not possible (the home feed is not in the API) and not allowed from 7 Jan 2027 (the policy forbids look-alikes). Borrow the structure, keep dialedin's look.
- Search is music only already. Missing: your own library in the results, a filter per type, a top result, more than 10.
- Spotify's own playlists are left out of the library list and search by Spotify. A new layout does not bring them back. They are reported to play by link, so: paste a link, keep it on a shelf.

### Decisions waiting on you

1. Which steps of "Suggested order" in the research file to build. Recommended first: paste a link, and the Made by Spotify shelf.
2. Before that, one test on the Mac: does a Spotify-made playlist play when started by its link from dialedin's key? Everything in step 1 rests on it.

### Found on the way

- The old e2e drag failure was not the pointer moving. In `PomoBar.svelte`, the 160 ms hold timer picks the pomo up a second time when a fast drag has already picked it up, and that resets the drag. By hand it shows when you flick a pomo and then hold still. The test hides it with one more pointer move. A one-line fix; suggested as its own task.

## Save point 2026-12-17, Session and Schedules

On branch `claude/wonderful-edison-zk9l8x`, in one pull request. Nothing is running.

### Built

- **Day is now Schedule.** The sidebar has Session and Spotify at the top, then Schedules and Pomos. Each folds away and shows its newest 3; Show more opens a page with all of them. Both list pages are one component (`Shelf.svelte`), and every list row is one (`Row.svelte`). In the core, `day.rs` is `timeline.rs`, `DayPlan` is `SessionPlan`, and the calls are `schedules.*` and `draft.*`. Files saved with `days` and `day` still load.
- **Two flows, one page.** The Session page and a schedule's page are one builder (`Builder.svelte`): the two figures, the pomo bar, the newest 3 schedules and pomos to add, the name, and the start button in the corner. A schedule's page saves its changes as they happen and changes nothing else. Start schedule copies the schedule into the session. The Session page keeps what is being put together while other pages are open, and on disk.
- **Starting over a session.** When a session runs, or the Session page has pomos that were never saved, Start schedule asks in place: "This replaces your current session." with Cancel and Start new session.
- **Drag and drop.** Sidebar rows have no plus buttons now. Drag a pomo or a schedule from the sidebar, or from a list on a page, onto the Session page, the Session item in the sidebar, or a schedule's page: its pomos go at the end. Pointer events, not HTML drag and drop, so the Mac web view behaves the same.
- **Running session.** The second figure reads `25:00`. Both figures are 10 to 15% smaller. The queue shows the next 5 songs, sized to fit the smallest window.
- **How it works** says "Schedule = Pomo⁺" and has a Session part. README pictures are new.
- **The e2e drag failure** (item 1 of the save point below): a screenshot taken mid-drag moved the pointer in headless Chrome, so the pomo was let go somewhere else. The test now moves back before letting go.
- **A race:** a change on the Session page made while "Save schedule" was on its way was thrown away when the answer came back. Fixed.

### Checked

- Pass: `cargo fmt`, `cargo clippy -D warnings`, `cargo test -p dialedin-core` (51 unit tests, 29 session tests), `npm run check`, `npm run build`, `npm run e2e` (rewritten for sessions, schedules, the list pages, dragging from the sidebar, the confirm, `MM:00` and the 5-song queue).
- Not run: `cargo check` of the Mac shell (no GTK in this container; only two comments changed there), anything against real Spotify.

### Choices made while building (say so if you want them otherwise)

- The plus next to Schedules opens the Session page, where schedules are put together. It does not make an empty schedule.
- A schedule's page has no Save button: it saves as you go. On the Session page, Save schedule updates the schedule it was started from or last saved as; otherwise it makes a new one.
- Start schedule asks only when something would be lost: a running session, or Session page pomos that were never saved.
- The lists on the Session page show the 3 newest and open in place with Show all.
- On the list pages every row has Add to session, and schedules also have Start schedule.

### Still to do

1. On the Mac: drag from the sidebar in the app window, and check the smaller figures at your usual window size.
2. Items 2 to 6 of the save point below.

## Save point 2026-12-17

Stopped to save usage. The work is on branch `claude/determined-franklin-j1nmkl`, in one pull request. Nothing is running.

**To resume cheaply:** "Read implementation_plan.md and continue with 'Still to do' in the 2026-12-17 save point."

### Built

- **Queue (question 1), as you decided.** A block plays its playlist in Spotify as before. The engine keeps two lists: Spotify's upcoming songs, and the same songs in the order dialedin wants (`crates/dialedin-core/src/lineup.rs`). The app shows 5. The next song is never moved. Songs 2 to 5 change places only when the 5 in view would run across the end window (`fit()` in `crates/dialedin-core/src/landing.rs`). A song too long to finish in the block goes to the back, unless it is the next one. Spotify gets the new order when the current song ends, or with the click when Next is pressed in the app. A skip from a media key is corrected when that song ends. "In order" blocks are never rearranged.
- **Safety net.** Spotify's desktop app was reported to accept a list of songs and then play nothing (about September to November 2026). If that happens, the engine restarts the playlist at the song that was due and stops rearranging for the rest of the day.
- **Bug 2.** Music chosen for the running block plays right then, paused or not.
- **Engine state machines.** One `Stage` (idle, running, done), one `Ending` (open, at a song end, cut), one `Music` (started, start on play, retry), and enums for notice codes and block states. Gone: `plan`, `pending`, `switch_at_ms`, `cut`, `precision_done`, `seen`, `played`, `deadline_ms`, `last_uri`.

### Checked

- Pass: `cargo fmt`, `cargo clippy -D warnings`, `cargo test -p dialedin-core` (50 unit tests, 29 whole-day tests on the simulated Spotify), `npm run check`, `npm run build`, `cargo check` of the Mac shell on Linux.
- **Fails: `npm run e2e`**, at "dragging reorders a day, and dragging down deletes". It fails the same way on the commit before this work (`2a0edc0`) in the cloud container. The browser steps after it have therefore not run against the new engine.
- **Not run: anything against real Spotify.** Handing Spotify a list of songs is the part to watch on your Mac.

### Still to do

1. Find out why the drag step of the e2e test fails (test or page), then let the rest run.
2. Try a day on the Mac. Watch: the queue shows 5 songs and the first always plays next; near the end of a block songs 2 to 5 may change places; when Spotify gets a new order, the song that is playing ends about 0.7 s early; the shuffle button stays on.
3. State machines left:
   - Sign-in: `conn`, `login` and `auth_error` in `crates/dialedin-core/src/app.rs` into one enum (disconnected with the error, restoring a saved sign-in, signing in with the url, connected with user and demo), sent to the UI as `status.connection`. Touches `Connect.svelte`, `App.svelte`, `Sidebar.svelte`, `SettingsPage.svelte`, `store.svelte.ts`, `src-tauri/src/main.rs` and the tests in `app.rs`.
   - Pages: `route`, `trail`, `editor` and `picking` in `src/lib/store.svelte.ts` into one union, so picking music belongs to the page that opened it.
   - One loading helper (loading, ready, failed) for `Spotify.svelte` and `Collection.svelte`.
4. One-click download, as you decided, without the Apple Developer Program: in `.github/workflows/release.yml` copy the built .dmg to the fixed name `dialedin.dmg` before the release is created; link `https://github.com/mitchell-reynolds/dialedin/releases/latest/download/dialedin.dmg` from the README; remove "Signed & notarized release builds" from the roadmap. The link works once the first `v*` tag is pushed.
5. Docs: `docs/DESIGN.md` still describes the one-song landing and says the Web Playback SDK is "Not possible". `README.md`, Limits, still says "it queues at most one landing song per block".
6. Web Playback SDK: one real test on a Mac (see research).

### Choices made while building (say so if you want them otherwise)

- The end window stays hard. The earlier idea "if nothing fits and under about 10% is left, go to the next block" is not built.
- Rearranging the 5 in view wins over an exact landing that needs a song from further down the playlist.
- After Next in the app, every song behind the one that starts may change places, also the one that was second.
- When a list runs out (20 songs; only after several "+5 min" or many skips), the playlist takes over again at the song shown as next.
- Spotify's Crossfade and Automix overlap the ends of songs. dialedin times its changes to the end of a song, so they should be off. Not written in the README yet.

### Research results (no need to repeat)

- **Spotify's own playlists** (editorial and algorithmic): left out of `GET /me/playlists` and `null` in search (reported); their songs cannot be read (404, in the docs); playing one by its link is reported to work; name and cover come from `https://open.spotify.com/oembed?url=...` without sign-in (checked live).
- **Queue endpoint:** at most 20 songs, songs queued by hand first, no field that tells them apart.
- **`play` with a list of songs:** no documented maximum (errors near 750 to 850). With shuffle on, the first song can be random unless `offset: {position: 0}` is sent.
- **Names and limits:** Development Mode is now "Personal tier": the owner plus five people, owner needs Premium. Since February 2026: search returns 10 at most, `/tracks` became `/items`.
- **Web Playback SDK in the Mac web view:** two third parties report that it plays, through Apple's FairPlay (a `wry` 0.57 test on macOS 15.7, September 2026; a Go app on macOS 26.5, November 2026). Nobody has documented it inside a Tauri bundle, and it was not tried here: no Mac was attached. Risk: WebKit bug 310577, the next song stalls while the window is hidden; fixed upstream in March 2026. The test: allow `https://sdk.scdn.co` in the CSP, set `backgroundThrottling: "disabled"`, add the `streaming` scope (needs a new sign-in), load the SDK, play to its device. Pass: sound past 30 s, and a second song with the window hidden.
- **Policy** (read through a fetch service): the SDK is not for commercial use without written approval, and Premium only. Rules that touch dialedin with or without the SDK: no alarm functionality without approval (the bell), no mixing of Spotify audio with other audio, do not replace a core Spotify experience, one Client ID per app (friends each making their own is against the letter of the terms), show cover art and a link back.
- **Spotify's website inside dialedin** as the Spotify page: does not work. It has no way to talk to the page around it, and Spotify's user guidelines forbid framing.
- **macOS without notarization:** the first open says "Apple could not verify". Then System Settings, Privacy & Security, Open Anyway, once. Control-click Open stopped working in macOS Sequoia. `xattr -r -d com.apple.quarantine /Applications/dialedin.app` clears it too. Downloading needs nothing special; the 99 USD a year only removes that warning.

### The two bugs you asked about

- **Bug 4.** With a set ending time, the last fade can begin during a block that is not the last one. Pressing "Go to recharge" then brought the volume back and it never faded again, so the day ended at full volume. Phase 1 fixed it (test `skipping_a_block_during_a_finish_time_fade_fades_again`).
- **Bug 5.** After "Pick Focus Block music" in the pomo editor, leaving for another page and coming back to Spotify still showed the "Choosing" bar, so Use changed a pomo you were no longer editing. Phase 1 fixed it (e2e step "leaving the Spotify pages ends picking").

## Save point 2026-12-16 (earlier; the one above wins where they differ)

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
