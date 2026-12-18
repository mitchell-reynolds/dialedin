# dialedin

a minimalist [pomodoro timer](https://en.wikipedia.org/wiki/Pomodoro_Technique) playing your favorite focus music & recharging sounds, inspired by [deep work principles](https://en.wikipedia.org/wiki/Cal_Newport#Attention_management)

We believe your pomodoro timer should enhance your ability to get into repeatable flow states. Each transition between Focus & Recharge are subtly cued so you feel ready for what the current moment calls for you. 

Built for builders, entrepreneurs, researchers, and creatives who love music and want to minimize stress & distractions. Throw away your pesky physical alarms that startle and tuck your phone away that's tempting distraction. 

**Instead, get _dialedin_**

<img src="docs/screenshots/sample_for_readme.png" alt="dialedin" width="1000" />

## Download

[Download the latest version](https://github.com/mitchell-reynolds/dialedin/releases/latest/download/dialedin.dmg)

*If blocked by Apple, Settings > Privacy & Security > Security (scroll down) > "dialedin" Open Anyway*

### Requirements 

- macOS 11+
- Spotify Premium & the Spotify macOS app
   - Spotify Client ID, free & a quick one time setup walkthrough in dialedin on creating your own personal Spotify app. No data is ever shared with us.
   - Note, dialedin only controls the Spotify app. It is not a replacement. 
- [Rust](https://rustup.rs) 1.92+, [Node](https://nodejs.org/en/download) 20.19+, 22.12+, or 24+, & the Xcode command line tools (`xcode-select --install`).

## How it works

### **Pomo \= Focus Block \+ Recharge Block**

When each Block has its own distinct sound, you know exactly what to do when the music changes

### **Schedule \= Pomo⁺**

Schedule is a set number of Pomos that will end either when: you complete all your Pomos; or, you specify your ending time

At the very end of your session, the music will gradually fade and an optional bell will ring

### **Timer & Sound**

The Timer keeps going even if you pause your music. You’ll also see a Timer of your current active Block in your menu bar

During your current active Focus Block, you may only ⏮️⏯️⏭️ but the current Sound is locked-in in dialedin. During Recharge Blocks, you may adjust the current or upcoming music

Within each Block, dialedin may reorder the queue so the current Block ends *roughly* on time. Keep in mind the next Block starts playing when its time comes, even if paused. This is intentional to be a gentle reminder to Recharge or to Focus

### **Pomo Presets**

Right-click to change a preset but we recommend sticking with our three
	  
The [Maker Schedule, Manager Schedule](https://www.paulgraham.com/makersschedule.html) is for faster cycle times frequently present in startup or professional environments. Deep Work is our research-backed suggestion for your most demanding tasks

## Build from source

```sh
git clone https://github.com/mitchell-reynolds/dialedin.git
cd dialedin
./scripts/build.sh
open target/release/bundle/macos/dialedin.app
```

### Uninstall 
To uninstall, open Settings in dialedin & choose **Uninstall** which will remove everything locally.
To take back dialedin's access on Spotify's side as well, remove the app at <https://www.spotify.com/account/apps/>.

## Resources intended to be human-read

| Text | File |
| --- | --- |
| How it works dialog box | [docs/How_dialedin_works.md](docs/How_dialedin_works.md) |
| Setting up Spotify, markdown | [docs/SPOTIFY_SETUP.md](docs/SPOTIFY_SETUP.md) |
| Setting up Spotify, screen| [src/components/Connect.svelte](src/components/Connect.svelte) |

### Full write-up
The longer write-up is in [docs/DESIGN.md](docs/DESIGN.md).

### High Level Roadmap & Key Blockers

- Signed & notarized release builds. (Blocker: Requires monetary investment and an uncertain legal landscape)
- History: what you focused on & for how long. (Blocker: Persistent data storage solution on local vs hosted. Hosting is user data and uncertain legal landscape)

## License

MIT. See [LICENSE](LICENSE). 

dialedin is not affiliated with Spotify.
