# Using Earlybird

How to do things, and what to expect. For who can see what, read [Privacy and security](privacy.md).

- [Friends and servers](#friends-and-servers)
- [Roles](#roles)
- [Sharing files](#sharing-files)
- [Voice](#voice)
- [Screen sharing](#screen-sharing)
- [Back up your identity](#back-up-your-identity-or-move-to-another-pc)
- [Updates](#updates)
- [Shortcuts](#shortcuts)

## Friends and servers

To write to one person, choose **Add a friend** and give each other your friend
code, which looks like `Earlybird/@KJEvSVbhk`. People on the same server need no
code. A group has room for 25 people.

A server is for everyone together. Its messages come from any member who has them
and is online, so whoever made it does not have to be there. When someone joins
for the first time, a member has to be online.

Messages stay on your PC when you close Earlybird, private ones too. It opens again
where you left it, with whatever you had not finished writing.

## Roles

Click the server's name at the top left and choose **Roles**. A role has a name,
a colour, and what its people may do: delete messages, remove people, look after
channels, and so on. **All of it** allows as much as an admin may.

To give someone a role, click them and choose **Roles**. You can make a new one
there too. People are listed on the right under their role's name, in its colour.
With several roles, the highest in the list counts.

Whoever may look after roles can only hand out what they may do themselves.

## Sharing files

Drag a file or a folder into the chat, or use the button beside the message box.
It stays on your computer, and the message holds a card with its name and size.
However large it is, sharing it takes a moment, as nothing is uploaded. Friends fetch them straight from you, so keep them where they are
and Earlybird open until they have. There is no size limit. A download that is
interrupted goes on where it stopped. Earlybird needs as much free space on the
disk as the files take, and says so before it starts.

Files use what the connection has left. During a call they make room for voices and
screens by themselves.

## Voice

A new server has a voice channel called Lounge. Owners and admins add more
with **+** next to VOICE CHANNELS. Click one to join. Ctrl+Shift+M mutes and
Ctrl+Shift+D deafens. There is no push-to-talk key: it sends when it hears you.

- Your voice takes about 0.3 Mbit/s of upload for each person listening, and
  only while you talk.
- **Noise cancelling** is under Voice and screen in Settings. *Strong*, the
  usual choice, lets only voices through: typing, clicks, fans, knocking and
  the like are taken out, also while you talk. It runs on your PC. *Standard*
  takes out steady noise such as a fan, and is 0.02 seconds faster. Choose *Off*
  to play an instrument for the others.
- It cannot tell your voice from that of someone else in the room.
- It is not lossless. Cancelling echo and noise changes the sound more than
  packing it does: at 256 kbit/s what comes out is within a fraction of a decibel
  of what went in.
- Use headphones if the others hear an echo.
- Short sounds say when someone joins or leaves your channel or shares their
  screen. Set how loud they are, or turn them off, in Settings under Sounds.
  They play only for you. If you use speakers, the others can still hear one
  through your microphone while you or a friend is talking. Headphones avoid that.
- If everyone talks at once in the first seconds of a call, voices can dip while
  the echo canceller gets its bearings.

A call has been tried between two copies on one computer with a made-up voice, not
yet between two PCs with this version.

If the call panel says the microphone cannot be used, check that Windows lets
desktop apps use it (Settings, Privacy & security, Microphone).

## Screen sharing

Join a voice channel, press the screen button in the call panel (or
Ctrl+Shift+S) and click what to share. Others in the channel get a **Watch**
button beside your name.

The picture opens in Earlybird, where the chat is. Move the pointer over it for
its volume, full screen, a window of its own, and to stop. A double-click or F11
fills your screen, and Esc goes back. Open any channel to read or write while the
stream goes on: you still hear it, and **Show** in the call panel, or a click on
the voice channel, brings the picture back. Closing its own window also does.

- Each person watching gets their own copy, so three people at 6 Mbit/s need
  18 Mbit/s of your upload. Everyone gets the same quality: someone whose
  connection cannot keep up skips ahead, without slowing the others.
- A screen is sent with everything the computer plays, a window with only that
  program's sound. Calls are never part of it: not yours, nor any in Discord,
  TeamSpeak, Teams, Zoom, Slack, Signal, Telegram, WhatsApp and other apps for
  calls. So nobody hears themselves or your friends twice.
- Two kinds of call cannot be told apart from the rest: voice chat built into a
  game, and a call in a browser tab.
- Windows documents the feature used for this from build 20348 (Windows 11);
  where it is missing, the picture is shared without sound and the panel says so.
- Use headphones while sharing sound, or your microphone picks it up too and the
  others hear it twice.
- On Windows 11 nothing on screen marks what is being shared, so look at the call
  panel to see that you still are. Windows 10 draws a yellow border around it.
- The call panel shows the size, frame rate, bitrate, encoder and loss of what
  you send. What arrives is shown over the picture.
- H.264 only (no AV1).

Sharing has been tried between copies on one computer with a made-up picture.
Capturing a window, and capturing one program's sound, have been tested.
Capturing a whole screen and its sound has not, and no real screen has crossed
between two computers yet.

## Back up your identity, or move to another PC

In Settings, choose **Back up identity**, pick a passphrase of at least 12
characters and keep the text it gives you somewhere other than this PC, such as a
password manager. Nobody can reset the passphrase.

On the other PC, start Earlybird, choose **Restore a backup** before you make or
join a server, then ask a friend for a new invite to each of your servers. You are
the same person there, with the same role, and your friends' copies send back the
messages. A server nobody else belongs to cannot come back this way.

Ask someone who was online when you last wrote there. If their copy lacks your
latest messages and you write new ones before those turn up, some of either may
never reach everyone.

Use an identity on one PC at a time: used on two, it loses messages. Copying the
data folder to another PC does not work, because the key in it only opens for your
Windows account on the PC that made it.

## Updates

When there is a new version, a pop-up says what changed. Choose **Update now** and
Earlybird downloads it, closes, and opens again. It does not ask during a call or
while you are writing. To look right away, or to have it look only when you ask,
go to Settings, under **Updates**.

Version 0.1.0 cannot do this. Download the next one yourself, once.

The first time, Earlybird offers to install itself, with an icon on the desktop
and in the Start menu. It also runs without. To remove it, use Windows' list of
installed apps: your identity, servers and messages stay on the PC.

## Shortcuts

| Keys | Does |
|---|---|
| Ctrl+K | Jump to a server, channel or person |
| Alt+Up, Alt+Down | Previous or next channel |
| Ctrl+U | Show or hide the members |
| Ctrl+Shift+M | Mute |
| Ctrl+Shift+D | Deafen |
| Ctrl+Shift+S | Share your screen, or stop |
| Ctrl+, | Settings |
