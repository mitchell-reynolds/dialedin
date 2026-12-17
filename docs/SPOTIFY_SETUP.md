# Connecting Spotify

dialedin controls Spotify through the official Web API. Spotify requires each personal app to use its own Client ID, so there is a one-time setup. It takes about two minutes & costs nothing.

## What you need

- A **Spotify Premium** account. Spotify only lets Premium accounts control playback, & since Feb 2026 it also requires Premium to own a developer app.
- A device for Spotify to play on: the Spotify app on this Mac (it can stay hidden), or any Spotify Connect device.

## Steps

1. Go to <https://developer.spotify.com/dashboard> & log in with your Spotify account. Accept the developer terms if asked.
2. Choose **Create app**.
   - **App name** & **description**: anything, eg "dialedin".
   - **Redirect URI**: `http://127.0.0.1:8888/callback`
   - **APIs used**: tick **Web API**.
3. Save, open the app's **Settings**, & copy the **Client ID** (32 characters).
4. In dialedin, paste the Client ID & press **Connect to Spotify**.
5. Your browser opens Spotify's permission page. Approve it. The tab says "dialedin is connected" & the app continues on its own.

You never need the Client Secret. dialedin uses the Authorization Code flow with PKCE, which has no secret.

## What dialedin asks permission for

| Scope | Used for |
| --- | --- |
| `user-read-playback-state`, `user-read-currently-playing` | Seeing what is playing & on which device. |
| `user-modify-playback-state` | Play, pause, skip, queue, volume, shuffle, repeat, switching devices. |
| `playlist-read-private`, `playlist-read-collaborative` | Listing your playlists. |
| `user-library-read` | Liked Songs & saved albums. |
| `user-follow-read` | Artists you follow. |

dialedin never modifies your library or playlists.

## Where things are stored

Everything stays on your Mac, in `~/Library/Application Support/io.github.mitchell-reynolds.dialedin/`:

- `dialedin.json`: your pomos & schedules, the session you are putting together, settings, & the Client ID.
- `auth.json`: the access & refresh tokens Spotify issued, readable only by your user account.

**Disconnect** in Settings deletes `auth.json`. To revoke access on Spotify's side as well, remove the app under <https://www.spotify.com/account/apps/>.

## Sharing with someone else

A Spotify app in development mode works for its owner plus up to four more people. In the dashboard, open your app, go to **User Management**, & add their name & Spotify email. They can then use your Client ID. Otherwise they can create their own in two minutes.

## Troubleshooting

| What you see | What to do |
| --- | --- |
| "INVALID_CLIENT: Invalid redirect URI" in the browser | The Redirect URI in the dashboard must be exactly `http://127.0.0.1:8888/callback`. `localhost` is not accepted by Spotify. |
| The browser never opens | Use **Copy the sign-in link** on the connect screen & paste it into a browser on the same Mac. |
| "Spotify Premium is required to control playback" | The account that signed in is not Premium. |
| "No Spotify device is available" | Open Spotify on this Mac or another device. dialedin's **Open Spotify** button starts it in the background. |
| A speaker or speaker group is missing from the device menu | Spotify tells other apps only about the devices it is connected to right now. A Google Cast speaker or speaker group is on the list while Spotify is connected to it & drops off some time after the music stops. Start the music on the speaker from the Spotify app, & it shows up in dialedin's menu within a few seconds. |
| The music is on a speaker & should be on this Mac | Pick **This Mac** in the device menu. It is always there: if the Spotify app is closed, dialedin starts it in the background first, which takes a few seconds. |
| "Spotify is open on this computer but does not show up as a device" | The Spotify app on this Mac is signed out, or signed in to another account than the one dialedin uses. |
| A playlist shows no songs | Spotify shares song lists only for playlists you own. It still plays & still works in a pomo. |
| Port 8888 is busy | dialedin falls back to a free port automatically. Spotify accepts any port on `127.0.0.1` for PKCE sign-ins as long as the path is `/callback`. |
| Everything stops after about an hour | It should not: tokens refresh on their own. If it does, disconnect & connect again, & please open an issue. |
