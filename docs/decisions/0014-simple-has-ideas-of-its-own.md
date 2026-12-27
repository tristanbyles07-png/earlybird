# 14. Simple has ideas of its own

Status: chosen

## What for

[Decision 10](0010-two-designs.md) kept the first window as Simple, for those who prefer it plain. It still looked much like
other chat apps, and it was asked to think outside of that box.

## Chosen

Three ideas were drawn, and all three were wanted. Each is for a moment of its own, so that they are one look and not three:

- **Home is what is new.** Everything unread, place by place, to answer right there.
- **One conversation is one line.** It has the window to itself. The line one writes in also goes to other places: what is
  written is compared with their names. Enter always sends, and only Tab or the arrow keys go somewhere, so that no message
  is lost to a place of that name.
- **More than one are side by side.** Each column is an `Earlybird` of its own, as a window of its own is
  (`popout.rs`). What is written, read and answered in one is kept apart from the others without any new state.

A server can have a colour, and its conversations then fill the window with it (`Palette::page_of`). The colours of words are worked
out from it until they are easy to read. A part of the window is drawn in colours of its own with `theme::within` and
`theme::coloured`, so that what is in it need not know. Each `Part` keeps the colours it was placed in, as it is also drawn
again by itself, without anything around it.

All servers had their colours in 0.4.0. That was more than people wanted, so now it takes a switch in Settings, and
everything has the colours of the theme until then.

The list of servers and channels comes when asked for. Whoever wants it to stay has it stay with one click. With "Words and buttons stand out more", there are no colours of servers.

## Considered

- **One of the three alone.** Each is weak where another is strong: one line shows nothing of what goes on elsewhere, and
  columns are much for one conversation.
- **Three looks to choose from.** Three times what decision 10 costs.
- **A key before the name of a place**, such as `/`. Safer, but nobody finds it.

## Costs

- What is written is looked at on every key. A test counts that typing still draws neither the lists nor the messages.
- Most tests of the whole app are about what is in the list, and run with it kept open. `tests/simple.rs` has the look as it
  comes.
