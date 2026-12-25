<div align="center">

<img src="crates/earlybird/assets/crow.png" width="112" alt="Earlybird's logo, a crow at sunrise">

# Earlybird

**Chat, calls, screen sharing and files of any size, straight between you and your friends.**<br>
No account. No subscription. Nothing to rent or host.

[![Release](https://img.shields.io/github/v/release/tristanbyles07-png/earlybird?label=download)](https://github.com/tristanbyles07-png/earlybird/releases/latest)
[![CI](https://github.com/tristanbyles07-png/earlybird/actions/workflows/ci.yml/badge.svg)](https://github.com/tristanbyles07-png/earlybird/actions/workflows/ci.yml)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

### [Download for Windows](https://github.com/tristanbyles07-png/earlybird/releases/latest/download/earlybird.exe)

One file. Run it, pick a name, invite a friend.

[New in 0.2.0](#new-in-020) · [Features](#everything-it-does) · [Compare](#how-it-compares) · [Get started](#get-started) ·
[Guide](docs/guide.md) · [Privacy](docs/privacy.md)

<img src="docs/images/home.png" width="860" alt="Home: a tall panel for each of three servers, each with a view of its own. In the one called Friends, two people sit on a wire at sunrise, because they are in voice">

</div>

Most chat apps put a company's computer between you and your friends. With Earlybird your PCs talk to each other directly,
and everyone in a server keeps a copy of it. There is nothing to rent, nothing to host, and nobody to sell you a better
picture. Only what a friend missed while they were away waits online, locked so that nobody but them can open it.

> [!NOTE]
> This is an early version, made for small groups of friends. It has not had an independent security review.
> [What is protected, and what is not](docs/privacy.md).

## New in 0.2.0

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/images/day.png" alt="A server called Friends by day: a pale sky over hills, three people in voice on a wire, and a conversation in the middle">
<h3>A look of its own</h3>
Every server has a view and fills the window. Whoever is in voice sits on a wire across it. By night or by day, or as
Windows is set. Prefer it plain? <a href="docs/images/simple.png">Simple</a> is one switch away.
</td>
<td width="50%" valign="top">
<img src="docs/images/watching.png" alt="A friend's shared screen in the middle of the window, showing a film, with the chat beside it">
<h3>Watch together, in the app</h3>
A friend's screen opens where the chat is. F11 fills yours with it, and one button gives it a window of its own. Its
sound leaves calls out: yours, and those in Discord and other apps for calls.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/sound.png" alt="Settings for voice: noise cancelling set to Strong, a sound test that says Friends hear this, and a gauge in decibels">
<h3>Your voice, not your keyboard</h3>
AI on your own PC takes out typing, clicks and fans. Test your sound and hear it the way your friends do, with a gauge
that sets what is too quiet to send.
</td>
<td width="50%" valign="top">
<img src="docs/images/chat.png" alt="A conversation about a film night. A message that tags Ada has a golden edge">
<h3>Tag someone</h3>
Type <code>@</code> and a name, or <code>@everyone</code>. They get a notification, the message stands out for them, and
the channel is marked until they have read it.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/away.png" alt="Settings called While you are away: keep running when the window is closed, and which messages Windows notifies about">
<h3>There when you are not looking</h3>
If you like, Earlybird waits by the clock once you close its window. Windows tells you about messages, calls that start,
friend requests and events. You choose which ones.
</td>
<td width="50%" valign="top">
<img src="docs/images/menu.png" alt="The menu under a server's name: invite friends, server settings, events, and other servers to go to">
<h3>Everything in its place</h3>
One click on a server's name has all of it: invite, plan, or go somewhere else. Server settings have a page for each
thing, and Ctrl+K finds any server, channel, person or setting.
</td>
</tr>
</table>

**Nobody misses anything.** What you say now reaches friends who were away, even if you have left by the time they come back,
and so do files up to 100 MB. They wait in a [mailbox](docs/mailbox.md), locked on your PC before they leave it, and are
deleted there once your friends have them, or after 30 days. The mailbox is for the people around whoever publishes
Earlybird: friends, friends of friends, and people on the same servers. For anyone else, things arrive once both are online.

It also closes at once, plays friends' GIF photos, and lets you put your servers in your own order. All of it is in the
[changelog](CHANGELOG.md).

<sub>This page is about 0.2.1. The download badge at the top says which version you get. 0.2.1, 0.2.0 and 0.1.1 work together.</sub>

## Everything it does

| | |
|---|---|
| **Servers and channels** | Replies, reactions, threads, tags, editing, code blocks and unread markers. Private channels, encrypted for the people in them |
| **Private messages** | One to one or in a group of up to 25, end-to-end encrypted. If a friend is away, it waits for them in a locked mailbox |
| **Files and folders** | [Any size](docs/images/files.png), dragged into the chat and sent straight from your PC. Up to 100 MB also waits, locked, for friends who are away. A download that stops goes on where it was |
| **Voice** | [Click a channel to join](docs/images/call.png). Full-range sound at 256 kbit/s, noise cancelling, and a volume for each person |
| **Screen sharing** | [A screen or one window](docs/images/go-live.png), with its sound, at up to 1440p and 60 frames a second. It uses your graphics card, and adapts when a connection cannot keep up |
| **All at once** | Files make room for calls and streams on the same connection. On five made-up home connections, streams kept 59 to 60 pictures a second meanwhile. [Measurements](docs/development.md#measured) |
| **Roles** | [A name, a colour or two](docs/images/role.png), what its people may do, and a place of its own in the member list |
| **Making it yours** | Moving profile photos and banners, custom emoji and stickers, a soundboard, sound packs, and for Simple themes that set every colour |
| **Getting together** | Events with reminders, guests who join one call with a code, and a look around a server before joining |
| **Keeping order** | Rules, kicking and banning with a reason, a message filter, and more than one owner |
| **Yours to keep** | It opens where you left it, with what you had half written. A server can be saved as a file, and a backup of who you are only opens with your passphrase |
| **A real desktop app** | Written in Rust and drawn by your graphics card, with no web browser inside. New versions come in a pop-up, with one click |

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

**When something else is the better choice**

- You need a phone, a Mac, Linux or a browser. Earlybird is for Windows only.
- You are a crowd. Everyone sends their voice and screen to each person, so it suits a handful of friends in a call.
- You want large files to stay available while you are away. Up to 100 MB waits for your friends for 30 days. For more, the
  person who shares has to be online.
- You need something that security experts have reviewed. Earlybird has not been.

Apps you host yourself, such as [TeamSpeak](https://github.com/teamspeak/teamspeak6-server) or
[Element with its calls](https://github.com/element-hq/element-call), also take the company out. Someone then has to run or
rent a server. With Earlybird, none of you does.

## Get started

1. **[Download earlybird.exe](https://github.com/tristanbyles07-png/earlybird/releases/latest/download/earlybird.exe)** and
   run it. You need 64-bit Windows; it has only been tried on Windows 11.
2. Pick a name. There is no password: you are a key kept on your computer.
3. Create a server, choose **Invite friends** and send them the code, such as `Earlybird/KJEvSVbhk`.
4. Keep Earlybird open until they have joined for the first time.
5. In Settings, under **Identity and backup**, choose **Back up identity**. Without a backup, losing your PC means starting
   again as someone new.

Already have it? It offers you the new version by itself.

<details>
<summary><b>Windows warns me, or it does not start</b></summary>

- Windows does not recognise the app, because it is not signed. If you trust where you got it, choose **More info**, then
  **Run anyway**.
- If Windows asks about the firewall, allow it, so friends can connect to you directly.
- On a Windows "N" edition, first install Microsoft's Media Feature Pack.

</details>

## What is next

Ideas, not promises. [Say which one you want](https://github.com/tristanbyles07-png/earlybird/issues), or bring your own.

- **In the chat:** pictures and videos shown in the conversation, pasting from the clipboard, searching messages
- **In calls:** cameras, push-to-talk, and passing a stream on so that more people can watch
- **Files:** friends who already have a file help to pass it on
- **Add-ons:** small extras anyone can write and share, each allowed only what you agree to
- **Trust:** updates signed with a key kept off GitHub, and an independent security review

More in the [roadmap](docs/roadmap.md), with what was left out on purpose.

## How it works

```mermaid
flowchart LR
    A["Ada's PC<br/>full copy"] <-->|encrypted| B["Bo's PC<br/>full copy"]
    B <-->|encrypted| C["Cleo's PC<br/>full copy"]
    A <-->|encrypted| C
    R(["Public relay"]) -.-|helps computers find each other,<br/>and carries locked data if they cannot connect| B
    A -.-|locked, for who is away| M(["Mailbox"])
    M -.- C
```

Everything said on a server is a signed event. Each copy checks the signature and the rules for itself, so all of them
arrive at the same conversation without anyone in charge. Connections use [iroh](https://www.iroh.computer). For friends who
are away, things wait in a [mailbox](docs/mailbox.md) online, locked so that only they can open them.

## Where things are

| Folder | What is in it |
|---|---|
| [`crates/earlybird`](crates/earlybird) | The app: its window, its two looks, and tests that click through it |
| [`crates/earlybird-core`](crates/earlybird-core) | Identity, signed events, rules, storage |
| [`crates/earlybird-net`](crates/earlybird-net) | Finding friends, syncing, carrying calls and files, looking for updates |
| [`crates/earlybird-mailbox`](crates/earlybird-mailbox) | The rules of the mailbox, for tests here and for the one online |
| [`crates/earlybird-voice`](crates/earlybird-voice) | Microphone, speakers, Opus, echo and noise cancelling |
| [`crates/earlybird-screen`](crates/earlybird-screen) | Capture, H.264, the viewer |
| [`docs`](docs/README.md) | The guide, privacy, how it is built, and why |
| [`third-party`](third-party/THIRD_PARTY_NOTICES.md) | The work of others that Earlybird builds on |
| [`scripts`](scripts) | The checks, the pictures on this page, and the list of licences |
| [`vendor`](vendor/unsafe-libopus/CHANGES.md) | The Opus codec, with one mistake corrected |

## Build it yourself

With [Rust](https://rustup.rs) and the Visual Studio C++ build tools:

```powershell
cargo run --release -p earlybird
```

More in [Development](docs/development.md) and [Architecture](docs/architecture.md). To help, start with
[Contributing](.github/CONTRIBUTING.md). To report a security problem, see [Security](.github/SECURITY.md).

## Licence

[MIT](LICENSE). Earlybird builds on the work of others: see [their notices](third-party/THIRD_PARTY_NOTICES.md).
