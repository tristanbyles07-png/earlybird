# Roadmap

What Earlybird was to get after [Fluxer's roadmap](https://fluxer.com/roadmap), fitted to an app with no server. Ticked
means built and tested.

## Main list

- [x] Custom emoji and stickers, with ones you can equip and keep after leaving a server
- [x] Soundboard in voice channels
- [x] Scheduled events
- [x] Activity status: the game or music you are on, if you turn it on
- [x] AutoMod
- [x] End-to-end encrypted private and group messages. For a friend who is offline, mutual friends hold a locked copy
- [x] Messages and files up to 100 MB reach friends who were away, through a [mailbox](docs/mailbox.md)
- [x] Roles, timed roles, and channels that open for an event
- [x] Voice: quality that adapts to the connection, a software video encoder where there is no hardware one, guests,
      remembered volume for each person
- [x] Export a server, and import it elsewhere
- [x] Written proposals for bigger changes: [decisions](docs/decisions/README.md)

## Smaller changes

- [x] Threads, and one list of all of them
- [x] A look at a server before joining
- [x] Themes that set every colour
- [x] Sound packs in one file
- [x] Profile cards to share

## Then, the ideas that suit Earlybird

- [x] Gradient role colours
- [x] A message with a friend request
- [x] Pop-out windows
- [x] Seeing a server as a role
- [x] Saying why someone was kicked or banned
- [x] Replying to several messages at once
- [x] A rules screen
- [x] More than one owner

## Not on that roadmap

- [x] A friends page, with short friend codes
- [x] Short invites, such as `Earlybird/KJEvSVbhk`
- [x] Sharing folders and files of any size
- [x] A simpler window to go live from: a preview, the resolution and the frame rate
- [x] Updates from a pop-up, and an app that installs itself
- [x] Opening where you left it, with what was half written
- [x] Files at full speed that make room for calls and streams
- [x] Noise cancelling with AI, on your own PC
- [x] Two looks to choose from: Skies, with a view for each server, and Simple
- [x] Streams watched in the app, in full screen or in a window of their own, and never with a call in their sound

## Next

- [ ] Try all of it with friends, over the internet and on slow connections
- [ ] The rest of the [order of work](docs/architecture.md#order-of-work)

## Ideas for later

Not promised, and not in order. Open an issue to say what you would use.

- **In the chat:** pictures and videos shown in the conversation, pasting them from the clipboard, searching messages,
  pinned messages
- **In calls:** cameras, push-to-talk, and viewers who pass a stream on, so that one person's upload no longer sets how many
  can watch
- **Files:** whoever has a file helps to pass it on. [Why not yet](docs/decisions/0004-files-come-from-the-sharer.md)
- **Add-ons:** small programs that add a button, a panel or a game to a server. They would run walled off, and get only what
  each person agrees to. How is still to be [written down](docs/decisions/README.md#proposing-a-bigger-change) first
- **On the desktop:** Windows notifications, staying in the tray, starting with Windows
- **Trust:** updates signed with a key kept off GitHub, a signed program that Windows does not warn about, limits on how much
  a member can send, and an independent security review

## Left out on purpose

- Federation, public web forums and slash commands for bots.
- Payments: roles and event channels come without a way to charge for them.
- What is about Fluxer the company or its other apps: moving its servers, its mobile apps, and Oxygen, a desktop app that
  is not a web page inside, which Earlybird already is.
- What needs something Earlybird does not have: staying in a call while switching accounts, channels laid out for pictures,
  and streams from other programs.
