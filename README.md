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

[New in 0.4.0](#new-in-040) · [Features](#everything-it-does) · [Compare](#how-it-compares) · [Get started](#get-started) ·
[Guide](docs/guide.md) · [Privacy](docs/privacy.md)

<img src="docs/images/home.png" width="860" alt="Home: a tall panel for each of three servers, each with a view of its own. In the one called Friends, two people sit on a wire at sunrise, because they are in voice">

</div>

Most chat apps put a company's computer between you and your friends. With Earlybird your PCs talk to each other directly,
and everyone in a server keeps a copy of it. There is nothing to rent, nothing to host, and nobody to sell you a better
picture. Only what a friend missed while they were away waits online, locked so that nobody but them can open it.

> [!NOTE]
> This is an early version, made for small groups of friends. It has not had an independent security review.
> [What is protected, and what is not](docs/privacy.md).

## New in 0.4.0

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/images/private.png" alt="A server with a conversation about a film, and at the right edge a private one with Bo. Below the last message it says: Seen today">
<h3>Private messages beside a server</h3>
They slide in at the right edge, and everything else makes room. Stay in your server and answer a friend. Below what you
wrote, you see who has read it, and when.
</td>
<td width="50%" valign="top">
<img src="docs/images/simple.png" alt="The look called Simple: a purple window with a conversation, and one light line to write in">
<h3>Simple has ideas of its own</h3>
Each server fills the window with its colour. One line to write in, up to six conversations side by side, and a Home that
shows all you have not read, to answer right there.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/right-click.png" alt="A menu for a voice channel: leave the call, mute, notifications, your microphone, rename">
<h3>Right-click anything</h3>
A server, a channel, a friend, a message. Mute a place for a while, mark it as unread, or turn one person down for
yourself. Owners can delete a server there too.
</td>
<td width="50%" valign="top">
<img src="docs/images/keys.png" alt="Settings called Key binds: a list of what keys do, with a button for each">
<h3>Your own keys</h3>
Mute, deafen or leave with any key you like, also while a game is in front. The buttons on the side of a mouse go back
and forward.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/views.png" alt="Views for a server to choose from: hills, peaks, rooftops, northern lights, a city, the sea, a desert, blossoms, palms">
<h3>Six more views</h3>
A desert, blossoms, a lagoon, cabins in the snow, balloons, and the Earth from the moon. That makes twelve for your
servers.
</td>
<td width="50%" valign="top">
<img src="docs/images/ease.png" alt="Settings called Ease of use: sizes from 80 to 200 percent, stronger contrast, less motion">
<h3>Easier for everyone</h3>
Everything from 80 to 200 % of its size, stronger contrast, less motion, and all of it without a mouse. A line shows from
where on a conversation is new.
</td>
</tr>
</table>

All that is new is in the [changelog](CHANGELOG.md).

<sub>This page is about 0.4.0. The download badge at the top says which version you get. 0.4.0, 0.3.0, 0.2.1, 0.2.0 and 0.1.1
work together, but older ones do not have what is new. Coming from 0.2.1 or older, what you have is locked on your disk at
the first start, and older versions cannot open it after that.</sub>

## Everything it does

| | |
|---|---|
| **Servers and channels** | Replies, reactions, threads, tags, editing, code blocks and unread markers. Private channels, encrypted for the people in them |
| **Being a bird** | [Eight kinds](docs/images/bird.png), with colours, hats and glasses to choose from. It sleeps while you are away, and covers its eyes when you do not want to be disturbed. A photo works too |
| **In the chat** | [Pictures and GIFs](docs/images/chat.png) in the conversation, screenshots with Ctrl+V, a search over all that was said, and pinned messages |
| **Private messages** | One to one or in a group of up to 25, end-to-end encrypted. If a friend is away, it waits for them in a [locked mailbox](docs/mailbox.md) |
| **Files and folders** | [Any size](docs/images/files.png), dragged into the chat and sent straight from your PC. Up to 100 MB also waits, locked, for friends who are away. A download that stops goes on where it was |
| **Voice** | [Click a channel to join](docs/images/lounge.png). Full-range sound at 256 kbit/s, noise cancelling, and a volume for each person |
| **Screen sharing** | [A screen or one window](docs/images/go-live.png), with its sound, at up to 1440p and 60 frames a second. It uses your graphics card, and adapts when a connection cannot keep up. Friends [watch it in the app](docs/images/watching.png), where the call is |
| **All at once** | Files make room for calls and streams on the same connection. On five made-up home connections, streams kept 59 to 60 pictures a second meanwhile. [Measurements](docs/development.md#measured) |
| **Roles** | [A name, a colour or two](docs/images/role.png), what its people may do, and a place of its own in the member list |
| **Making it yours** | A view for each server, by night or [by day](docs/images/day.png). Moving profile photos and banners, custom emoji and stickers, a soundboard, sound packs, and for Simple themes that set every colour |
| **Getting together** | Events with reminders, guests who join one call with a code, and a look around a server before joining |
| **Keeping order** | Rules, kicking and banning with a reason, a message filter, and more than one owner |
| **Yours to keep** | Messages, pictures and settings are locked on your disk. It opens where you left it, with what you had half written. A server can be saved as a file, and a backup of who you are only opens with your passphrase |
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

- **In the chat:** videos that play in the conversation itself
- **In calls:** a camera and a screen at the same time, and passing a stream on so that more people can watch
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
