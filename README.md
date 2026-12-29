# EncoreCast

**English** · [繁體中文](docs/i18n/README.zh-TW.md) · [简体中文](docs/i18n/README.zh-CN.md) · [日本語](docs/i18n/README.ja.md) · [한국어](docs/i18n/README.ko.md) · [Deutsch](docs/i18n/README.de.md) · [Français](docs/i18n/README.fr.md) · [Español](docs/i18n/README.es.md) · [Português (Brasil)](docs/i18n/README.pt-BR.md) · [Italiano](docs/i18n/README.it.md)

**Give your old network speaker an encore.** EncoreCast plays whatever your Windows PC is playing on a DLNA speaker, over Wi-Fi.

> In development (0.3.0), tested on one speaker model so far. The panel, command-line messages and linked guides are currently in Traditional Chinese only. The commands are still named `tingbo`, the project's earlier name.

## Why use it

- **Speaker not showing up?** Add it by IP address.
- **Connected but silent?** It tries several stream formats and reports success only when the speaker's playback clock is really moving.
- **No idea what is wrong?** `tingbo doctor` checks each step and suggests a fix. It never changes your settings.
- **Connection dropped?** It reconnects by itself, and steps aside when you play something else on the speaker.

## What you need

- Windows 10 or 11, on the same network as the speaker
- A speaker that supports DLNA (UPnP MediaRenderer)
- [swyh-rs](https://github.com/dheijl/swyh-rs), which captures and streams the sound
- A Windows audio output set to 44.1 kHz; other sample rates do not work yet

## Install

There is no installer yet. To build from source you need Git, [Rust](https://rustup.rs) 1.90 or later and the Microsoft C++ Build Tools.

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\Tingbo-Tray.exe target\release\
```

Keep `Tingbo-Tray.exe` and `tingbo.exe` in the same folder. Open `Tingbo-Tray.exe` for the taskbar panel, or use the command line below.

## Use

Replace the example address and output name with your own:

```powershell
cd target\release
.\tingbo devices
.\tingbo add 192.0.2.10
.\tingbo sources
.\tingbo start --source "Realtek Digital Output" --volume 15
.\tingbo doctor
.\tingbo stop
```

- If `devices` finds your speaker, you can skip `add`.
- `sources` lists the Windows outputs you can capture. Pick one with nothing plugged into it, then set your player to use it, so the sound comes only from the speaker.
- Expect a delay of a few seconds. It suits music, not video or games.

## More features

- **Taskbar panel:** cover art, Spotify playback controls, volume, sleep timer and shortcuts. [Panel guide](docs/panel.md)
- **iPhone and Siri:** control it from a web page or a shortcut. Off by default. [Siri guide](docs/siri.md)
- **Scenes:** arrive home, morning, bedtime and leaving, with daily schedules. [Scenes guide](docs/scenes.md)
- **Play on two outputs:** use a monitor or headphones together with the speaker. Automatic alignment is experimental.

## For AI agents

Add `--json` to any command to get a single JSON object, and run `tingbo schema` for every command and error code. EncoreCast is also an MCP server over stdio:

```json
{
  "mcpServers": {
    "encorecast": {
      "command": "C:\\path\\to\\tingbo.exe",
      "args": ["mcp"]
    }
  }
}
```

The full contract is in [AGENTS.md](AGENTS.md).

## Compatibility

| Speaker | Status |
|---|---|
| Harman Kardon Onyx (2013) | Plays (16-bit / 44.1 kHz LPCM). One 60-minute run had no interruptions; on another day with poor Wi-Fi there were repeated dropouts. Recovery after a power cut is untested. |
| Everything else | Not tested |

Have another speaker? Please open an issue with the model and what happened. Remove IP addresses and serial numbers first.

## Good to know

- The PC must be on and awake.
- A larger buffer usually reduces dropouts: `tingbo buffer 5`. Starting and pausing then take longer.
- Phone control uses unencrypted HTTP and its address works like a password. Use it only on a home network you trust, and never open its port to the internet.

## License

[MIT](LICENSE). See also [third-party notices](THIRD_PARTY_NOTICES.md). EncoreCast is an independent project, not affiliated with Harman Kardon, Spotify, Apple or Microsoft.
