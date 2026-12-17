# The Spotify page: what other apps do & what dialedin can do

Research from 17 Dec 2026, after the first test of 1.0.0 on a Mac. **Nothing on this page is built.** It answers three questions:

1. How do other apps let people browse Spotify, & do they use Spotify's web player for it?
2. Can the Spotify page be a copy of the Spotify app, showing music only, for the person signed in?
3. Why are playlists made by Spotify missing, & would a new layout bring them back?

How each fact was checked: **read** means the page itself was read, **listing** means only a search result or summary of it was seen, **reported** means somebody else's test that was not repeated. Nothing here was tried against a real Spotify account.

## Short answers

- **Nobody browses Spotify with the web player.** Spotify's Web Playback SDK has no calls for browsing. It is a player & nothing else: it shows up as a Spotify Connect device & plays what it is told to. Every app that lets you browse, the Spotify look-alikes included, builds its pages from the Web API, which is what dialedin already does.
- **dialedin has no web player today.** The bar at the bottom is a remote control for whatever Spotify device is playing. "No Spotify window" works because dialedin starts the Spotify app hidden, or because a speaker was already playing.
- **A copy of the Spotify app is not possible & not allowed.** Not possible: the parts that make Spotify's home page (Made For You, editorial shelves, recommendations, genres) are not in the API. Not allowed: Spotify's Developer Policy from 7 Jan 2027 forbids apps that "mimic, or replicate" a core Spotify experience or look like a Spotify product. The structure of a music app can be borrowed. The home feed & the look cannot.
- **Search is already music only.** dialedin asks for songs, albums, artists & playlists, never podcasts or audiobooks. What it lacks is the person's own library in the results, a filter per type, a top result, & more than 10 of each.
- **A new layout will not bring Spotify's playlists back.** Spotify leaves them out of the library list & out of search for apps like this one. They can still be played by their link. So the fix is a way to bring one in by its link, plus a shelf to keep it on.

## What makes the sound

| Route | Who uses it | For dialedin |
| --- | --- | --- |
| A Spotify app or speaker, controlled through the Web API | dialedin today, Raycast's & Alfred's Spotify extensions, Home Assistant | Works now. dialedin starts the Mac's Spotify app hidden, & **This Mac** in the device menu moves the music there. |
| Web Playback SDK: the page becomes a Spotify Connect device | The look-alike web clients & small Pomodoro projects below | Not tried. The SDK page lists Safari on macOS as supported (read). Two reports say it plays in the Mac web view (see `implementation_plan.md`). Needs the `streaming` scope, a new sign-in & Premium, & "must not be used in commercial projects without Spotify's prior written approval" (read). |
| Spotify Soloist: Spotify's own player without a window | Music Assistant (listing) | New in 2026. Official, for Apple Silicon Macs among others, & each build stops working after 90 days (read). Each person makes their own key, & it may not be handed out with another app (listing). Could be an optional device that dialedin starts & stops. |
| librespot: an unofficial player library | spotify-player, ncspot | Ruled out already: outside Spotify's terms, & reported not to play for newer accounts. |

With the SDK or Soloist, dialedin would still be the remote control it is now. Only the device that plays would change, so neither changes what the Spotify page can show.

## What other apps do

All of these are **listing** only, except Home Assistant & the SDK reference (read).

| App | Sound | How you browse |
| --- | --- | --- |
| [Raycast Spotify Player](https://www.raycast.com/mattisssa/spotify-player) | Spotify app, Web API | One search box with a type menu (artists, albums, songs, playlists). "Your Library" has the same menu. |
| [Alfred Spotify Mini Player](https://alfred-spotify-mini-player.com/known-issues/) | Spotify app, Web API | Keeps a copy of your library on the Mac & searches that first. Says Daily Mix & Discover Weekly "are not supported". |
| [Home Assistant](https://www.home-assistant.io/integrations/spotify) | Any Connect device | A media browser for the library. "The Spotify API cannot initiate playback to a device not already known to the Spotify API." |
| [spotify-react-web-client](https://github.com/francoborrelli/spotify-react-web-client) | Web Playback SDK | A Spotify look-alike: library at the left, search, album & artist pages, device menu. A hobby project; whether it survived the 2026 API changes is not known. |
| [FocusLab](https://github.com/MatiasPF1/FocusLab), [FocusSpace](https://github.com/EntangledQuantum/focusspace), [FocusFlow](https://github.com/tom-toupence/FocusFlow) | Web Playback SDK | Pomodoro timers with Spotify inside: your playlists, a search box, a small player. All tiny & recent. |
| [Pomoverse](https://github.com/hal4h/pomodoro-site) | Spotify's embed | You paste a playlist link. No library, no search. |
| [spotify-player](https://github.com/aome510/spotify-player), [ncspot](https://github.com/hrkfdn/ncspot) | librespot | Terminal apps: library in panes (playlists, albums, artists), one search. |
| DJ apps (rekordbox, Serato, djay) | Partner deal | Your playlists & the catalog, through an agreement with Spotify, not the public API. |

What they share:

- A library list with a filter per type (playlists, albums, artists), the person's own things first.
- One search box, then a filter or tabs per type.
- A home page built from what the person played lately & saved, because Spotify's own shelves cannot be fetched.
- A page per playlist, album & artist with a cover, the songs & a play button.
- A player bar at the bottom with a device menu.

dialedin has all of these except the home page & the search filter. None of them shows Spotify's home feed, & Alfred's says outright that Spotify's own playlists are not supported.

## What the API gives a personal app in Dec 2026

Spotify renamed Development Mode to the **Personal tier** on 8 Dec 2026 (read).

- **There** (read): the person's playlists, saved albums, followed artists, Liked Songs, top artists & songs, recently played, search, playlist & album & artist pages, the queue, every player call.
- **Search** (read): types `album`, `artist`, `playlist`, `track`, `show`, `episode`, `audiobook`; at most 10 per type & request, more through `offset`; new in December, `best_match=true` adds one top result across the types.
- **Recently played** (read): `GET /me/player/recently-played`, with the playlist, album or artist each song was played from. Needs the scope `user-read-recently-played`, which dialedin does not ask for yet, so everyone signs in once more.
- **Readable again since December** (read): the songs of playlists owned by other people. "Accessible user-owned playlists can be read without ownership or collaboration."
- **Gone since Nov 2024 & Feb 2026** (read): featured playlists, categories & genres, new releases, recommendations, related artists, an artist's top songs, "Algorithmic and Spotify-owned editorial playlists".

There is no call for Spotify's home page at any tier.

## Playlists made by Spotify

Two kinds: made for one person (Discover Weekly, Daily Mix, Release Radar, daylist) & editorial ones that Spotify's staff keeps.

| Question | Answer | Checked |
| --- | --- | --- |
| Are they in the library list (`GET /me/playlists`)? | No, also when followed | reported, Dec 2024 & July 2026 |
| Does search find them? | No | reported, July 2026 |
| Can their songs be read? | No: "Playlists owned by Spotify return `404` for their items, and Get Playlist returns only their details." | read |
| Name & cover? | The docs say Get Playlist gives them. A June 2026 report got 404 there too. Spotify's oEmbed address gives title & cover without sign-in. | read, reported, & oEmbed fetched once for an editorial playlist |
| Can they be played? | Yes, by link, with the same call dialedin uses for every playlist | reported (Nov 2025 & June 2026), not tried here |
| Do they work in a pomo? | They should, the way other playlists with hidden songs do: the block starts the playlist & reads Spotify's queue | not tried |

So the missing piece is finding them, & the app has to be told once:

1. **Paste a link.** In Spotify: Share, Copy link to playlist. Pasted into dialedin's search box, the link opens that playlist's page with Play & Use. A Discover Weekly or a Daily Mix should keep its link from week to week, so once is enough (not checked).
2. **Keep it.** A shelf "Made by Spotify" on the Spotify page, saved on the Mac, holds the ones brought in.
3. **Catch what is playing.** When the music that plays comes from a playlist that is not in the library, offer to keep it. With the recently played scope the same works for what was played earlier, on any device. Whether Spotify names its own playlists there has not been checked.

A copy is the other way: in Spotify, add all songs of the playlist to a new playlist of your own. That one shows up everywhere, & stops changing.

## The rules

From the [Developer Policy](https://developer.spotify.com/policy) "effective as of 7 January, 2027" (read):

- III.11: "Do not build products or services that mimic, or replicate or attempt to replace a core user experience of Spotify or its group companies without our prior written permission. Your product or service must add independent value or functionality that improves users' interactions with Spotify."
- VI.4: "Your SDA must be visually distinguishable from the Spotify Service. You must not adopt an overall look-and-feel, color scheme, typography, layout, or interface design that would cause a reasonable user to believe the SDA is a Spotify product or service."
- II.4: cover art & names "must be accompanied by a link back" to the album or playlist on Spotify.

My reading, not legal advice: a focus timer with a music picker adds something of its own & is fine. A page that rebuilds Spotify's home & navigation one to one is what III.11 describes. dialedin's Spotify pages already sit on Spotify's own background color & use its pill buttons (`docs/DESIGN.md`, "Two zones"); that deserves a second look before January, & more so if the page grows. The pages also have no "Open in Spotify" link yet.

## A layout that fits

Borrow the structure, keep dialedin's look, put the person's own music first.

```text
 [ Search your library & Spotify, or paste a Spotify link      ]
 (All) (Playlists) (Albums) (Artists) (Songs)

 Jump back in           what you used in pomos & played lately
 [ ][ ][ ][ ][ ][ ]

 Made by Spotify        brought in by link, or caught while playing
 [ ][ ][ ]  + Paste a link

 Your library           (Playlists) (Albums) (Artists)
 [Liked Songs][ ][ ][ ][ ][ ] ...
```

While searching: a top result, then "In your library", then Playlists, Albums, Artists & Songs from Spotify, each with Show more. The filter above narrows it to one type.

| Piece | From | New sign-in |
| --- | --- | --- |
| Paste a link | The link itself, Get Playlist, oEmbed for name & cover when that fails | No |
| Made by Spotify shelf | Saved in `dialedin.json` | No |
| Search filter, top result, Show more | `GET /search` with `best_match` & `offset` | No |
| In your library | The shelves the page already loads, filtered as you type | No |
| Jump back in | Music used in pomos & played from dialedin | No |
| Jump back in, from other devices too | `GET /me/player/recently-played` | Yes |

## Suggested order

1. **Paste a link & the Made by Spotify shelf.** It answers the one thing that is missing outright. Small: `Spotify.svelte`, `Collection.svelte`, two calls in `app.rs`, one request in `spotify/http.rs`, a list in `store.rs`, a Spotify-made playlist in the simulator.
2. **Search:** filter per type, top result, library matches first, Show more. Small to medium, all in `Spotify.svelte` & the search call.
3. **Jump back in**, first from dialedin's own history, later with recently played.
4. **Out-of-date texts:** the playlist page & `docs/SPOTIFY_SETUP.md` say Spotify shares song lists "only for playlists you own". Since December that is true for Spotify's own playlists, not for other people's. Add "Open in Spotify" links.
5. **A player inside the app** is a separate question: one test of the Web Playback SDK on a Mac, as written in `implementation_plan.md`, or Soloist as an optional device.

Step 1 depends on one thing nobody here has tried: playing a Spotify-made playlist by its link from a personal app. Try that first, with any such link, before building the rest.

## Not checked

- Playing a Spotify-made playlist by link, & running a block on one.
- Whether Get Playlist answers for Spotify's playlists (the docs say yes, one report says 404).
- Whether "what is playing" & recently played name Spotify's own playlists.
- Whether `/me/playlists` & search still leave them out in Dec 2026 (all reports are older).
- Whether any of the example apps still work.
- Whether a timer with a bell counts as "alarm functionality" (policy III.1), & whether friends each making a Client ID fits the one-ID rule.

## Sources

- Spotify, read: [Developer Policy](https://developer.spotify.com/policy), [December 2026 changes](https://developer.spotify.com/personal/documentation/web-api/references/changes/december-2026), [February 2026 changes](https://developer.spotify.com/documentation/web-api/references/changes/february-2026), [November 2024 changes](https://developer.spotify.com/blog/2024-11-27-changes-to-the-web-api), [Playlists](https://developer.spotify.com/personal/documentation/web-api/concepts/playlists), [Search](https://developer.spotify.com/personal/documentation/web-api/reference/search), [Recently played](https://developer.spotify.com/personal/documentation/web-api/reference/get-recently-played), [Web Playback SDK](https://developer.spotify.com/personal/documentation/web-playback-sdk) & its [reference](https://developer.spotify.com/personal/documentation/web-playback-sdk/reference), [Soloist](https://developer.spotify.com/personal/documentation/soloist/concepts/overview), [design guidelines](https://developer.spotify.com/documentation/design).
- Spotify, listing: [Personal tier announcement](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers), [Soloist setup](https://developer.spotify.com/personal/documentation/soloist/tutorials/getting-started), [oEmbed](https://developer.spotify.com/personal/documentation/embeds/reference/oembed).
- Reports on Spotify's playlists: [missing from the library list](https://community.spotify.com/t5/Spotify-for-Developers/API-for-downloading-user-playlists-returns-incomplete-list/td-p/6620723), [playable by link](https://community.spotify.com/forum/en/discussion/5186504/how-can-i-get-access-to-made-for-you-playlist-by-web-api), [404 on Get Playlist](https://github.com/fondberg/spotcast/pull/611), [a write-up](https://soullessmusic.com/articles/scan-your-spotify-and-why-discover-weekly-is-off-limits).
- Devices: [Spotify staff, 2018](https://github.com/spotify/web-api/issues/834): "the Web API does not return these devices", of Google Cast speakers nobody is playing on.
