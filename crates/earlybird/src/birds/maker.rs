//! The page on which one makes the bird they go by. Nobody else sees any of it until it is saved.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use earlybird_core::{Bird, Part};
use earlybird_net::Mood;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::drawing::{BOX, CHIN, WIRE, top_of};
use super::shapes::*;
use super::{Shown, TURNS, Turning, bird_of};
use crate::app::Earlybird;
use crate::design::{corner, heading, letters};
use crate::ease::Reachable;
use crate::gallery::{self, Reel, Spot};
use crate::model::Who;
use crate::pages::{self, Draft, Inside, foot, head, note, warning};
use crate::pictures::{self, Kind as Purpose};
use crate::profile::pick_file;
use crate::settings::choice;
use crate::skies::sky::{self, Scenery};
use crate::skies::view::View;
use crate::skies::wire::strand;
use crate::theme::palette;

/// What there is to choose, in the order it is shown, and what each is called.
const ROWS: [(Part, &str); 13] = [
    (Part::Kind, "Bird"),
    (Part::Colour, "Colour"),
    (Part::Hat, "Hat"),
    (Part::Glasses, "Glasses"),
    (Part::Extra, "Extras"),
    (Part::Feathers, "Feathers on top"),
    (Part::Feet, "Feet"),
    (Part::Eyes, "Eyes"),
    (Part::Beak, "Beak"),
    (Part::Markings, "Markings"),
    (Part::EyeColour, "Eye colour"),
    (Part::FeatherColour, "Colour of the feathers on top"),
    (Part::BeakColour, "Colour of the beak and feet"),
];
/// How large one of the pictures to choose from is, and the bird in it. One of the feet shows more of less.
const CELL: f32 = 72.;
const HEAD: f32 = 52.;
const FEET: f32 = 100.;
/// How much room there is above a hat and below a chin.
const CLEAR: f32 = 12.;
/// All the colours for one part fit beside each other.
pub const DOT: f32 = 32.;
/// How large the bird itself is, and the column it is in.
const LARGE: f32 = 200.;
const STAND: f32 = 300.;
/// The same where there is little room.
const SMALL: f32 = 100.;
/// The least room for the choices to be beside the bird rather than below it.
const BESIDE: f32 = STAND + 28. + 300.;

const MOODS: [(Mood, &str); 3] = [(Mood::Here, "Online"), (Mood::Away, "Away"), (Mood::Busy, "Do not disturb")];

/// What the choices for a part are called, and the colour of each if that is what one chooses.
fn choices(part: Part) -> Vec<(&'static str, Option<u32>)> {
    let plain = |names: Vec<&'static str>| names.into_iter().map(|name| (name, None)).collect();
    match part {
        Part::Kind => plain(KINDS.iter().map(|kind| kind.name).collect()),
        Part::Hat => plain(HATS.iter().map(|hat| hat.name).collect()),
        Part::Glasses => plain(GLASSES.iter().map(|glasses| glasses.name).collect()),
        Part::Extra => plain(EXTRAS.iter().map(|extra| extra.name).collect()),
        Part::Feathers => plain(FEATHERS.iter().map(|feathers| feathers.0).collect()),
        Part::Feet => plain(super::shapes::FEET.iter().map(|feet| feet.name).collect()),
        Part::Eyes => plain(EYES.iter().map(|eyes| eyes.name).collect()),
        Part::Beak => plain(BEAKS.iter().map(|beak| beak.0).collect()),
        Part::Markings => plain(MARKS.iter().map(|mark| mark.name).collect()),
        Part::Colour => COLOURS.to_vec(),
        Part::FeatherColour => FEATHER_COLOURS.to_vec(),
        Part::BeakColour => BEAK_COLOURS.to_vec(),
        Part::EyeColour => EYE_COLOURS.to_vec(),
    }
}

/// Whether choosing that would change anything one sees.
fn is_seen(part: Part, bird: &Bird, photo: bool) -> bool {
    match part {
        Part::EyeColour => !photo && EYES.get(bird.get(Part::Eyes)).is_some_and(|eyes| eyes.iris),
        // A photo has a face of its own.
        Part::Glasses | Part::Eyes | Part::Beak | Part::Markings => !photo,
        _ => true,
    }
}

/// The bird once something else is chosen for a part. Another kind comes as it is by itself, but keeps what it wears.
fn picked(bird: Bird, part: Part, number: usize) -> Bird {
    let bird = bird.with(part, number);
    if part != Part::Kind {
        return bird;
    }
    let own = [
        Part::Colour,
        Part::Feathers,
        Part::FeatherColour,
        Part::Eyes,
        Part::EyeColour,
        Part::Beak,
        Part::BeakColour,
        Part::Markings,
    ];
    own.into_iter().fold(bird, |bird, part| bird.with(part, 0))
}

/// A bird that nobody chose. `chance` gives a number below the one it is given. Most have little on them, as they would
/// all look the same with everything at once.
fn surprise(before: Bird, mut chance: impl FnMut(usize) -> usize) -> Bird {
    let kind = chance(KINDS.len());
    let mut bird = picked(before, Part::Kind, kind);
    // Out of how many birds one has something else than what comes by itself.
    let odds = [
        (Part::Colour, 2),
        (Part::Hat, 2),
        (Part::Glasses, 3),
        (Part::Extra, 3),
        (Part::Feathers, 3),
        (Part::Feet, 2),
        (Part::Markings, 3),
        (Part::FeatherColour, 2),
    ];
    for (part, one_in) in odds {
        let other = if chance(one_in) == 0 { 1 + chance(choices(part).len() - 1) } else { 0 };
        bird = bird.with(part, other);
    }
    bird
}

/// A picture that was picked and not saved yet, as it is kept and as it is drawn.
type Picked = (Vec<u8>, Arc<Reel>);

struct Maker {
    app: Entity<Earlybird>,
    bird: Bird,
    /// The last one of which every picture was ready. It stays until those of another one are, so that nothing blinks.
    drawn: Bird,
    /// How it is looked at.
    mood: Mood,
    turn: Turning,
    photo: Option<Picked>,
    preparing: bool,
    work: Option<Task<()>>,
    problem: Option<SharedString>,
    draft: Draft,
    scroll: ScrollHandle,
    _closing: Subscription,
}

pub fn page(app: &Earlybird, cx: &mut Context<Earlybird>) -> Inside {
    let bird = bird_of(&Who::me(&app.client.node()));
    let (app, draft) = (cx.entity(), Draft::default());
    let kept = draft.clone();
    let maker = cx.new(|cx| Maker {
        app,
        bird,
        drawn: bird,
        mood: Mood::Here,
        turn: (Mood::Here, None),
        photo: None,
        preparing: false,
        work: None,
        problem: None,
        draft: kept,
        scroll: ScrollHandle::new(),
        _closing: cx.on_release(|this: &mut Maker, cx| let_go(this.photo.take(), cx)),
    });
    Inside::with_foot(maker, draft, |maker, cx| Some(maker.below(cx)), cx).filling()
}

/// Lets go of a picture that was only shown while choosing.
fn let_go(photo: Option<Picked>, cx: &mut App) {
    if let Some((_, picture)) = photo {
        // Not while a window is being drawn: the picture could not be taken out of that one.
        cx.defer(move |cx| picture.discard(cx));
    }
}

impl Maker {
    fn before(&self, cx: &App) -> Bird {
        bird_of(&Who::me(&self.app.read(cx).client.node()))
    }

    fn has_photo(&self, cx: &App) -> bool {
        self.photo.is_some() || self.app.read(cx).client.node().my_pictures().photo.is_some()
    }

    fn changed(&self, cx: &App) -> bool {
        self.photo.is_some() || self.bird != self.before(cx)
    }

    fn choose(&mut self, bird: Bird, cx: &mut Context<Self>) {
        self.bird = bird;
        self.problem = None;
        cx.notify();
    }

    fn look_at(&mut self, mood: Mood, cx: &mut Context<Self>) {
        if mood != self.mood {
            self.turn = (self.mood, Some(Instant::now()));
            self.mood = mood;
            cx.notify();
        }
    }

    /// Asks for a picture, which is the face from then on.
    fn choose_photo(&mut self, cx: &mut Context<Self>) {
        let picked = pick_file("Use picture", cx);
        let pixels = self.app.read(cx).gallery.pixels(Spot::Portrait.width());
        self.work = Some(cx.spawn(async move |this, cx| {
            let result = match picked.await {
                Ok(None) => return,
                Ok(Some(path)) => {
                    let waiting = this.update(cx, |this, cx| {
                        this.preparing = true;
                        cx.notify();
                    });
                    if waiting.is_err() {
                        return;
                    }
                    let prepare = async move {
                        let data = pictures::prepare(&path, Purpose::Photo)?;
                        let picture = gallery::ready(&data, pixels)?;
                        Ok((data, picture))
                    };
                    cx.background_executor().spawn(prepare).await
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.preparing = false;
                match result {
                    Ok(photo) => {
                        let_go(this.photo.replace(photo), cx);
                        this.choose(this.bird.with_picture(true), cx);
                    }
                    Err(error) => this.say(&error),
                }
                cx.notify();
            });
        }));
    }

    fn say(&mut self, error: &anyhow::Error) {
        self.problem = Some(format!("That did not work: {error:#}.").into());
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preparing || !self.changed(cx) {
            return;
        }
        // Without a picture there is nothing else to be seen by.
        let bird = self.bird.with_picture(self.bird.picture && self.has_photo(cx));
        let data = self.photo.as_ref().map(|(data, _)| data.as_slice());
        let result = self.app.update(cx, |app, cx| -> Result<()> {
            if data.is_some() {
                let name = app.client.node().display_name().unwrap_or_default();
                app.change_profile(&name, data.map(Some), None)?;
            }
            app.client.set_my_bird(bird)?;
            app.report(Ok(()), window, cx);
            Ok(())
        });
        match result {
            Ok(()) => {
                let_go(self.photo.take(), cx);
                self.bird = bird;
                self.draft.saved();
            }
            Err(error) => self.say(&error),
        }
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let_go(self.photo.take(), cx);
        self.draft.start_over();
        self.choose(self.before(cx), cx);
    }

    /// What stays in sight below the page.
    fn below(&self, cx: &mut Context<Self>) -> Div {
        let changed = self.changed(cx);
        let save = self.draft.button("save-bird", "Save", changed);
        let save = save.when(self.preparing, |this| this.disabled(true));
        let undo = Button::new("undo-bird").ghost().label("Undo");
        let surprise_me = Button::new("surprise").icon(Icon::new(IconName::Dices)).label("Surprise me");
        let crow = Button::new("back-to-crow").label("Back to the crow");
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx))))
            .children(changed.then(|| undo.on_click(cx.listener(|this, _, _, cx| this.undo(cx)))))
            .child(div().flex_1())
            .children(warning("bird-problem", &self.problem, cx))
            .child(surprise_me.on_click(cx.listener(|this, _, _, cx| {
                let chance = |below: usize| (RandomState::new().build_hasher().finish() % below as u64) as usize;
                this.choose(surprise(this.bird, chance), cx);
            })))
            .child(crow.on_click(cx.listener(|this, _, _, cx| {
                let me = this.app.read(cx).client.node().me();
                this.choose(super::given(&me).with_picture(this.bird.picture), cx);
            })));
        foot(line, cx)
    }

    /// The bird as it is now on its wire, and how it looks when one cannot be reached.
    fn stand(&self, photo: Option<&Arc<Reel>>, name: SharedString, large: bool, cx: &mut Context<Self>) -> Div {
        let ink: Hsla = white();
        let (mood, bird) = (self.mood, self.drawn);
        let size = if large { LARGE } else { SMALL };
        let turn = (self.turn.0, self.turn.1.filter(|since| since.elapsed() < TURNS));
        let round = corner(12., cx);
        let (sky, whole, heads) = self.app.update(cx, |app, cx| {
            let sky = app.parts.skies.show(
                ("maker", 0),
                Scenery::Open(View::Hills, if large { sky::STAND } else { sky::LOOK }),
                cx,
            );
            let shown =
                Shown { size, whole: true, over: true, moving: true, ink, sun: Some(View::Hills.colours().sun) };
            let whole = app.any_bird(bird, photo.cloned(), mood, turn, shown, cx);
            let shown = Shown { size: HEAD, whole: false, over: false, moving: false, ink, sun: None };
            (sky, whole, MOODS.map(|(mood, _)| app.tried(bird, photo.cloned(), mood, shown, cx)))
        });
        // The wire goes right below its toes.
        let wire = size * WIRE / BOX;
        let sag = if large { 9. } else { 5. };
        let perch = div()
            .relative()
            .w_full()
            .h(px(wire + sag + 8.))
            .child(div().absolute().left_0().right_0().top(px(wire - sag)).h(px(2. * sag + 4.)).child(strand(sag, ink)))
            .child(div().absolute().left_0().right_0().top_0().flex().justify_center().child(whole));
        let looks = MOODS.into_iter().zip(heads).enumerate().map(|(n, ((one, label), face))| {
            let on = one == mood;
            div()
                .id(("look", n))
                .aria_label(if on { format!("Look at it: {label}, chosen") } else { format!("Look at it: {label}") })
                .test_support()
                .flex_1()
                .min_w_0()
                .pt(px(12.))
                .pb(px(7.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .rounded(corner(8., cx))
                .cursor_pointer()
                .reachable(cx)
                .when(on, |this| this.bg(rgba(0xFFFFFF2E)))
                .hover(|s| s.bg(rgba(0xFFFFFF3D)))
                .on_click(cx.listener(move |this, _, _, cx| this.look_at(one, cx)))
                .child(face)
                .child(div().text_size(px(12.5)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD).child(label))
        });
        let looks: Vec<_> = looks.collect();
        let looks = div().p(px(8.)).flex().gap(px(4.)).children(looks);
        let title = heading(if large { 26. } else { 20. }, cx).text_color(ink).max_w_full().truncate().child(name);
        let stand = div().relative().flex_none().rounded(round).overflow_hidden().text_color(ink).child(sky);
        if large {
            let above = div().px(px(16.)).pt(px(20.)).flex().justify_center().child(title);
            let inside = div().relative().size_full().flex().flex_col().child(above);
            // What it wears reaches above it.
            let inside = inside.child(div().flex_1().min_h(px(66.))).child(perch).child(div().flex_1()).child(looks);
            stand.w(px(STAND)).h_full().max_h(px(560.)).child(inside)
        } else {
            let perch = div().w(px(170.)).flex_none().pt(px(36.)).child(perch);
            let beside = div().flex_1().min_w_0().h_full().flex().flex_col().justify_between();
            let beside = beside.child(div().px(px(12.)).pt(px(14.)).child(title)).child(looks);
            stand.w_full().h(px(170.)).child(div().relative().size_full().flex().child(perch).child(beside))
        }
    }

    /// Whether friends see the bird or the photo.
    fn seen_as(&self, has_photo: bool, cx: &mut Context<Self>) -> Div {
        let picture = self.bird.picture;
        let ways = [(false, "Your bird"), (true, "Your picture")].map(|(way, label)| {
            choice(("seen-as", usize::from(way)), label, way == picture, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.choose(this.bird.with_picture(way), cx);
                    if way && !this.has_photo(cx) {
                        this.choose_photo(cx);
                    }
                },
            ))
        });
        let label = if has_photo { "Choose another picture" } else { "Choose a picture from this PC" };
        let pick = Button::new("bird-photo").icon(Icon::new(IconName::Image)).label(label).loading(self.preparing);
        let pick = pick.on_click(cx.listener(|this, _, _, cx| this.choose_photo(cx)));
        let about = match has_photo {
            true => "It keeps the feathers and feet, so it still sits on the wire.",
            false => "Until you choose one, friends see your bird.",
        };
        row_of("Friends see you as", None, cx)
            .child(div().flex().flex_wrap().gap_2().children(ways).children(picture.then_some(pick)))
            .children(picture.then(|| note(about, cx)))
    }

    /// One thing to choose, with a picture of each choice.
    fn row(&self, (part, label): (Part, &'static str), photo: Option<&Arc<Reel>>, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let (chosen, all) = (self.bird.get(part), choices(part));
        let name = all.get(chosen).map_or("", |(name, _)| name);
        let dots = matches!(part, Part::Colour | Part::EyeColour | Part::FeatherColour | Part::BeakColour);
        let size = if dots { DOT } else { CELL };
        let round = if dots { DOT / 2. } else { 18. };
        // With a tall hat among them, all of them are higher, and the heads stay in line.
        let tops = (0..all.len()).map(|n| top_of(&picked(self.drawn, part, n)));
        let (unit, top) = (HEAD / BOX, tops.fold(f32::MAX, f32::min));
        let tall = (CHIN - top) * unit;
        let high = if dots || part == Part::Feet { size } else { size.max(tall + 2. * CLEAR) };
        let cells = all.into_iter().enumerate().map(|(n, (name, colour))| {
            let on = n == chosen;
            let inside = div().relative().w(px(size)).h(px(high)).rounded(px(round)).overflow_hidden();
            let inside = match colour {
                // Some are as dark as the page, or as bright.
                Some(colour) => inside.bg(rgb(colour)).border_1().border_color(p.muted.opacity(0.45)),
                // It has its own colour by itself.
                None if dots => {
                    let auto = Icon::new(IconName::Bird).size(px(20.)).text_color(p.secondary);
                    inside.bg(p.surface).flex().items_center().justify_center().child(auto)
                }
                None => {
                    let whole = part == Part::Feet;
                    let shown = thumb(whole, p.secondary);
                    let bird = picked(self.drawn, part, n);
                    let bird = self.app.update(cx, |app, cx| app.tried(bird, photo.cloned(), Mood::Here, shown, cx));
                    let place = div().absolute();
                    let place = if whole {
                        place.left(px((CELL - FEET) / 2.)).bottom(px(4.))
                    } else {
                        place.left(px((CELL - HEAD) / 2.)).top(px((high - tall) / 2. - top * unit))
                    };
                    inside.bg(p.surface).child(place.child(bird))
                }
            };
            ringed((label, n), format!("{label}: {name}"), on, round, cx)
                .test_support()
                .on_click(cx.listener(move |this, _, _, cx| this.choose(picked(this.bird, part, n), cx)))
                .child(inside)
        });
        let cells: Vec<_> = cells.collect();
        row_of(label, Some(name), cx).child(rings(cells))
    }
}

/// How a bird is drawn to choose from.
fn thumb(whole: bool, ink: Hsla) -> Shown {
    Shown { size: if whole { FEET } else { HEAD }, whole, over: true, moving: false, ink, sun: None }
}

/// Around one of the pictures or colours to choose from: a ring if it is the one chosen. `round`: its own corners.
pub fn ringed(id: impl Into<ElementId>, label: String, on: bool, round: f32, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .aria_label(format!("{label}{}", if on { ", chosen" } else { "" }))
        .p(px(3.))
        .rounded(px(round + 6.))
        .border(px(3.))
        .border_color(if on { palette(cx).accent } else { transparent_black() })
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.opacity(0.9))
}

/// Several of them. The rings are outside of what lines up with everything else.
pub fn rings(cells: Vec<impl IntoElement>) -> Div {
    div().mx(px(-6.)).flex().flex_wrap().gap(px(1.)).children(cells)
}

/// The words above something to choose, with what was chosen beside them.
pub fn row_of(label: &'static str, chosen: Option<&'static str>, cx: &App) -> Div {
    let p = palette(cx);
    let words = div()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .child(div().font_weight(FontWeight::BOLD).text_color(p.bright).child(label))
        .children(chosen.map(|name| div().text_size(letters(14., cx)).text_color(p.secondary).child(name)));
    div().flex().flex_col().gap(px(8.)).child(words)
}

impl Render for Maker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (bird, mood) = (self.bird, self.mood);
        let (name, kept) = {
            let me = Who::me(&self.app.read(cx).client.node());
            (me.name, me.pictures.photo)
        };
        let has_photo = self.photo.is_some() || kept.is_some();
        let as_photo = bird.picture && has_photo;
        let rows = |bird: Bird| ROWS.into_iter().filter(move |(part, _)| is_seen(*part, &bird, as_photo));
        let muted = palette(cx).secondary;
        let (ready, room, photo) = self.app.update(cx, |app, cx| {
            // All of them are asked for at once.
            let mut ready = true;
            for (part, _) in rows(bird) {
                if matches!(part, Part::Colour | Part::EyeColour | Part::FeatherColour | Part::BeakColour) {
                    continue;
                }
                let shown = thumb(part == Part::Feet, muted);
                for n in 0..choices(part).len() {
                    ready &= app.is_drawn(picked(bird, part, n), as_photo, Mood::Here, shown, cx);
                }
            }
            let large = Shown { size: LARGE, sun: Some(View::Hills.colours().sun), ..thumb(true, white()) };
            ready &= app.is_drawn(bird, as_photo, mood, large, cx);
            let photo = kept.filter(|_| self.photo.is_none()).and_then(|id| app.picture(id, Spot::Portrait, cx));
            (ready, (pages::room(app), app.room.height.as_f32()), photo)
        });
        let as_photo = as_photo.then(|| self.photo.as_ref().map(|(_, picture)| picture.clone()).or(photo)).flatten();
        if ready {
            self.drawn = bird;
        }
        // Low windows have no room for a large one either.
        let beside = room.0 >= BESIDE && room.1 >= 620.;
        let stand = self.stand(as_photo.as_ref(), name, beside, cx);
        let seen_as = self.seen_as(has_photo, cx);
        let shown: Vec<_> = rows(self.drawn).collect();
        let shown = shown.into_iter().map(|row| self.row(row, as_photo.as_ref(), cx));
        let shown: Vec<_> = shown.collect();
        let list = div()
            .id("bird-parts")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            // The rings reach a little outside of the rows.
            .px(px(6.))
            .pb(px(24.))
            .child(div().flex().flex_col().gap(px(22.)).child(seen_as).children(shown));
        let about = "The one your friends see, on every server. In a call it sits on the wire with theirs.";
        let page = div().size_full().max_w(px(1100.)).flex().flex_col();
        if beside {
            let page = page.child(head("Your bird", about, None, cx).flex_none());
            page.child(div().flex_1().min_h_0().flex().gap(px(22.)).child(stand).child(list.h_full()))
        } else {
            page.gap(px(16.)).child(stand).child(list)
        }
    }
}

#[cfg(test)]
mod tests {
    use earlybird_core::{Bird, Part};

    use super::{choices, is_seen, picked, surprise};

    #[test]
    fn another_kind_comes_as_it_is_but_keeps_what_it_wears() {
        let mine = Bird::default().with(Part::Hat, 3).with(Part::Colour, 4).with(Part::Beak, 2).with_picture(true);
        let mine = mine.with(Part::Eyes, 5).with(Part::EyeColour, 3);
        let owl = picked(mine, Part::Kind, 1);
        assert_eq!((owl.get(Part::Kind), owl.get(Part::Hat), owl.picture), (1, 3, true));
        assert_eq!([Part::Colour, Part::Beak, Part::Eyes, Part::EyeColour].map(|part| owl.get(part)), [0; 4]);
        // Anything else leaves the rest alone.
        assert_eq!(picked(owl, Part::Colour, 2), owl.with(Part::Colour, 2));
    }

    #[test]
    fn one_can_only_choose_what_is_seen() {
        let crow = Bird::default();
        assert!(is_seen(Part::EyeColour, &crow, false) && !is_seen(Part::EyeColour, &crow.with(Part::Eyes, 1), false));
        assert!(is_seen(Part::Hat, &crow, true) && !is_seen(Part::Glasses, &crow, true));
    }

    #[test]
    fn a_surprise_is_always_a_bird_that_we_know() {
        for seed in 0..500 {
            let mut state = seed;
            let bird = surprise(Bird::default().with_picture(true), |below| {
                state = (state * 1_103_515_245 + 12_345) % 2_147_483_648;
                state / 7 % below
            });
            assert!(bird.picture, "it does not take the photo away");
            for part in [Part::Kind, Part::Colour, Part::Hat, Part::Extra, Part::Feathers, Part::Feet, Part::Eyes] {
                assert!(bird.get(part) < choices(part).len());
            }
        }
    }
}
