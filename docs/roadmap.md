# Roadmap

What may come, what is there, and what was left out on purpose. What each version brought is in the
[changelog](../CHANGELOG.md).

## Next

- [ ] Try all of it with friends, over the internet and on slow connections
- [ ] The rest of the [order of work](architecture.md#order-of-work)

## Ideas for later

Not promised, and not in order. [Open an issue](https://github.com/tristanbyles07-png/earlybird/issues) to say what you would
use.

- **In the chat:** videos that play in the conversation itself
- **In calls:** a camera and a screen at the same time, and viewers who pass a stream on, so that one person's upload no longer sets how many
  can watch
- **Files:** whoever has a file helps to pass it on. [Why not yet](decisions/0004-files-come-from-the-sharer.md)
- **Add-ons:** small programs that add a button, a panel or a game to a server. They would run walled off, and get only what
  each person agrees to. How is still to be [written down](decisions/README.md#proposing-a-bigger-change) first
- **Trust:** updates signed with a key kept off GitHub, which is [built](decisions/0013-releases-can-be-signed.md) and waits
  for a key to be made, a signed program that Windows does not warn about, and an independent security review

## Built

**Talking**

- [x] End-to-end encrypted private and group messages. For a friend who is offline, mutual friends hold a locked copy
- [x] Messages and files up to 100 MB reach friends who were away, through a [mailbox](mailbox.md)
- [x] Threads and a list of all of them, replies to several messages at once, and tags with `@` and `@everyone`
- [x] Pictures in the conversation, stills of videos, and pasting a picture to share it
- [x] Searching everything that was said, and pinned messages
- [x] Friends with short codes, and short invites such as `Earlybird/KJEvSVbhk`
- [x] Files and folders of any size, at full speed, that make room for calls and streams
- [x] Windows notifications, and running by the clock while the window is closed

**Calls**

- [x] Voice that adapts to the connection, a volume for each person, and guests
- [x] Push-to-talk, with a key or a button of the mouse, whichever program is in front
- [x] Noise cancelling with AI on your own PC, and a test of your own sound
- [x] Screen sharing with a preview, the resolution and the frame rate, also without a graphics card's help
- [x] Your camera instead of a screen
- [x] Streams watched in the app, in full screen or in a window of their own, and never with a call in their sound
- [x] A soundboard, and sound packs in one file

**Servers**

- [x] Roles with powers, two colours and an end date, and seeing a server as a role
- [x] Private channels, and channels that open for an event
- [x] Events, rules, a message filter, reasons for kicking and banning, and more than one owner
- [x] A look at a server before joining, and a server saved as a file

**The app**

- [x] Two looks to choose from: Skies, with a view for each server, and Simple
- [x] A bird for everybody, made in the settings, or a picture instead
- [x] Online, away and do not disturb, with away by itself after a while
- [x] A page for each voice channel, and servers that slide out of the crow
- [x] Themes that set every colour, custom emoji and stickers, and profile cards to share
- [x] The game or music you are on, if you turn it on
- [x] Any conversation in a window of its own
- [x] What is stored on your disk is locked, with a key that Windows keeps
- [x] Limits on what others can make you keep, so that nobody can fill your disk
- [x] Updates from a pop-up, an app that installs itself, and opening where you left it

## Left out on purpose

- Federation, public web forums and slash commands for bots.
- Payments: roles and event channels come without a way to charge for them.
- What needs something Earlybird does not have: staying in a call while switching accounts, channels laid out for pictures,
  and streams from other programs.

The first list came from [Fluxer's roadmap](https://fluxer.com/roadmap), fitted to an app whose copies talk to each other directly.
