<h1 align="center">Yapfast for Windows and Linux</h1>

<p align="center">
  <b>A native Discord client in Rust, with more for your microphone, an in-game
  voice overlay and updates that install themselves.</b>
</p>

<p align="center">
  <img src="docs/images/fork/chat.png" alt="Yapfast showing a server's channel, on a fake Discord server">
</p>

> [!IMPORTANT]
> **This is not my client. [Yapfast](https://github.com/yapfast/yapfast) is made
> by [wiredtenshi](https://github.com/wiredtenshi) and the Yapfast
> contributors.** This is an unofficial, changed version of it, for Windows
> and Linux. Nearly all of what you see here is their work: star
> [the original](https://github.com/yapfast/yapfast) and, if you can,
> [sponsor it](https://github.com/sponsors/yapfast). Report problems with this
> version here, not to them.

> [!WARNING]
> Discord's [Terms of Service](https://discord.com/terms) don't allow
> third-party clients or client mods. Using this one can get your account
> limited or banned. See [Before you use it](#before-you-use-it).

Not affiliated with, endorsed by or connected to Discord Inc.

## Contents

- [Install](#install)
- [What this version adds](#what-this-version-adds)
- [What Yapfast itself does](#what-yapfast-itself-does)
- [Memory and speed](#memory-and-speed)
- [Using it](#using-it)
- [What has been tested](#what-has-been-tested)
- [Build it](#build-it)
- [Before you use it](#before-you-use-it)
- [Credits and license](#credits-and-license)

## Install

Get the file for your system from the
**[latest release](https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/latest)**.
After that Yapfast updates itself.

### Windows

For 64-bit Windows 10 or 11 on Intel or AMD.

1. Download `yapfast-VERSION-windows-x64.zip`.
2. Right-click it, choose **Extract All** and keep the files together, in a
   folder that can stay where it is.
3. Open `yapfast.exe` and scan the QR code with Discord on your phone.

The program isn't signed for Windows, so it may say "Windows protected your PC".
**More info**, then **Run anyway** starts it. If Smart App Control is on, it
can block unsigned programs without offering that choice.

If the window stays black, open Command Prompt in the folder and run
`yapfast.exe --renderer software`. To remove Yapfast, quit it from the tray and
delete the folder.

### Linux

For x86-64 with glibc 2.39 or newer, such as Ubuntu 24.04, Fedora 40 or Arch.

```sh
tar xzf yapfast-*-linux-x86_64.tar.gz
cd yapfast-*-linux-x86_64/
./install.sh      # optional: adds Yapfast to your app menu
./yapfast
```

## What this version adds

### Voice

- **Even voices:** quiet and loud friends come out at the same level. A switch
  under Voice processing; only you hear the difference.
- **In-game overlay:** who's in your call and who's speaking, in a corner over
  your game. It takes no clicks and adds nothing to the game. On Windows, use
  borderless: a game in exclusive fullscreen draws over it. On Linux it needs a
  desktop with layer-shell, such as KDE Plasma, Hyprland or Sway (not GNOME).
- **Ten band equalizer** with presets (Flat, Clear voice, Warm, Deep, Less
  boom, Crisp) or your own curve.
- **Compressor** with a limiter behind it, so nothing clips.
- **Stereo width and balance** for a stereo microphone or audio interface.
- **Echo cancellation, automatic gain control and the rumble filter** each have
  their own switch.
- **Low delay** (off by default): a voice between two copies of Yapfast arrived
  after 91 ms instead of 233 ms, measured on one PC through a test server. It
  uses about 27% of one processor core instead of 13% while you talk. It mostly
  shortens the way your voice goes out, so both people should turn it on. Not
  compared with Discord's own app.
- **Late packets** only make the person they come from wait, and that wait
  shrinks again once their connection is calm.
- **VPN on or off:** the next call picks a voice server that suits the new
  connection.

The equalizer, compressor and stereo controls are under **Settings, Voice &
Video, Equalizer and dynamics**. They work on Discord calls.

### Chat

- Text files, such as the `message.txt` Discord makes of a long message, show
  their first lines in the chat, with Show more, Copy and the download.
- `@` keeps searching until a big server answers, finds names with spaces, and
  tags the right one of two people with the same name.

### Screen sharing

- One click in the call panel opens the picker, and another stops the share.
- On Windows, sharing one application uses Windows' own capture, so apps that
  showed black don't.
- On Windows, a share ends when you close the shared window, and starts again if its capture
  stops by itself.

### Window and layout

- On Linux, macOS-style close, minimize and zoom buttons at the top left; on
  Windows, the normal title bar, dark or light with your theme.
- A connection readout in the title bar: gateway, API and voice ping, voice
  packet loss, time connected and reconnects. It only times traffic the client
  sends anyway.
- A voice panel you can drag anywhere and lock; the friend list makes room.
- A resizable call view, with a larger watched stream.
- Restyled settings with coloured icons and grouped cards. `Ctrl+,` opens
  Settings, `Ctrl+F` searches them, `Ctrl+Tab` turns pages.
- One rounded list pane, a centred message box, slim scroll bars in the top
  rail and tabs, and long names that end in "…" instead of running over.
- Smooth sideways wheel scrolling in the top server list.
- Draws on the GPU by default, so scrolling keeps up with fast screens; turn it
  off under Settings, Advanced to use about half the memory.
- A frame rate limit under Settings, Accessibility.

### Under the hood

- **Updates install themselves.** Yapfast looks here for a new version, fetches
  it outside calls and offers a restart. The download must carry this project's
  signature, and a version that doesn't start is taken back. Settings, About
  turns it off.
- A plugin that stops after a fault comes back by itself, up to three times in
  ten minutes.
- Freed memory is given back to the system while the window is open, not only
  when it closes.
- More pictures, stickers and GIFs are fetched and decoded at once.
- A plugin's suggested shortcut stays inside Yapfast's window, instead of being
  taken system-wide from every other app.
- Server settings pages the original doesn't have, AutoMod among them.

## What Yapfast itself does

All of this comes from the original; its
[full README](docs/upstream-readme.md) shows it with animations.

- Servers, channels, DMs, group DMs, threads, forums, polls, search and pins.
- Messages with Markdown, embeds, custom emoji, stickers, GIFs, attachments,
  voice messages, bot buttons and slash commands.
- Voice channels and DM calls, noise suppression (DeepFilterNet or RNNoise),
  push to talk, per-person volume, soundboard, cameras and Go Live.
- Profiles, friends, several accounts, notifications that follow your Discord
  settings, Rich Presence and game detection.
- 21 built-in themes, a theme creator and installable theme packages.
- [Plugins](docs/plugins/README.md) from a git URL, each with a permission list
  you agree to at install.
- No analytics or crash reports, and no server of its own in between.

Not there yet: Discord's Activities.

## Memory and speed

The original's author measured it against Vesktop (Discord's web app in
Electron) on 25 October 2026: **30 MB against 724 MB idle**, and 44 MB against
888 MB in a call. Those are **upstream's numbers, for upstream's build** on
their PC, and are [documented in full](docs/measurements/README.md). This
version has not repeated that comparison, and a busy account uses more: expect a few
hundred megabytes with many servers and animated pictures.

## Using it

**Sign in.** Scan the QR code with Discord's phone app; Yapfast never sees your
password. The login token is kept in your system's keyring and only goes to
Discord. Without a keyring see [sessions](docs/sessions.md).

**Microphone.** Settings, Voice & Video. A good starting point for a headset
microphone: DeepFilterNet on, the Clear voice equalizer preset, compressor at
about 30%. For a microphone you already process (EasyEffects and the like),
turn on Raw microphone under Advanced.

**Themes.** The Hurt themes are separate installs: see
[yapfast-hurt-themes](https://github.com/HighImArtist/yapfast-hurt-themes), and
add one under Settings, Themes, Add from URL.

**Plugins.** Read each one's permissions before installing.

**Updates.** A line at the top of the window offers the restart when a new
version is ready; closing Yapfast installs it too. A copy you built yourself
doesn't update itself.

## What has been tested

Linux: daily use on one PC (Kubuntu 26.04, KDE Plasma on Wayland, NVIDIA).
Windows 11: calls and sharing one application on one real PC, and starting,
settings, plugins, the tray, the title bar and the overlay in a virtual machine.

**Not tested:** Windows 10, HDR screens, cameras on Windows, the overlay over a
real game on Windows, Low delay with a real Windows sound device, and other
Linux desktops.
[Open an issue](https://github.com/HighImArtist/yapfast-for-windows-and-linux/issues)
if something breaks.

## Build it

With Nix, on Linux:

```sh
nix develop path:./nix --command cargo build --release -p yapfast -p yapfast-plugin-host
./target/release/yapfast
```

Without Nix, install the toolchain named in `rust-toolchain.toml` and the
libraries in [docs/building.md](docs/building.md), then:

```sh
cargo build --release -p yapfast -p yapfast-plugin-host
./target/release/yapfast
```

Keep `yapfast-plugins` next to `yapfast` to use plugins. The first build takes
a while and downloads LiveKit's prebuilt libwebrtc. The Windows version is built
on Linux too: see [docs/windows-beta.md](docs/windows-beta.md).

## Before you use it

- **Your account is at risk.** Discord's terms forbid unauthorized software
  that modifies its services, and its guidelines forbid self-bots. Bans for
  just using another client seem rare, but there is no promise and no appeal
  you can count on. Don't use an account you can't afford to lose.
- **No warranty.** It's a changed version of a beta, kept up by one person.

## Credits and license

- **[Yapfast](https://github.com/yapfast/yapfast)** by
  **[wiredtenshi](https://github.com/wiredtenshi)** and contributors: the
  client. This version is based on their 0.5.1, commit
  [`24eb6d3ea`](https://github.com/yapfast/yapfast/commit/24eb6d3ea), and was
  changed in December 2026.
- [iced](https://iced.rs), [LiveKit](https://github.com/livekit/rust-sdks),
  [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet),
  [Twemoji](https://github.com/discord/twemoji) and the other libraries listed
  in [docs/third-party](docs/third-party) and `vendor/`.

[GPL-3.0](LICENSE), as the original.
