# 9. Noise is taken out by a small network on this PC

Status: chosen

## What for

Typing, clicks, a door or a barking dog should not reach the others, also while someone talks. The usual way, which came with
our echo canceller, only knows noise that stays the same, such as a fan.

## Chosen

[DeepFilterNet3](https://github.com/Rikorose/DeepFilterNet), a network that has learned what voices sound like, as its makers
trained and published it. It is part of the program (8 MB) and runs on the processor. Nothing is sent anywhere for it. It is on
from the start, and Settings has the usual way and none at all beside it.

Our own code works it out (`noise.rs` and `noise/` in `earlybird-voice`), instead of one of the libraries that run any network.
A test holds it to the numbers the original gives for the same sound.

Before it listens, each voice is made about as loud as the ones it learned from. Otherwise it takes a soft voice for noise.

We measured how well words can be understood (STOI, where 1 is perfect) with two recorded voices and nine kinds of noise,
through everything the app does to a voice. It was as good as the usual way or better each time. With typing louder than the
voice, 0.64 became 0.90, where the usual way left it at 0.64. Without any noise the two are the same.

## Considered

- **RNNoise.** Smaller and faster, but it leaves much more of the noise and dulls voices.
- **What graphics card makers offer.** Only works with their cards, and needs a large download.
- **A library that runs networks.** We had one working. It added 41 libraries and 29 MB, for one network that takes about 700
  lines.
- **The original's shortcuts**, which skip parts of the work when a moment sounds like only noise or only a voice. They cut into
  voices, and there is enough time without them.

## Costs

- Each word is heard 24 ms later than the usual way.
- 0.3 to 0.6 ms of one processor core for every 10 ms of sound, instead of about 0.1.
- It keeps voices, whoever they belong to. Someone talking in the same room is still heard.
- What is not a voice is lost: whoever wants to play an instrument for the others has to turn it off.
