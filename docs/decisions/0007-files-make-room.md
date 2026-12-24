# 7. Files make room for calls

Status: chosen

## What for

A large file should go as fast as the line allows, without the voices and screens on the same line getting stuck behind it.

## Chosen

Each connection decides for itself how much may be on its way at once (`pacing.rs` in `earlybird-net`). It watches how long
packets take. When they start to wait in the router, it makes room until that queue is empty. A stray lost packet does not
slow it down. If the queue stays because other programs fill it, it stands up to them the usual way for a while.

## Considered

- **CUBIC, the usual way.** It speeds up until packets are lost, which at home is when the router's queue is full. In our
  measurements a file made everything else on a cable line wait a quarter of a second, and used 14% of a poor wireless line.
- **BBR3, as our network library has it.** Better on poor wireless, but it reached less than half of a fast line to someone
  far away, and held streams back.
- **Slowing files to a fixed speed during a call.** What we did first. It wasted up to 94% of a fast line.

## Costs

- It is our own, so mistakes in it are ours too. `homes.rs` plays five kinds of home connection to measure it against.
- Those are made up. Real lines may behave in ways they do not.
