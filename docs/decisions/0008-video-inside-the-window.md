# 8. Video goes into the window past the interface

Status: chosen

## What for

Someone's screen should be watched where the chat is, with buttons over it, and fill the screen with one key. Until now it
always had a window of its own.

## Chosen

The viewer keeps decoding and drawing on the graphics card, in a thread of its own. The interface leaves a hole for it in the
window and says where that is. Windows puts the layers together: the interface, the video on top of it, and on top of that
whatever belongs above the video, such as buttons, menus and dialogs (`stage.rs`). In a window of its own the same viewer
draws into that instead, so going from one to the other does not interrupt the stream.

This takes `gpui-fast`, which is the variant of our interface toolkit that can put something between its own layers. It comes
from the same makers, has the same functions, and is built for all of the app.

## Considered

- **Handing each picture to the interface as an image.** At 1440p and 60 pictures a second that copies 880 MB a second out of
  the graphics card and back in, and the whole window is drawn again for each of them.
- **A small window without a frame, kept on top of the app's.** It cannot go under a dialog or a menu, and it trails behind
  when the app's window is moved.
- **Only in its own window**, as before. One more window to find and arrange, and no way to have the chat beside it.

## Costs

- `gpui-fast` is younger than the toolkit it stands in for. The tests of the whole app run with it.
- It makes the program between 4 and 5 MB larger.
- While a stream is on the stage, the interface has two layers instead of one, which takes a little more of the graphics
  card's memory.
- A picture that the app takes of its own window does not have the video in it. The tests ask Windows for one instead.
