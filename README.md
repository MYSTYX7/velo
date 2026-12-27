<p align="center">
  <img src="assets/velo-logo-256.png" width="120" alt="Velo logo: a white speech bubble with a V, on a green tile">
</p>

<h1 align="center">Velo</h1>

<p align="center">
  <b>WhatsApp for your desktop, built with Rust and GPUI.</b><br>
  An unofficial native client for Windows, Linux and Apple Silicon Macs.<br>
  <a href="https://ruchin-audichya.github.io/velo/">Download page</a> · <a href="#install">Install</a> · <a href="#whats-coming-in-velo-18">What’s new</a> · <a href="#everything-velo-does">Features</a> · <a href="docs/benchmarks.md">Benchmarks</a> · <a href="docs/building.md">Build from source</a> · <a href="CONTRIBUTING.md">Contribute</a> · <a href="https://discord.gg/BaYD2g4WCP">Discord</a>
</p>

<p align="center">
  <a href="https://github.com/Ruchin-Audichya/velo/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Ruchin-Audichya/velo?label=release&color=25D366"></a>
  <a href="https://github.com/Ruchin-Audichya/velo/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Ruchin-Audichya/velo/total?color=7C5CFF"></a>
  <img alt="Windows, Linux and macOS" src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-3B82F6">
  <img alt="Written in Rust" src="https://img.shields.io/badge/made%20with-Rust-DEA584">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-0EA5E9"></a>
  <a href="https://github.com/Ruchin-Audichya/velo/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/Ruchin-Audichya/velo?style=flat&color=F59E0B"></a>
  <a href="https://discord.gg/BaYD2g4WCP"><img alt="Join the Velo Discord" src="https://img.shields.io/badge/Discord-join%20the%20chat-5865F2?logo=discord&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/Velo-Setup-1.7.2-x64.exe"><b>⬇ Windows</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/velo_1.7.2_amd64.deb"><b>⬇ Ubuntu / Debian</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/velo-1.7.2-1.x86_64.rpm"><b>⬇ Fedora</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/Velo-1.7.2-macos-arm64.dmg"><b>⬇ Mac (Apple Silicon)</b></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Ruchin-Audichya/velo/releases/latest">All downloads</a>
  <br><sub>Free and open source · Windows 10 &amp; 11 · Ubuntu 22.04+, Debian 12+, Fedora · macOS 12+ on Apple Silicon</sub>
</p>

---

## What's coming in Velo 1.8

The downloads above are for [1.7.2](https://github.com/Ruchin-Audichya/velo/releases/tag/v1.7.2), the latest published version. To try 1.8 before release, [build from source](docs/building.md).

- **Catch up in a group.** Click a quoted reply to highlight the original message. See who reacted, who voted in a poll and who read your message. Group ticks turn blue when everyone has read it.
- **Read more comfortably.** Photos arrive in albums, a short string of emoji gets room of its own, and the sender’s picture stays in sight as you scroll. In a narrow window the chat list fills the available space.
- **Write or dictate.** Double-click beside a message to reply. Voice typing turns speech into an editable draft on your computer. The first use downloads a model of about 560 MB.
- **Browse Status at your own pace.** Open someone’s updates and use ← or ↑ to go back and → or ↓ to advance. The counter shows where you are. Holding an arrow won’t run through the rest.
- **Find a sticker again.** Open Recent in the sticker picker, or star a sticker in a chat to put it in Favourites. These shelves use media already loaded from your chats.
- **Make Velo yours.** Choose a doodle wallpaper, try a translucent window, or follow the system accent colour on Windows and macOS. Settings switches are easier to see when turned off.

Thanks to [@wachi35676](https://github.com/wachi35676) for the care that went into group conversations, polls and the details of the chat layout. [@ok-rupesh](https://github.com/ok-rupesh) made replying a double-click away and added media download controls. Thanks also to [@yugdabgar21](https://github.com/yugdabgar21) for making update progress visible and adding multi-chat forwarding. You can review up to five destinations before sending.

[Full changelog](CHANGELOG.md) · [Contribute to Velo](#contribute-to-velo-)

![Velo showing a group conversation, mentions and reactions](assets/readme/velo-18-group.png)

<details>
<summary>Open the sticker picker</summary>

![Sticker tabs, search, Recent and Favourites in Velo](assets/readme/velo-18-stickers.png)

</details>

Both screenshots show Velo’s Windows GPUI preview with synthetic conversations.

## Highlights

<table>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/labs.svg" width="36" align="left" alt="">

**Velo Labs, one click from the sidebar**<br>
A searchable dashboard of experiments you switch on yourself: **hide online**, **freeze last seen**, no blue ticks (or only once you reply), no "typing…", **read messages and view statuses others deleted**, Focus mode with exceptions, hidden chats behind a PIN, unlimited pins and more.

</td>
<td width="50%" valign="top">

<img src="assets/readme/theme.svg" width="36" align="left" alt="">

**29 themes and a command palette**<br>
A live-preview gallery with Velo Original, AMOLED Black, Dracula, Catppuccin, Nord, Gruvbox, Rosé Pine, GitHub, Solarized and more, every one checked for readable contrast. **Ctrl+Shift+P** jumps to any chat, setting, theme or mode.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/mic.svg" width="36" align="left" alt="">

**Voice notes, rebuilt**<br>
Recording and playback now find a microphone and speakers that work. Add a **voice effect** (Robot, Deep, Chipmunk, Echo and more) and listen at up to **2.5×**, remembered.

</td>
<td valign="top">

<img src="assets/readme/schedule.svg" width="36" align="left" alt="">

**Get more done**<br>
**Recurring** scheduled messages, **quick replies** (`/busy` + space), **Remind me** on any message, a **media hub** across every chat, and forwards that land instantly.

</td>
</tr>
</table>

Plus **हिन्दी**, a native **Mac app** for Apple Silicon, and phone numbers in contact info. The full list is in the [changelog](CHANGELOG.md).

> **Velo Labs is experimental.** Its switches change how Velo behaves on WhatsApp's network and may stop working at any time. They only affect Velo, not your phone, and every one is off until you turn it on.

## Performance

Velo draws the window with GPUI and keeps the linked session in a separate background process. Closing the window leaves the service running for notifications and calls.

In a Windows stress test with 10,000 failed link previews, bounding the cache reduced the median private memory allocated during the test from **1,588 KiB to 108 KiB**. In a separate synthetic group chat the window stayed around **97 MiB** of private memory across the sticker and Status changes. A linked account, media playback and the background service will use additional memory.

[Read the measurements, workload definitions and limitations](docs/benchmarks.md). No comparable measurements of WhatsApp Desktop or Web are available for this release.

## Everything Velo does

<table>
<tr>
<td width="50%" valign="top">

<img src="assets/readme/chat.svg" width="36" align="left" alt="">

**All your conversations**<br>
Chats, groups, communities (organised like WhatsApp, with Announcements under each), channels and Status, synced from your phone. Reply, react, edit, forward, and delete for you or for everyone.

</td>
<td width="50%" valign="top">

<img src="assets/readme/attach.svg" width="36" align="left" alt="">

**A full attach menu**<br>
Document, Photos & videos, Camera, Audio, Contact, Poll and New sticker, in WhatsApp's own colours. Drag files in or paste from the clipboard too.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/photo.svg" width="36" align="left" alt="">

**Edit photos before sending**<br>
Rotate, crop to Square, 4:5 or 16:9, add a caption, and send in **Standard or HD**. Attach a GIF or looping video, or make a sticker from an image.

</td>
<td valign="top">

<img src="assets/readme/schedule.svg" width="36" align="left" alt="">

**Scheduled messages**<br>
Write now and pick *In 1 hour*, *Tonight*, *Tomorrow* or any time. Velo sends it on schedule, even with the window closed, and shows what's waiting in each chat.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/poll.svg" width="36" align="left" alt="">

**Polls and contact cards**<br>
Ask a question with up to 12 options, single or multiple choice, and vote on polls you receive. Share any contact as a card the other person can message or save.

</td>
<td valign="top">

<img src="assets/readme/sticker.svg" width="36" align="left" alt="">

**Sticker Hub**<br>
60 original stickers built in (Hinglish, English and memes), plus your own: add packs from `.wastickers` or `.zip` files, pictures, or a link. Search stickers by mood or emoji. The GIF tab reuses GIFs from loaded conversations. There is no external GIF search.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/call.svg" width="36" align="left" alt="">

**Voice and video calls**<br>
Switch your microphone or speaker during a call and choose a camera preset in Settings → Audio & video. Calls are in beta. The HD preset requests a camera mode. The picture the other person sees also depends on device and network conditions.

</td>
<td valign="top">

<img src="assets/readme/search.svg" width="36" align="left" alt="">

**Search everything**<br>
Search across every chat at once (Ctrl+K), search inside one chat, and **find any file by name** across all your conversations, even ones you haven't opened.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/download.svg" width="36" align="left" alt="">

**Media done right**<br>
Preview photos and videos **before** downloading them, save to Downloads in one click, or *Save as…* anywhere. Old cached files clear themselves.

</td>
<td valign="top">

<img src="assets/readme/volume.svg" width="36" align="left" alt="">

**Never miss a message**<br>
Native notifications with the Velo logo (click one to open the chat), an unread badge on the taskbar, a tray icon, start at sign-in, and Message info showing who read what.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/theme.svg" width="36" align="left" alt="">

**Make it yours**<br>
29 themes with live previews, your own accent colour, 18 chat wallpapers, adjustable text size, a compact or expanded sidebar (Ctrl+B), and animations from Off to Expressive.

</td>
<td valign="top">

<img src="assets/readme/update.svg" width="36" align="left" alt="">

**Updates itself**<br>
When a new version is out, an **Update** button appears in the sidebar. Velo downloads it from this page, checks its checksum and installs it. You stay signed in.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/plugin.svg" width="36" align="left" alt="">

**For power users**<br>
Keyboard-first (Ctrl+Shift+P command palette, Ctrl+N new chat, Alt+↑↓ between chats), a command-line client `velo-cli`, sandboxed WebAssembly plugins, and an MCP server for AI assistants ([setup](docs/cli.md)).

</td>
<td valign="top">

<img src="assets/readme/lock.svg" width="36" align="left" alt="">

**Private by design**<br>
End-to-end encrypted, exactly like WhatsApp Web. Your chats are stored only on your computer, logs leave out personal data, and nothing goes anywhere except to WhatsApp, apart from link previews: when you type a link, Velo opens that site for its title and picture. You can turn that off in Settings > Privacy.

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/labs.svg" width="36" align="left" alt="">

**Velo Labs**<br>
Experiments you switch on yourself, one click away in the sidebar: **Ghost mode** (no blue ticks, no "typing…", **hide online**, **freeze last seen**), **view deleted messages and statuses**, **Focus mode** and **quiet hours** with exceptions, unlimited **pinned chats**, **hidden chats** behind a PIN, and **hide call buttons**. All off until you turn them on, and all marked experimental.

</td>
<td valign="top">

<img src="assets/readme/language.svg" width="36" align="left" alt="">

**English, हिन्दी, Português**<br>
Switch the whole interface in *Settings → Appearance*. Hinglish chats, Devanagari search and typing all just work. More languages are welcome ([how](docs/localization.md)).

</td>
</tr>
<tr>
<td valign="top">

<img src="assets/readme/photo.svg" width="36" align="left" alt="">

**Media hub**<br>
Every photo, video and sticker from all your chats in one grid, newest first, searchable by chat. Contact info shows each person's latest media and, where WhatsApp has shared it, their phone number.

</td>
<td valign="top">

<img src="assets/readme/mic.svg" width="36" align="left" alt="">

**Voice notes that just work**<br>
Record and play on whatever microphone and speakers actually work, your choice in Settings first. Eight voice effects, and speeds from 1× to 2.5×.

</td>
</tr>
</table>

## Install

Use the [published GitHub packages](https://github.com/Ruchin-Audichya/velo/releases/latest). [WinGet validation](https://github.com/microsoft/winget-pkgs/pull/483644) is pending. For help with permissions, missing messages or upgrades, see [troubleshooting](docs/desktop-support.md).


### Windows

1. Download **[Velo-Setup-1.7.2-x64.exe](https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/Velo-Setup-1.7.2-x64.exe)** and run it. It installs just for you, with no administrator prompt.
2. Open Velo, then on your phone go to **WhatsApp → Settings → Linked devices → Link a device** and scan the QR code.

Allow time for your linked history to sync. Prefer no installer? Use the **portable zip** from the [release page](https://github.com/Ruchin-Audichya/velo/releases/latest) and run `velo.exe`.

Or install and update with **[Scoop](https://github.com/Ruchin-Audichya/scoop-velo)**:

```powershell
scoop bucket add velo https://github.com/Ruchin-Audichya/scoop-velo
scoop install velo
```

> **About the Windows warning.** The Windows installer is unsigned. SmartScreen or local policy may restrict it. Compare its SHA-256 with the checksum on the release page and follow your organization’s software policy.

### Linux

Packages target Ubuntu 22.04 and 24.04, Debian 12, Fedora and Arch Linux. The [Linux workflow](.github/workflows/linux-packages.yml) checks installation and startup on disposable systems. See [platform capabilities](docs/capabilities.md) for desktop-specific features.

```bash
# Ubuntu, Debian, Linux Mint, Pop!_OS
wget https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/velo_1.7.2_amd64.deb
sudo apt install ./velo_1.7.2_amd64.deb
```

```bash
# Fedora
sudo dnf install https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/velo-1.7.2-1.x86_64.rpm
```

```bash
# Arch Linux, as an ordinary user with sudo access
sudo pacman -S --needed base-devel git
git clone https://github.com/Ruchin-Audichya/velo.git
cd velo
cd packaging/linux/arch && makepkg -si
# Or install the release package:
# sudo pacman -U velo-1.7.2-1-x86_64.pkg.tar.zst
# Remove the application, keeping your profile
# sudo pacman -R velo
```

Then open **Velo** from your app menu and scan the QR code. On another distribution, extract `velo-1.7.2-linux-x86_64.tar.gz` and run `./velo` (`./install-desktop.sh` adds it to your menu).

### Mac (Apple Silicon)

Download **[Velo-1.7.2-macos-arm64.dmg](https://github.com/Ruchin-Audichya/velo/releases/download/v1.7.2/Velo-1.7.2-macos-arm64.dmg)**, open it and drag **Velo** to Applications. It's built natively for M1 and later, with no Rosetta.

Or install and upgrade with **[Homebrew](https://github.com/Ruchin-Audichya/homebrew-velo)**:

```bash
brew install --cask Ruchin-Audichya/velo/velo
```

> The app is signed ad hoc and is not notarised by Apple. Check your Mac’s software policy before installing.

### Updating and removing

Velo tells you when an update is out: click **Update** in the sidebar. To remove it, use *Settings → Apps* on Windows, or `sudo apt remove velo` / `sudo dnf remove velo` / `sudo pacman -R velo` on Linux. Your chats are kept on your computer (`%LOCALAPPDATA%\velo` or `~/.local/share/velo`) until you delete that folder.

What changed in each version is in the **[release notes](https://github.com/Ruchin-Audichya/velo/releases)**.

## Is it safe?

Velo is an unofficial linked device. It is independent of WhatsApp and Meta. Using a third-party client can put your account at risk of restriction. No setting in Velo can guarantee otherwise.

- **Review before sending.** Check the selected chats before forwarding. Send only to people who expect your messages and respect requests to stop.
- **Protect your device.** The background service stores your linked session and chat history on this computer. Review linked devices on your phone and unlink computers you no longer use.
- **Choose how previews work.** When you type a link, Velo may contact that site to generate a preview. Turn this off in Settings → Privacy. For received links, larger preview pictures come from WhatsApp’s media servers.
- **Voice typing runs locally.** The first use requires a model download. Update checks also contact GitHub.

## Known limitations

- One linked account per profile. Community announcement replies can appear in the main timeline ([#37](https://github.com/Ruchin-Audichya/velo/issues/37)).
- Linked-device history can be incomplete, including older poll votes. Check your phone before assuming a message has been lost.
- Calls are in beta. Camera quality and audio routing depend on OS permissions, devices and the negotiated connection.
- Recent stickers and GIFs depend on media loaded in this window. Velo does not import your phone’s sticker library.

## How it works

```mermaid
flowchart LR
    phone["📱 Your phone<br/>(WhatsApp)"] <-- "end-to-end encrypted" --> service
    subgraph pc["Your computer"]
        service["velod<br/>background service<br/>holds the session"]
        window["velo<br/>the window"]
        cli["velo-cli<br/>command line, MCP"]
        store[("chats, stored<br/>only here")]
        service --- store
        window <-- "local pipe" --> service
        cli <-- "local pipe" --> service
    end
```

The **background service** owns your one WhatsApp session, so messages, calls and scheduled sends keep working when the window is closed. The **window** and the **command line** are just views onto it. Under the hood:

- **[whatsapp-rust](https://github.com/oxidezap/whatsapp-rust)** speaks the WhatsApp protocol.
- **[GPUI](https://github.com/zed-industries/zed)**, the GPU framework behind the Zed editor, draws everything, with components from **[gpui-kit](https://github.com/longbridge/gpui-kit)**.
- **SQLite** stores your history, with full-text search.

The reasoning behind the less obvious decisions is in [docs/architecture.md](docs/architecture.md) and [docs/gotchas.md](docs/gotchas.md).

## Contribute to Velo 💚

**Velo is built in the open, and you can make it better this week.** Every feature above started as one person's idea. Yours could be next, and you don't need to be a Rust expert to help.

### Five ways in, from easiest to deepest

| | How | Time |
|-|-|-|
| ⭐ | **Star the repository** and tell a friend who's tired of WhatsApp Desktop | 1 minute |
| 🐛 | **[Report a bug](https://github.com/Ruchin-Audichya/velo/issues/new?template=bug_report.yml)**: what you did, what you expected, what happened | 5 minutes |
| 💡 | **[Share an idea](https://github.com/Ruchin-Audichya/velo/discussions/categories/ideas)**, or 👍 one you'd use | 5 minutes |
| 🌍 | **Translate Velo** into your language ([how](docs/localization.md)) | an evening |
| 🛠️ | **Write code**: a fix, a feature, a sticker pack or a plugin | a weekend |

### Your first pull request in four steps

1. **Pick something.** Browse [`good first issue`](https://github.com/Ruchin-Audichya/velo/labels/good%20first%20issue) and [`help wanted`](https://github.com/Ruchin-Audichya/velo/labels/help%20wanted), or the ideas below. Comment on the issue so nobody else starts the same thing.
2. **Fork and build.** Click **Fork** at the top of this page, then:
   ```bash
   git clone https://github.com/<your-name>/velo
   cd velo
   cargo build --release
   ./target/release/velo
   ```
   Rust installs itself at the right version (it's pinned in `rust-toolchain.toml`). On Windows you also need the MSVC build tools; on Linux, the packages listed in [docs/building.md](docs/building.md).
3. **Make your change** and check it the way CI will:
   ```bash
   cargo fmt --all && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo test --workspace --all-features
   ```
4. **Open a pull request.** Say what it changes and why, add a screenshot for anything visible (blur private chats), and you're done. You'll get a friendly review, and once it's merged your name joins the contributors below.

### Ideas waiting for someone like you

| Idea | Where to start |
|-|-|
| **Pop-out chat windows** | `crates/gui/src/app/` |
| **Split view**: two chats side by side | `crates/gui/src/views/` |
| **Voice-note transcription**, on your computer | `crates/audio` |
| **Animated GIFs and stickers** in the chat (they show their first frame today) | `crates/gui/src/components/message_bubble/` |
| **Mac notarisation and in-app updates on Mac** | [packaging/macos](packaging/macos) |
| **More languages** | [docs/localization.md](docs/localization.md) |
| **Plugins**: auto-replies, reminders, bots | [examples/template](examples/template), [docs/plugin-abi.md](docs/plugin-abi.md) |

**Plugins are the gentlest way in.** They're small WebAssembly modules that run inside Velo, each asking for exactly the permissions it needs. Copy `examples/template`, build it with `cargo xtask plugin build examples/<name>`, and you've extended Velo without touching its core.

The full guide, with the house rules that keep the code tidy, is in **[CONTRIBUTING.md](CONTRIBUTING.md)**. Questions? Ask in [Discussions](https://github.com/Ruchin-Audichya/velo/discussions). There are no silly ones.

### Contributors

![Thanks for building Velo with us](assets/readme/contributors.svg)

<table>
  <tr>
    <td><a href="https://github.com/yugdabgar21"><img src="https://avatars.githubusercontent.com/u/170228956?v=4&amp;s=112" width="56" height="56" alt="GitHub profile photo of Yug Dabgar"></a></td>
    <td><strong><a href="https://github.com/yugdabgar21">Yug Dabgar</a></strong> contributed clearer message ticks in every theme, group mentions with @all, invite links, Escape-key conversation navigation and window size, position, and maximized-state persistence. <a href="https://github.com/Ruchin-Audichya/velo/pull/10">PR #10</a> · <a href="https://github.com/Ruchin-Audichya/velo/pull/11">PR #11</a> · <a href="https://github.com/Ruchin-Audichya/velo/pull/22">PR #22</a> · <a href="https://github.com/Ruchin-Audichya/velo/pull/29">PR #29</a> · <a href="https://github.com/Ruchin-Audichya/velo/pull/35">PR #35</a></td>
  </tr>
  <tr>
    <td><a href="https://github.com/onecboyina"><img src="https://avatars.githubusercontent.com/u/93427316?v=4&amp;s=112" width="56" height="56" alt="GitHub profile photo of @onecboyina"></a></td>
    <td><strong><a href="https://github.com/onecboyina">@onecboyina</a></strong> reported Ubuntu notification and tray issues and suggested message pinning and tray shortcuts.</td>
  </tr>
  <tr>
    <td><a href="https://github.com/ok-rupesh"><img src="https://avatars.githubusercontent.com/u/121383558?v=4&amp;s=112" width="56" height="56" alt="GitHub profile photo of Rupesh (@ok-rupesh)"></a></td>
    <td><strong><a href="https://github.com/ok-rupesh">Rupesh (@ok-rupesh)</a></strong> contributed Arch Linux <code>.pkg.tar.zst</code> packaging, <code>PKGBUILD</code>, in-app <code>pacman</code> updates, and CI verification. <a href="https://github.com/Ruchin-Audichya/velo/pull/23">PR #23</a></td>
  </tr>
  <tr>
    <td><a href="https://github.com/Zureor"><img src="https://github.com/Zureor.png?size=112" width="56" height="56" alt="GitHub profile photo of @Zureor"></a></td>
    <td><strong><a href="https://github.com/Zureor">@Zureor</a></strong> contributed system light and dark matching, with a theme for each. <a href="https://github.com/Ruchin-Audichya/velo/pull/30">PR #30</a></td>
  </tr>
  <tr>
    <td><a href="https://github.com/SVz"><img src="https://github.com/SVz.png?size=112" width="56" height="56" alt="GitHub profile photo of @SVz"></a></td>
    <td><strong><a href="https://github.com/SVz">@SVz</a></strong> found and fixed the macOS menu-bar clicks. <a href="https://github.com/Ruchin-Audichya/velo/issues/27">Issue #27</a></td>
  </tr>
</table>

<a href="https://github.com/Ruchin-Audichya/velo/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=Ruchin-Audichya/velo" alt="Everyone who has contributed to Velo">
</a>

## FAQ

**Is this made by WhatsApp or Meta?**
No. Velo is an independent project and isn't affiliated with, endorsed by or sponsored by WhatsApp LLC or Meta Platforms, Inc. "WhatsApp" is their trademark, used only to say what Velo connects to.

**Does my phone need to stay online?**
After linking, Velo can work while your phone is offline. WhatsApp can expire inactive linked devices.

**Can I use it on more than one computer?**
Yes. Each computer counts toward the linked-device limit shown on your phone.

**What about Mac?**
Yes, on Apple Silicon (M1 and later): see [Install → Mac](#mac-apple-silicon). It isn't notarised yet and doesn't update itself yet; [help is welcome](#contribute-to-velo-).

**Why "Velo"?**
It's short for *velocity*. Also, all the good names were taken by companies with lawyers.

**I found a bug.**
Please [open an issue](https://github.com/Ruchin-Audichya/velo/issues/new/choose) and say what you did, what you expected and what happened. If you'd rather just talk it through, come to the [Velo Discord](https://discord.gg/BaYD2g4WCP).

## Credits

Velo grew from **[oxidezap/client](https://github.com/oxidezap/client)** by João Lucas de Oliveira Lopes and contributors, and stands on **[whatsapp-rust](https://github.com/oxidezap/whatsapp-rust)**, **[GPUI](https://github.com/zed-industries/zed)** and **[gpui-kit](https://github.com/longbridge/gpui-kit)**. Velo adds the redesign, the logo, the features above, the installers and a great deal of polish. Velo uses the [MIT license](LICENSE). Dependencies have their own [third-party notices](THIRD-PARTY-NOTICES.txt).

---

<p align="center">
  <img src="assets/velo-logo-256.png" width="40" alt=""><br>
  Made with Rust, caffeine and mild frustration by <a href="https://github.com/Ruchin-Audichya">Ruchin Audichya</a> and <a href="https://github.com/Ruchin-Audichya/velo/graphs/contributors">contributors</a>.<br>
  MIT License · Not affiliated with WhatsApp or Meta.
</p>
