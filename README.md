<div align="center">

<img src="crates/earlybird/assets/crow.png" width="112" alt="Earlybird's logo, a crow at sunrise">

# Earlybird

**Chat, voice and screen sharing for you and your friends. No accounts, no server.**

[![CI](https://github.com/tristanbyles07-png/earlybird/actions/workflows/ci.yml/badge.svg)](https://github.com/tristanbyles07-png/earlybird/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/tristanbyles07-png/earlybird)](https://github.com/tristanbyles07-png/earlybird/releases/latest)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

### [Download for Windows](https://github.com/tristanbyles07-png/earlybird/releases/latest/download/earlybird.exe)

One file, nothing to install.

[Guide](docs/guide.md) · [Privacy and security](docs/privacy.md) · [Roadmap](ROADMAP.md) · [Changes](CHANGELOG.md)

<img src="docs/images/chat.png" width="860" alt="A server called Friends: channels on the left, a conversation about a film night in the middle, members on the right">

</div>

Earlybird is a small desktop app, written in Rust. Your friends' computers and yours talk to each other directly, and
every member keeps a copy of the conversation. Nobody has to run or pay for a server.

> [!NOTE]
> This is an early version, made for small groups of friends. It has not had an independent security review.
> [What is protected, and what is not](docs/privacy.md).

## What it does

| | |
|---|---|
| **Servers and channels** | Replies, reactions, editing, code blocks, unread markers, and admins who can kick and ban |
| **Private messages** | One to one or in a group, end-to-end encrypted |
| **Voice** | Click a channel to join. Full-range sound, with echo cancelling and noise suppression |
| **Screen sharing** | A screen or one window, with its sound, up to 60 frames a second |
| **Files and folders** | Sent straight from your computer, of any size. Interrupted downloads carry on |
| **Making it yours** | Moving profile photos and banners, custom emoji and stickers, a soundboard, dark and light themes |
| **Planning** | Events with a reminder, and who is coming |
| **While you were away** | Missed messages come from any member who is online |

<div align="center">
<img src="docs/images/go-live.png" width="425" alt="Choosing what to share, with a preview, resolution and frame rate">
<img src="docs/images/call.png" width="425" alt="Three friends in a voice channel, one of them sharing a screen">
</div>

## Get started

1. **[Download earlybird.exe](https://github.com/tristanbyles07-png/earlybird/releases/latest/download/earlybird.exe)** and
   run it. You need 64-bit Windows; it has only been tried on Windows 11.
2. Pick a name. There is no password: you are a key kept on your computer.
3. Create a server, choose **Invite people** and send your friends the code.
4. Keep Earlybird open until they have joined for the first time.
5. In Settings, choose **Back up identity**. Without a backup, losing your PC means starting again as someone new.

<details>
<summary><b>Windows warns me, or it does not start</b></summary>

- Windows does not recognise the app, because it is not signed. If you trust where you got it, choose **More info**, then
  **Run anyway**.
- If Windows asks about the firewall, allow it, so friends can connect to you directly.
- On a Windows "N" edition, first install Microsoft's Media Feature Pack.

</details>

Coming from 0.1.0? Everyone needs the new version: the two cannot talk to each other.

## How it works

```mermaid
flowchart LR
    A["Ada's PC<br/>full copy"] <-->|encrypted| B["Bo's PC<br/>full copy"]
    B <-->|encrypted| C["Cleo's PC<br/>full copy"]
    A <-->|encrypted| C
    R(["Public relay"]) -.-|helps computers find each other,<br/>and carries locked data if they cannot connect| B
```

Everything said on a server is a signed event. Each copy checks the signature and the rules for itself, so all of them
arrive at the same conversation without anyone in charge. Connections use [iroh](https://www.iroh.computer).

| Crate | Does |
|---|---|
| [`earlybird-core`](crates/earlybird-core) | Identity, signed events, rules, storage |
| [`earlybird-net`](crates/earlybird-net) | Finding friends, syncing, carrying calls and files |
| [`earlybird-voice`](crates/earlybird-voice) | Microphone, speakers, Opus, echo cancelling |
| [`earlybird-screen`](crates/earlybird-screen) | Capture, H.264, the viewer |
| [`earlybird`](crates/earlybird) | The window |

## Build it yourself

With [Rust](https://rustup.rs) and the Visual Studio C++ build tools:

```powershell
cargo run --release -p earlybird
```

More in [Development](docs/development.md) and [Architecture](docs/architecture.md). To help, start with
[Contributing](CONTRIBUTING.md).

## Licence

[MIT](LICENSE). Earlybird builds on the work of others: see [their notices](THIRD_PARTY_NOTICES.md).
