# 12. What is stored is locked

Status: chosen

## What for

Until 0.2.1 only the identity key and private messages were locked on disk. Whoever copied the data folder, from a backup
drive or an old PC, could read every server, picture and setting in it.

## Chosen

Each value in the database is locked with a key made on that PC, using XChaCha20-Poly1305. Windows keeps that key locked for
one Windows account, as it does with the identity key. A value only opens in the place it was stored for, so moving one
around in the file does nothing.

A folder from an earlier version is converted the first time a new one opens it: a copy of the file is made, everything is
locked in one step that happens wholly or not at all, the file is written anew so that nothing in the clear is left in it, and
the copy is removed. Should the power go out, it goes on from there at the next start.

## Considered

- **Locking the whole file, with SQLCipher.** It would hide the ids too, but brings OpenSSL along, which is large and hard to
  build on Windows.
- **A key made from the identity key.** One key less to keep. But a backup that is restored changes the identity key, and
  whoever has a backup could then read a copied folder too.
- **A passphrase at every start.** It protects against a program that runs under the same account while Earlybird is closed.
  It is also in the way of everyone, every day.

## Costs

- What things are filed under is not locked: the ids of servers, messages and people, and the names of settings. Someone
  with a copy of the folder sees how much there is, and which keys belong together.
- A program that runs under the same Windows account can ask Windows for the key, as Earlybird does.
- If Windows can no longer open the key, as after a new installation, the messages are gone with it. The backup brings the
  person back, and their friends' copies bring back the messages.
- Older versions cannot open the folder any more. They say so and leave it as it is.
- On a solid-state disk, nobody can promise that what was deleted cannot be found with special tools.
