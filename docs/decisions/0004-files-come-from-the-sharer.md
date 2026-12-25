# 4. Shared files come straight from whoever shares them

Status: chosen. [11](0011-a-mailbox-for-those-who-are-away.md) adds a mailbox to this.

## What for

Sharing any folder, of any size, in a channel or a private conversation.

## Chosen

The message only says what is shared: its name, its size and a fingerprint of the list of what is in it. The files stay
where they are. Whoever wants them fetches them over an encrypted connection straight from the sharer's PC, and goes on
where they stopped after a pause or a restart. A file that has changed since it was shared is left out, and named.

## Considered

- **Give every member a copy, as with messages.** It would be there when the sharer is away. One folder of 100 GB would
  fill everyone's disk.
- **Let those who have it pass it on.** Faster for many people. Nobody could trust what they get from someone else unless
  the sharer first read every file to make a fingerprint of it, which takes many minutes for a large folder. Others would
  also learn who downloaded what.

## Costs

- Both have to be online at the same time.
- A file that is moved, renamed or changed can no longer be fetched.
- What someone has downloaded cannot be taken back.
- Nothing is scanned for viruses. Windows is told that the files came from the internet, so it warns before opening them.
