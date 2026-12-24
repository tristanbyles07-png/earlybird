<div align="center">

<img src="crates/earlybird/assets/crow.png" width="112" alt="Earlybird's logo, a crow at sunrise">

# Earlybird

**Chat, calls, screen sharing and files of any size, straight between you and your friends.**<br>
No account. No server. No subscription.

[![CI](https://github.com/tristanbyles07-png/earlybird/actions/workflows/ci.yml/badge.svg)](https://github.com/tristanbyles07-png/earlybird/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/tristanbyles07-png/earlybird)](https://github.com/tristanbyles07-png/earlybird/releases/latest)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

### [Download for Windows](https://github.com/tristanbyles07-png/earlybird/releases/latest/download/earlybird.exe)

One file. Run it, pick a name, invite a friend.

[Features](#features) · [Compare](#how-it-compares) · [Get started](#get-started) · [What is next](#what-is-next) ·
[Guide](docs/guide.md) · [Privacy](docs/privacy.md)

<img src="docs/images/home.png" width="860" alt="Home: a tall panel for each of three servers, each with a view of its own. In the one called Friends, two people sit on a wire at sunrise, because they are in voice">

</div>

Most chat apps put a company's computer between you and your friends. Earlybird leaves it out. Your PCs talk to each other
directly, and everyone in a server keeps a copy of it. There is nothing to rent, nothing to host, and nobody to sell you a
better picture.

> [!NOTE]
> This is an early version, made for small groups of friends. It has not had an independent security review.
> [What is protected, and what is not](docs/privacy.md).

## Why Earlybird

- **Send anything.** Drag a file or a whole folder into the chat. There is no size limit, because it is never uploaded
  anywhere: friends fetch it straight from your PC, and a download that stops goes on where it was.
- **Streams without a paywall.** 720p, 1080p or 1440p, at 30 or 60 frames a second, with the sound. Everyone gets every
  setting.
- **Smooth, all at once.** A large file does not hold up a call or a stream. On five made-up home connections, streams kept
  59 to 60 pictures a second while a file and a call shared the line. [Measurements](docs/development.md#measured).
- **Your messages stay.** Close the app and come back: servers, private messages, even the sentence you had not finished
  are where you left them. What friends said meanwhile arrives by itself.
- **Nobody in the middle.** Private messages are end-to-end encrypted. There is no company that stores your chats.
- **A place, not a list.** Each server has a view of its own and fills the window, and you see who is around at a glance.
  Prefer it plain? One switch, and it is.
- **A real desktop app.** Written in Rust, drawn by your graphics card, with no web browser inside. It updates itself with
  one click.

## Features

| | |
|---|---|
| **Servers and channels** | Replies, reactions, threads, editing, code blocks and unread markers. Private channels, encrypted for the people in them |
| **Roles** | A name, a colour or two, and what its people may do: delete messages, remove people, look after channels and more. Each can have its own place in the member list |
| **Private messages** | One to one or in a group of up to 25, end-to-end encrypted. If a friend is away, it waits for them in a locked mailbox |
| **Voice** | Click a channel to join. Full-range sound at 256 kbit/s, and a volume for each person. AI on your PC takes out typing, clicks and fans |
| **Screen sharing** | A screen or one window, with its sound but never your call. Watch it in the app, in full screen or in a window of its own. It uses your graphics card, and adapts when a connection cannot keep up |
| **Files and folders** | Any size, dragged in, sent straight from your PC. They make room for calls and streams on the same connection |
| **Two looks** | Skies, with a view for each server, by night or by day. Or Simple, with plain colours and themes. Change at any time, also during a call |
| **Making it yours** | Moving profile photos and banners, custom emoji and stickers, a soundboard, sound packs, and for Simple themes that set every colour |
| **Getting together** | Events with reminders, guests who join one call with a code, and a look around a server before joining |
| **Keeping order** | Rules, kicking and banning with a reason, a message filter, and more than one owner |
| **Yours to keep** | A server saved as a file, and a backup of who you are that only opens with your passphrase |

<div align="center">
<img src="docs/images/chat.png" width="425" alt="A server called Friends: channels on the left, a conversation about a film night with a shared file in the middle, members listed by role on the right">
<img src="docs/images/menu.png" width="425" alt="The menu under a server's name: invite friends, server settings, what is planned, and other servers to go to">
<img src="docs/images/call.png" width="425" alt="Three friends in a voice channel, one of them sharing a screen">
<img src="docs/images/go-live.png" width="425" alt="Choosing what to share, with a preview, resolution and frame rate">
<img src="docs/images/role.png" width="425" alt="Making a role called Film crew, with two colours and a list of what it may do">
<img src="docs/images/files.png" width="425" alt="Dragging a large file into the chat">
<br>
<img src="docs/images/simple.png" width="425" alt="The same server in Simple: plain colours, small lists, and servers down the side">
<br>
<sub>The last one is the other look, Simple.</sub>
</div>

## How it compares

| | Earlybird | Discord, free |
|---|---|---|
| Largest file | No limit | [20 MB](https://support.discord.com/hc/en-us/articles/33694251638295), or 500 MB with Nitro |
| Best stream | 1440p, 60 frames a second | [720p, 30 frames a second](https://support.discord.com/hc/en-us/articles/360040816151), more with Nitro |
| Private messages | End-to-end encrypted | [Not end-to-end encrypted](https://discord.com/blog/every-voice-and-video-call-on-discord-is-now-end-to-end-encrypted) |
| Calls | Encrypted, straight between the people in them | End-to-end encrypted, through Discord's servers |
| Who has your messages | You and the people you wrote to. For friends who are away, a locked copy waits in a mailbox | Discord |
| Account | None: a key on your PC | Needed |
| Code | Open, MIT licence | Closed |

<sub>Discord's limits as its own pages gave them in December 2026.</sub>

Apps you host yourself, such as [TeamSpeak](https://github.com/teamspeak/teamspeak6-server) or
[Element with its calls](https://github.com/element-hq/element-call), also take the company out. Someone then has to run or
rent a server. With Earlybird nobody does.

**When something else is the better choice**

- You need a phone, a Mac, Linux or a browser. Earlybird is for Windows only.
- You are a crowd. Everyone sends their voice and screen to each person, so it suits a handful of friends in a call.
- You want large files to stay available while you are away. Up to 100 MB waits for your friends for 30 days. For more, the
  person who shares has to be online.
- You need something that has been reviewed by security experts. Earlybird has not.

## Get started

1. **[Download earlybird.exe](https://github.com/tristanbyles07-png/earlybird/releases/latest/download/earlybird.exe)** and
   run it. You need 64-bit Windows; it has only been tried on Windows 11.
2. Pick a name. There is no password: you are a key kept on your computer.
3. Create a server, choose **Invite people** and send your friends the code, such as `Earlybird/KJEvSVbhk`.
4. Keep Earlybird open until they have joined for the first time.
5. In Settings, under **Identity and backup**, choose **Back up identity**. Without a backup, losing your PC means starting
   again as someone new.

<details>
<summary><b>Windows warns me, or it does not start</b></summary>

- Windows does not recognise the app, because it is not signed. If you trust where you got it, choose **More info**, then
  **Run anyway**.
- If Windows asks about the firewall, allow it, so friends can connect to you directly.
- On a Windows "N" edition, first install Microsoft's Media Feature Pack.

</details>

<details>
<summary><b>Coming from 0.1.0</b></summary>

Everyone needs the new version: the two cannot talk to each other. Download it by hand this once. Your identity, servers and
messages stay, and from now on new versions offer themselves in a pop-up.

</details>

## What is next

Ideas, not promises. [Say which one you want](https://github.com/tristanbyles07-png/earlybird/issues), or bring your own.

- **In the chat:** pictures and videos shown in the conversation, pasting from the clipboard, searching messages
- **In calls:** cameras, push-to-talk, and passing a stream on so that more people can watch
- **Files:** friends who already have a file help to pass it on
- **Add-ons:** small extras anyone can write and share, each allowed only what you agree to
- **On the desktop:** Windows notifications, and staying in the tray
- **Trust:** updates signed with a key kept off GitHub, and an independent security review

The [roadmap](ROADMAP.md) has what is done and what was left out on purpose.

## How it works

```mermaid
flowchart LR
    A["Ada's PC<br/>full copy"] <-->|encrypted| B["Bo's PC<br/>full copy"]
    B <-->|encrypted| C["Cleo's PC<br/>full copy"]
    A <-->|encrypted| C
    R(["Public relay"]) -.-|helps computers find each other,<br/>and carries locked data if they cannot connect| B
```

Everything said on a server is a signed event. Each copy checks the signature and the rules for itself, so all of them
arrive at the same conversation without anyone in charge. Connections use [iroh](https://www.iroh.computer). For friends who
are away, things wait in a [mailbox](docs/mailbox.md) online, locked so that only they can open them.

| Crate | Does |
|---|---|
| [`earlybird-core`](crates/earlybird-core) | Identity, signed events, rules, storage |
| [`earlybird-net`](crates/earlybird-net) | Finding friends, syncing, carrying calls and files |
| [`earlybird-voice`](crates/earlybird-voice) | Microphone, speakers, Opus, echo cancelling |
| [`earlybird-screen`](crates/earlybird-screen) | Capture, H.264, the viewer |
| [`earlybird-mailbox`](crates/earlybird-mailbox) | The rules of the mailbox, here for tests and online |
| [`earlybird`](crates/earlybird) | The window |

## Build it yourself

With [Rust](https://rustup.rs) and the Visual Studio C++ build tools:

```powershell
cargo run --release -p earlybird
```

More in [Development](docs/development.md), [Architecture](docs/architecture.md) and the
[decisions](docs/decisions/README.md) behind it. To help, start with [Contributing](CONTRIBUTING.md).

## Licence

[MIT](LICENSE). Earlybird builds on the work of others: see [their notices](THIRD_PARTY_NOTICES.md).
