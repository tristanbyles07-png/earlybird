//! Pictures opened once and kept ready to draw: people's own, and our crow.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use earlybird_core::{PictureId, ShareId};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, DevicePixels, Div, EntityId, Global, Img, ObjectFit, RenderImage, SvgSize, div, img, px,
    size,
};

use image::Frame;

use crate::app::Earlybird;
use crate::birds::drawing::{Drawing, SLEEP, sleeping};
use crate::pictures::open;

/// The crow, and a closer look at it for where it is tiny.
const CROW: &[u8] = include_bytes!("../assets/crow.png");
const SMALL_CROW: &[u8] = include_bytes!("../assets/crow-small.png");

/// Most kept ready at once, not counting what is on screen.
const MAX_READY_BYTES: usize = 256 * 1024 * 1024;
/// What was drawn less than this ago may still be on screen.
const RECENT: Duration = Duration::from_secs(10);

/// The shortest time between two steps of anything that moves. Steps due sooner are taken together.
const STEP: Duration = Duration::from_millis(30);

/// A picture ready to draw. A GIF is a row of them, each with the time it ends.
pub struct Reel(Vec<(Arc<RenderImage>, Duration)>);

impl Reel {
    /// The picture to show at a time since the start, and how long until the next one.
    fn at(&self, time: Duration) -> Option<(&Arc<RenderImage>, Duration)> {
        let length = self.0.last()?.1.as_nanos().max(1);
        let time = Duration::from_nanos((time.as_nanos() % length) as u64);
        let (picture, end) = self.0.iter().find(|(_, end)| *end > time).or(self.0.last())?;
        Some((picture, end.saturating_sub(time)))
    }

    /// How many pixels wide and high it is.
    pub fn size(&self) -> (u32, u32) {
        let size = self.0.first().map(|(picture, _)| picture.size(0));
        size.map_or((1, 1), |size| (size.width.0.max(1) as u32, size.height.0.max(1) as u32))
    }

    pub fn discard(&self, cx: &mut App) {
        for (picture, _) in &self.0 {
            cx.drop_image(picture.clone(), None);
        }
    }
}

/// What all GIFs move to. The toolkit would redraw the window at every refresh of the screen while one plays; this
/// does so only when one has a new picture to show.
pub struct Clock {
    start: Instant,
    /// When the screen will be drawn again for them.
    due: Cell<Option<Instant>>,
    /// The part of the screen being drawn now, if it is one that can be drawn alone.
    part: Cell<Option<EntityId>>,
    /// What to draw again when due. `None` is everything.
    waiting: RefCell<HashSet<Option<EntityId>>>,
    /// Whether what is drawn now does not move.
    rests: Cell<bool>,
}

impl Global for Clock {}

impl Default for Clock {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            due: Cell::default(),
            part: Cell::default(),
            waiting: RefCell::default(),
            rests: Cell::default(),
        }
    }
}

impl Clock {
    /// Draws something in a part of the screen, so that if it moves, only that part is drawn again.
    pub fn drawing<T>(
        part: EntityId,
        cx: &mut Context<Earlybird>,
        draw: impl FnOnce(&mut Context<Earlybird>) -> T,
    ) -> T {
        let before = cx.global::<Self>().part.replace(Some(part));
        let drawn = draw(cx);
        cx.global::<Self>().part.set(before);
        drawn
    }

    /// Draws something that does not move. For small faces beside what is no part of its own: all of the window would be
    /// drawn again for each of their pictures.
    pub fn resting<T>(cx: &mut Context<Earlybird>, draw: impl FnOnce(&mut Context<Earlybird>) -> T) -> T {
        let before = cx.global::<Self>().rests.replace(true);
        let drawn = draw(cx);
        cx.global::<Self>().rests.set(before);
        drawn
    }

    fn wake_in(wait: Duration, cx: &App) {
        let clock = cx.global::<Self>();
        clock.waiting.borrow_mut().insert(clock.part.get());
        let wait = wait.max(STEP);
        let due = Instant::now() + wait;
        if clock.due.get().is_some_and(|sooner| sooner <= due) {
            return;
        }
        clock.due.set(Some(due));
        cx.spawn(async move |cx| {
            cx.background_executor().timer(wait).await;
            cx.update(|cx| {
                let clock = cx.global::<Self>();
                if clock.due.get() == Some(due) {
                    clock.due.set(None);
                    let waiting = clock.waiting.take();
                    // They rest while we are in the background. Coming back draws the screen, which starts them again.
                    if cx.active_window().is_none() {
                    } else if waiting.contains(&None) {
                        cx.refresh_windows();
                    } else {
                        waiting.into_iter().flatten().for_each(|part| cx.notify(part));
                    }
                }
            })
        })
        .detach();
    }
}

/// Where a picture is drawn. It is opened at just the size it takes there, and no larger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Beside a name or a message.
    Row,
    /// The photo on a profile.
    Photo,
    /// The same for a bird as large as in the bird maker.
    Portrait,
    /// Across the top of a profile.
    Banner,
    /// In a line of text, alone on one, or in the list to pick from.
    Emoji,
    Sticker,
}

impl Spot {
    /// How wide the picture is there, in the units the screen is laid out in.
    pub fn width(self) -> f32 {
        match self {
            Self::Row => 40.,
            Self::Photo => 80.,
            Self::Portrait => 160.,
            Self::Banner => 340.,
            Self::Emoji => 48.,
            Self::Sticker => 160.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Person(PictureId),
    /// A picture, or the still of a video, that someone shared.
    Shared(ShareId),
    Crow,
    SmallCrow,
    Bird(Drawing),
    /// What rises from someone asleep, in this colour.
    Sleeping(u32),
}

enum Slot {
    Opening,
    Ready {
        picture: Arc<Reel>,
        bytes: usize,
        /// When it was last drawn.
        used: Instant,
    },
    Unusable,
}

pub struct Gallery {
    /// By what it shows and how many pixels wide it was opened.
    slots: RefCell<HashMap<(Source, u32), Slot>>,
    /// Pixels to one unit of the screen's layout.
    pub scale: f32,
}

impl Default for Gallery {
    fn default() -> Self {
        Self { slots: RefCell::default(), scale: 1. }
    }
}

impl Gallery {
    /// How many pixels wide something is on this screen.
    pub fn pixels(&self, width: f32) -> u32 {
        (width * self.scale).ceil() as u32
    }

    /// Lets go of what was drawn longest ago, if there is too much.
    fn make_room(&self, cx: &mut App) {
        let mut slots = self.slots.borrow_mut();
        let ready = slots.iter().filter_map(|(key, slot)| match slot {
            Slot::Ready { bytes, used, .. } => Some((*key, *bytes, *used)),
            _ => None,
        });
        let mut ready: Vec<_> = ready.collect();
        ready.sort_by_key(|(_, _, used)| *used);
        let mut total: usize = ready.iter().map(|(_, bytes, _)| bytes).sum();
        for (key, bytes, used) in ready {
            if total <= MAX_READY_BYTES || used.elapsed() < RECENT {
                break;
            }
            total -= bytes;
            if let Some(Slot::Ready { picture, .. }) = slots.remove(&key) {
                picture.discard(cx);
            }
        }
    }
}

/// Opens something that someone else may have made. Should it ever trip up what opens it, that must not end the program.
fn safely<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow!("it cannot be opened")))
}

/// Pictures as they are drawn, from the bytes of a file. Slow for a long GIF: keep it off the screen's thread.
pub fn ready(data: &[u8], pixels: u32) -> anyhow::Result<Arc<Reel>> {
    Ok(reel(open(data, pixels)?))
}

/// Frames as they are drawn.
pub fn reel(frames: Vec<Frame>) -> Arc<Reel> {
    let mut end = Duration::ZERO;
    let pictures = frames.into_iter().map(|frame| {
        end += Duration::from(frame.delay());
        (Arc::new(RenderImage::new(vec![frame])), end)
    });
    Arc::new(Reel(pictures.collect()))
}

/// Something that moves only once, from `since` on. Its last picture stays.
pub fn draw_once(reel: &Reel, since: Instant, cx: &App) -> Option<AnyElement> {
    let (last, end) = reel.0.last()?;
    let time = since.elapsed();
    let picture = if cx.reduce_motion() || time >= *end {
        last
    } else {
        let (picture, left) = reel.at(time)?;
        Clock::wake_in(left, cx);
        picture
    };
    Some(img(picture.clone()).size_full().object_fit(ObjectFit::Cover).into_any_element())
}

/// Fills the space it is given. `shape` rounds its corners; a GIF plays only if `moving`.
pub fn draw(reel: &Reel, moving: bool, shape: impl FnOnce(Img) -> Img, cx: &App) -> Option<AnyElement> {
    let moving = moving && !cx.global::<Clock>().rests.get();
    let picture = if moving && reel.0.len() > 1 && !cx.reduce_motion() {
        let (picture, left) = reel.at(cx.global::<Clock>().start.elapsed())?;
        Clock::wake_in(left, cx);
        picture
    } else {
        &reel.0.first()?.0
    };
    Some(shape(img(picture.clone()).size_full().object_fit(ObjectFit::Cover)).into_any_element())
}

impl Earlybird {
    /// Someone's picture, if it is here and ready. Otherwise it is opened now, and the screen drawn again once it is.
    pub fn picture(&self, id: PictureId, spot: Spot, cx: &mut Context<Self>) -> Option<Arc<Reel>> {
        let pixels = self.gallery.pixels(spot.width());
        // Not here yet: asked again when it arrives, as that draws the screen again.
        let data = || self.client.node().picture(&id).map(|data| move || ready(&data, pixels));
        self.open_once(Source::Person(id), pixels, data, cx)
    }

    /// Something that was shared, once `open` has made a picture of the file at `path`, no wider than `pixels`.
    pub fn shared_picture(
        &self,
        id: ShareId,
        pixels: u32,
        path: impl FnOnce() -> Option<PathBuf>,
        open: impl FnOnce(&Path) -> anyhow::Result<Vec<Frame>> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Reel>> {
        /// One at a time: a large photo takes much memory while it is opened.
        static TURN: Mutex<()> = Mutex::new(());
        let work = || {
            path().map(|path| {
                move || {
                    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
                    open(&path).map(reel)
                }
            })
        };
        self.open_once(Source::Shared(id), pixels, work, cx)
    }

    /// Whether that was tried and there is nothing to see.
    pub fn cannot_be_shown(&self, id: ShareId, pixels: u32) -> bool {
        matches!(self.gallery.slots.borrow().get(&(Source::Shared(id), pixels)), Some(Slot::Unusable))
    }

    /// A bird, this many pixels wide.
    pub fn drawing(&self, drawing: Drawing, pixels: u32, cx: &mut Context<Self>) -> Option<Arc<Reel>> {
        let steps = move || (drawing.steps(), drawing.high());
        self.draw_steps(Source::Bird(drawing), pixels, steps, cx)
    }

    /// The same, if it has been drawn already.
    pub fn drawn_before(&self, drawing: Drawing, pixels: u32) -> Option<Arc<Reel>> {
        match self.gallery.slots.borrow().get(&(Source::Bird(drawing), pixels)) {
            Some(Slot::Ready { picture, .. }) => Some(picture.clone()),
            _ => None,
        }
    }

    /// What rises from someone asleep.
    pub fn sleeping(&self, colour: u32, pixels: u32, cx: &mut Context<Self>) -> Option<Arc<Reel>> {
        let steps = move || (sleeping(colour), SLEEP[3] / SLEEP[2]);
        self.draw_steps(Source::Sleeping(colour), pixels, steps, cx)
    }

    /// Makes pictures of drawings, and of how high they are for their width.
    fn draw_steps(
        &self,
        source: Source,
        pixels: u32,
        steps: impl FnOnce() -> (Vec<(String, Duration)>, f32) + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Reel>> {
        let renderer = cx.svg_renderer();
        let work = move || {
            let (steps, high) = steps();
            let size = size(DevicePixels(pixels as i32), DevicePixels((pixels as f32 * high).round() as i32));
            let mut end = Duration::ZERO;
            let pictures = steps.into_iter().map(|(svg, time)| {
                end += time;
                let parsed = renderer.parse_svg(svg.as_bytes())?;
                Ok((renderer.render_parsed(&parsed, SvgSize::ExactSize(size))?, end))
            });
            Ok(Arc::new(Reel(pictures.collect::<anyhow::Result<_>>()?)))
        };
        self.open_once(source, pixels, || Some(work), cx)
    }

    /// Our logo.
    pub fn crow(&self, size: f32, cx: &mut Context<Self>) -> Div {
        let (source, data) = if size > 32. { (Source::Crow, CROW) } else { (Source::SmallCrow, SMALL_CROW) };
        let pixels = self.gallery.pixels(size);
        let picture = self.open_once(source, pixels, || Some(move || ready(data, pixels)), cx);
        div().flex_none().size(px(size)).children(picture.and_then(|picture| draw(&picture, false, |image| image, cx)))
    }

    /// `work` opens it, off the screen's thread. None, if there is nothing to open yet.
    fn open_once<W: FnOnce() -> anyhow::Result<Arc<Reel>> + Send + 'static>(
        &self,
        source: Source,
        pixels: u32,
        work: impl FnOnce() -> Option<W>,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Reel>> {
        let key = (source, pixels);
        if let Some(slot) = self.gallery.slots.borrow_mut().get_mut(&key) {
            let Slot::Ready { picture, used, .. } = slot else { return None };
            *used = Instant::now();
            return Some(picture.clone());
        }
        let work = work()?;
        self.gallery.slots.borrow_mut().insert(key, Slot::Opening);
        cx.spawn(async move |this, cx| {
            let opened = cx.background_executor().spawn(async move { safely(work) }).await;
            let _ = this.update(cx, |this, cx| {
                let slot = match opened {
                    Ok(picture) => Slot::Ready {
                        bytes: picture.0.iter().filter_map(|(one, _)| Some(one.as_bytes(0)?.len())).sum(),
                        picture,
                        used: Instant::now(),
                    },
                    Err(_) => Slot::Unusable,
                };
                this.gallery.slots.borrow_mut().insert(key, slot);
                this.gallery.make_room(cx);
                cx.notify();
            });
        })
        .detach();
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::RenderImage;
    use image::{Delay, Frame, RgbaImage};

    use super::{Arc, Reel, safely};

    #[test]
    fn a_picture_that_trips_us_up_is_only_not_shown() {
        assert_eq!(safely(|| Ok(1)).unwrap(), 1);
        assert!(safely(|| Ok([1][std::hint::black_box(9)])).is_err());
    }

    #[test]
    fn each_picture_shows_for_its_time_and_the_first_follows_the_last() {
        let ms = Duration::from_millis;
        let one = |end| {
            let frame = Frame::from_parts(RgbaImage::new(1, 1), 0, 0, Delay::from_numer_denom_ms(1, 1));
            (Arc::new(RenderImage::new(vec![frame])), ms(end))
        };
        let reel = Reel(vec![one(80), one(100), one(250)]);
        let which = |time| {
            let (picture, left) = reel.at(ms(time)).unwrap();
            (reel.0.iter().position(|(one, _)| Arc::ptr_eq(one, picture)).unwrap(), left)
        };
        assert_eq!(which(0), (0, ms(80)));
        assert_eq!(which(79), (0, ms(1)));
        assert_eq!(which(80), (1, ms(20)));
        assert_eq!(which(249), (2, ms(1)));
        assert_eq!(which(250), (0, ms(80)));
        assert_eq!(which(25_090), (1, ms(10)));
        // A still one, and one that claims to take no time, do not trip it up.
        assert!(Reel(vec![one(0)]).at(ms(5)).is_some());
        assert!(Reel(Vec::new()).at(ms(5)).is_none());
    }
}
