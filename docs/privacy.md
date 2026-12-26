# Privacy and security

Earlybird is young and **has not had an independent security review**. This page says what it protects, and what it
does not.

- **On a server**, messages are encrypted on the way between two computers and
  signed by their author. Every member keeps a readable copy.
- **Private and group messages** are end-to-end encrypted: only the people in the
  conversation can read them. If someone is offline, people you both share a
  server with may hold a locked copy for up to 30 days. They cannot read it, but
  can see who wrote to whom, when, and roughly how much. There is no forward
  secrecy: whoever gets your identity key and a copy of a conversation can read
  all of it.
- **The mailbox** holds messages and files for friends who are away, for up to 30
  days. They are locked on your PC, and only the people they are for can open
  them. It is run by whoever published this Earlybird, at Cloudflare. They cannot
  read what is in it, but see who leaves something for whom, when, how much, and
  IP addresses. There is no forward secrecy here either. You can stop leaving
  things there in Settings, under While you are away. Your PC still looks for what
  friends left for you.
- **Shared files** go straight from your computer to whoever fetches them,
  encrypted on the way, or through the mailbox if they are away and it is 100 MB or
  less. Anyone who can read the message can fetch them, for as long as they stay
  where they are and you are online.
- **Files friends share** are put on your disk by themselves up to that size, in
  Earlybird's own folder. Nothing opens them. You can turn that off in the same
  place.
- **When you have read a message**, whoever wrote it is told, by their Earlybird and
  yours, encrypted on the way. Nobody else is, and it does not go through the mailbox or
  through friends. You can turn that off in Settings, under Privacy and network. Then you
  do not see it from others either.
- **Your activity** (the game you have open, the music you play) is only shown if
  you turn it on.
- **Voice** goes between the people in a channel, encrypted on the way and
  through the same relays as messages when they cannot connect directly. It is
  never recorded or stored. Each person sends their voice to every other one, so
  it suits a handful of friends rather than a crowd. Noise is taken out on your
  own PC, before anything is sent. When you test your sound, a few seconds of it
  are kept in memory to play them back to you, and are neither sent nor saved.
- **Shared screens** go straight to the people watching, encrypted on the way,
  and are not recorded. Anyone in your voice channel can watch. To leave calls out
  of a stream's sound, Earlybird looks at which programs are running while you
  share; their names stay on your PC. If two computers
  cannot connect directly, the picture goes through iroh's public relays, which
  are [rate-limited](https://docs.iroh.computer/relays/rate-limiting), so it may
  stutter or not arrive.
- Incoming sound is decoded by a machine translation of the Opus library into
  Rust that uses `unsafe` code. Only members in your channel can send it audio.
  Streams are decoded by Windows' own H.264 decoder, and only from the person
  you chose to watch. Pictures in the conversation are opened inside Earlybird, by
  libraries written in Rust. A picture that is damaged, or made to keep your PC
  busy, is not shown or shown in part. The still of a video is made by a helper of
  Windows, outside Earlybird.
- **What friends write is only ever text.** There are no links, formatting or
  pictures from the internet in a conversation, so a message can neither run
  anything nor tell someone your IP address.
- **Files from friends can still be harmful**, as from anywhere else. Earlybird
  never opens them, refuses names that hide how they end, and marks them as coming
  from someone else, so that Windows asks before it runs a program. It does not
  scan them. Only open what you trust.
- **Attacks we try ourselves:** damaged pictures and sound,
  files beside the program that are called like parts of Windows, database
  commands as messages, and a crowd of strangers who send nonsense. That shows
  that these do nothing. It does not show that there is nothing else.
- **Your identity key** is encrypted on disk by Windows (DPAPI) for your Windows
  account on this PC, so someone who copies your data folder cannot act as you.
  This does not stop a program running under your account, which can ask Windows
  for the key just as Earlybird does. Reinstalling Windows, or having an
  administrator reset your password, can make the key unreadable for good: keep a
  backup.
- **A backup** is you, for anyone who has both it and its passphrase. There is no
  way to cancel a backup or replace a stolen key.
- **What is stored** on your disk is locked: messages, pictures, names, settings and
  what you have half written. The key to it is kept by Windows in the same way as
  your identity key, with the same limits. Whoever copies your data folder can see
  how much there is and the ids it is filed under, but not what was said. Three
  things are not locked: files friends shared, which are ordinary files in
  Earlybird's folder, pictures you paste, which go to `Pictures\Earlybird`, and a
  server you save as a file yourself.
  [How it works](decisions/0012-what-is-stored-is-locked.md).
- **Keys that work in other programs** are up to you: there are none until you choose
  them. In a call, Earlybird asks Windows whether those keys are held, and about no
  others. While you choose one, for as long as that page waits for a key, it asks about
  all of them. Nothing about keys is kept or sent, except which ones you chose.
- **Windows notifications** show what was written, also in private conversations.
  Windows keeps them in a list of its own, on this PC, until you have read the
  message or quit Earlybird. In Settings, under While you are away, you can leave
  the words out or turn notifications for messages off.
- **Who sees what:** to find each other, apps use public relays and address
  lookup run by the makers of [iroh](https://www.iroh.computer). They can see who
  connects to whom and when, not what is said. People you connect to can see your
  IP address.
- **Updates** come from GitHub. When it opens and every four hours, the app asks
  there for the newest version, so GitHub sees your IP address. You can turn that
  off in Settings, under Updates. Nothing is downloaded until you choose to. A
  download is checked to have arrived whole, but not signed yet: whoever controls
  this project's GitHub account decides what everyone is offered.
  [Signing is ready to be turned on](decisions/0013-releases-can-be-signed.md).
- **Roles** can open private channels. Someone who may look after roles can let
  people into them, themselves included.
- **Invites** work for 7 days for anyone who has one. Send them only to people you
  trust. A short code is the key to a locked note in iroh's public address book.
  Whoever runs the book sees that a note was left and from where, not what it says.
- **Profile photos and banners** are kept by everyone you share a server with. Each is re-made from your file before it is sent, so notes hidden in
  the file, such as where a photo was taken, stay with you.
- **Copies stay made:** deleting, kicking or banning stops well-behaved copies
  from showing or sending things. It cannot erase what someone already received.
- **A deleted server** is gone from everyone's screen, and its messages are removed from
  their copies. How it was set up stays there, locked and out of sight: its name, its people
  and roles, and what its channels were called. Without that, friends who were away could not
  check that an owner deleted it. Version 0.3.0 and older removes nothing, and saved files stay.
  If the last thing somebody did on a server was to write a message, that one message stays on
  their own PC too, locked in the same way.
- **What others can make you keep** has limits, so that a hostile member cannot
  fill your disk. From one person that is 16 MB of a day's messages, and 128 MB on
  one server in all. The pictures, emoji and sounds of one server get 256 MB. With
  less than 512 MB free on your disk, nothing from others is taken in until there
  is room, and Earlybird tells you. What is over a limit is not lost: it is asked
  for again later.
- The app may ask your router to open a port (UPnP) so friends can reach you
  directly.
