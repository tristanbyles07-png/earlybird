//! The page about ourselves: our name and pictures, what we are up to, and the code friends ask us with. Nobody sees any
//! of it until it is saved.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use earlybird_net::Mood;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::birds::{self, sign};
use crate::design::{corner, style};
use crate::dialogs::focus_later;
use crate::ease::Reachable;
use crate::format::colour;
use crate::gallery::{self, Reel, Spot};
use crate::model::Who;
use crate::pages::{Draft, Inside, Place, boxed, foot, head, note, part, warning};
use crate::pictures::{self, Kind};
use crate::profile::{BANNER, circle, cover, pick_file, portrait};
use crate::server::view_card;
use crate::settings::{Section, choice};
use crate::skies::sky::{self, Scenery};
use crate::skies::view::View;
use crate::status::{self, Shown};
use crate::theme::palette;
use crate::{card, friends, tray};

/// Which of the views is behind our photo, if it is one of them.
const VIEW: &str = "profile/view";

/// What happens to one of our pictures when the changes are saved.
enum Choice {
    Keep,
    Remove,
    Use { data: Vec<u8>, picture: Arc<Reel> },
    View(View),
}

struct Side {
    choice: Choice,
    /// The file picked is being made ready, which takes a moment for a long GIF.
    preparing: bool,
    work: Option<Task<()>>,
}

impl Side {
    fn new() -> Self {
        Self { choice: Choice::Keep, preparing: false, work: None }
    }

    /// `None`: no change. `Some(None)`: no picture any more.
    fn change(&self, cx: &App) -> Result<Option<Option<Vec<u8>>>> {
        Ok(match &self.choice {
            Choice::Keep => None,
            Choice::Remove => Some(None),
            Choice::Use { data, .. } => Some(Some(data.clone())),
            Choice::View(view) => Some(Some(drawn(*view, cx)?)),
        })
    }
}

/// A view as the picture that others get. It looks the same as when it is drawn on the screen.
fn drawn(view: View, cx: &App) -> Result<Vec<u8>> {
    let (width, height) = Kind::Banner.size();
    let outline = sky::written(view, sky::LOOK, Spot::Banner.width(), BANNER);
    let renderer = cx.svg_renderer();
    let parsed = renderer.parse_svg(outline.as_bytes())?;
    let size = size(DevicePixels(width as i32), DevicePixels(height as i32));
    let picture = renderer.render_parsed(&parsed, SvgSize::ExactSize(size))?;
    pictures::from_screen(picture.as_bytes(0).context("there is no picture")?, (width, height))
}

struct You {
    app: Entity<Earlybird>,
    name: Entity<InputState>,
    words: Entity<InputState>,
    game: bool,
    music: bool,
    photo: Side,
    banner: Side,
    problem: Option<SharedString>,
    draft: Draft,
    _subscriptions: [Subscription; 3],
}

/// Opens the page. `words_first`: to say what we are up to, rather than for our name.
pub fn open(app: &mut Earlybird, words_first: bool, window: &mut Window, cx: &mut Context<Earlybird>) {
    let inside =
        move |app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>| page(app, words_first, window, cx);
    app.put_page(Place::App(Section::You), inside, window, cx);
}

pub fn page(app: &mut Earlybird, words_first: bool, window: &mut Window, cx: &mut Context<Earlybird>) -> Inside {
    app.load_my_code(cx);
    let name = app.client.node().display_name().unwrap_or_default();
    let Shown { words, game, music } = status::shown(app);
    let (app, draft) = (cx.entity(), Draft::default());
    let kept = draft.clone();
    let you = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder("Your name"));
        let words = cx.new(|cx| InputState::new(window, cx).default_value(words).placeholder("Back in five minutes"));
        if words_first {
            focus_later(&words, window, cx);
        }
        // The card beside them follows what is typed.
        let typing = [&name, &words].map(|input| {
            cx.subscribe_in(input, window, |this: &mut You, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.save(window, cx),
                _ => {}
            })
        });
        let closing = cx.on_release(|this: &mut You, cx| {
            for side in [&mut this.photo, &mut this.banner] {
                discard(std::mem::replace(&mut side.choice, Choice::Keep), cx);
            }
        });
        let [one, other] = typing;
        You {
            app,
            name,
            words,
            game,
            music,
            photo: Side::new(),
            banner: Side::new(),
            problem: None,
            draft: kept,
            _subscriptions: [one, other, closing],
        }
    });
    Inside::with_foot(you, draft, |you, cx| Some(you.below(cx)), cx)
}

/// Lets go of a picture that was only shown while choosing.
fn discard(choice: Choice, cx: &mut App) {
    if let Choice::Use { picture, .. } = choice {
        // Not while a window is being drawn: the picture could not be taken out of that one.
        cx.defer(move |cx| picture.discard(cx));
    }
}

impl You {
    fn side(&mut self, kind: Kind) -> &mut Side {
        match kind {
            Kind::Photo => &mut self.photo,
            _ => &mut self.banner,
        }
    }

    fn busy(&self) -> bool {
        self.photo.preparing || self.banner.preparing
    }

    fn set(&mut self, kind: Kind, choice: Choice, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.side(kind).choice, choice);
        discard(before, cx);
        self.problem = None;
        cx.notify();
    }

    fn choose(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let picked = pick_file("Use picture", cx);
        let spot = if kind == Kind::Photo { Spot::Photo } else { Spot::Banner };
        let pixels = self.app.read(cx).gallery.pixels(spot.width());
        self.side(kind).work = Some(cx.spawn(async move |this, cx| {
            let result = match picked.await {
                Ok(None) => return,
                Ok(Some(path)) => {
                    let waiting = this.update(cx, |this, cx| {
                        this.side(kind).preparing = true;
                        cx.notify();
                    });
                    if waiting.is_err() {
                        return;
                    }
                    let prepare = async move {
                        let data = pictures::prepare(&path, kind)?;
                        let picture = gallery::ready(&data, pixels)?;
                        Ok((data, picture))
                    };
                    cx.background_executor().spawn(prepare).await
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.side(kind).preparing = false;
                match result {
                    Ok((data, picture)) => this.set(kind, Choice::Use { data, picture }, cx),
                    Err(error) => this.say(&error),
                }
                cx.notify();
            });
        }));
    }

    fn say(&mut self, error: &anyhow::Error) {
        self.problem = Some(format!("That did not work: {error:#}.").into());
    }

    fn written(&self, cx: &App) -> (String, Shown) {
        let typed = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        (typed(&self.name), Shown { words: typed(&self.words), game: self.game, music: self.music })
    }

    fn changed(&self, cx: &App) -> bool {
        let app = self.app.read(cx);
        let name = app.client.node().display_name().unwrap_or_default();
        let now = (name, status::shown(app));
        let pictures = [&self.photo, &self.banner].iter().any(|side| !matches!(side.choice, Choice::Keep));
        pictures || self.written(cx) != now
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || !self.changed(cx) {
            return;
        }
        match self.keep(window, cx) {
            Ok(()) => {
                for kind in [Kind::Photo, Kind::Banner] {
                    self.set(kind, Choice::Keep, cx);
                }
                self.draft.saved();
            }
            Err(error) => self.say(&error),
        }
        cx.notify();
    }

    fn keep(&self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let (name, shown) = self.written(cx);
        let (photo, banner) = (self.photo.change(cx)?, self.banner.change(cx)?);
        let view = match self.banner.choice {
            Choice::Keep => None,
            Choice::View(view) => Some(view.number().to_string()),
            _ => Some(String::new()),
        };
        self.app.update(cx, |app, cx| {
            app.change_profile(&name, photo.as_ref().map(Option::as_deref), banner.as_ref().map(Option::as_deref))?;
            // Whoever made a bird would not see their new photo otherwise, nor the bird once the photo is gone.
            let bird = Who::me(&app.client.node()).bird;
            if let Some((bird, photo)) = bird.zip(photo.as_ref())
                && bird.picture != photo.is_some()
            {
                app.client.set_my_bird(bird.with_picture(photo.is_some()))?;
            }
            if let Some(view) = view {
                app.client.node().set_setting(VIEW, &view)?;
            }
            app.show_others(&shown, window, cx)
        })
    }

    /// The view that is behind our photo, or would be.
    fn view(&self, who: &Who, cx: &App) -> Option<View> {
        match self.banner.choice {
            Choice::View(view) => Some(view),
            Choice::Keep => {
                who.pictures.banner?;
                let number: usize = self.app.read(cx).client.node().setting(VIEW)?.parse().ok()?;
                View::ALL.get(number).copied()
            }
            _ => None,
        }
    }

    /// Laid over a picture on the card: press it to change that picture.
    fn over(&self, kind: Kind, cx: &mut Context<Self>) -> Stateful<Div> {
        let (id, label, preparing) = match kind {
            Kind::Photo => ("photo-here", "Your photo", self.photo.preparing),
            _ => ("banner-here", "Behind your photo", self.banner.preparing),
        };
        let pencil = Icon::new(IconName::Pencil).size_5().text_color(rgb(0xFFFFFF));
        div()
            .id(id)
            .aria_label(label)
            .group(id)
            .absolute()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.bg(rgba(0x00000080)))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(kind, cx)))
            .map(|this| {
                if preparing {
                    this.bg(rgba(0x000000A0)).child(Spinner::new().color(rgb(0xFFFFFF).into()))
                } else {
                    this.child(div().invisible().group_hover(id, |s| s.visible()).child(pencil))
                }
            })
    }

    /// The buttons for one of the pictures.
    fn controls(&self, kind: Kind, has_one: bool, cx: &mut Context<Self>) -> Div {
        let (change, remove, add, take_away) = match kind {
            Kind::Photo => ("change-photo", "remove-photo", "Change photo", "Remove photo"),
            _ => ("change-banner", "remove-banner", "Use a picture of your own", "Have nothing there"),
        };
        let picture = Button::new(change).icon(Icon::new(IconName::Image)).label(add);
        let take_away = has_one.then(|| {
            let button = Button::new(remove).ghost();
            let button = match kind {
                Kind::Photo => {
                    button.icon(Icon::new(IconName::Trash)).tooltip(take_away).accessibility_label(take_away)
                }
                _ => button.label(take_away),
            };
            button.on_click(cx.listener(move |this, _, _, cx| this.set(kind, Choice::Remove, cx)))
        });
        let bird = (kind == Kind::Photo).then(|| {
            let bird = Button::new("your-bird").icon(Icon::new(IconName::Bird));
            bird.tooltip("Change your bird").accessibility_label("Change your bird").on_click(cx.listener(
                |this, _, window, cx| {
                    let place = Place::App(Section::Bird);
                    this.app.update(cx, |app, cx| app.open_page(place, window, cx));
                },
            ))
        });
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(bird)
            .child(picture.on_click(cx.listener(move |this, _, _, cx| this.choose(kind, cx))))
            .children(take_away)
    }

    /// Something others see only if we want them to.
    fn switch(
        &self,
        id: &'static str,
        (label, about): (&'static str, &'static str),
        on: bool,
        turn: fn(&mut Self, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette(cx);
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(label))
            .child(note(about, cx));
        let switch = Switch::new(id).checked(on).accessibility_label(label);
        boxed(cx).px(px(18.)).py(px(12.)).flex().items_center().gap_4().child(words).child(switch.on_click(
            cx.listener(move |this, on: &bool, _, cx| {
                turn(this, *on);
                cx.notify();
            }),
        ))
    }

    fn views(&self, chosen: Option<View>, cx: &mut Context<Self>) -> Div {
        let app = self.app.clone();
        let cards = View::ALL.into_iter().enumerate().map(|(n, view)| {
            let on = chosen == Some(view);
            let card = app.update(cx, |app, cx| view_card(app, ("you", n), view, on, false, cx));
            let name = move |window: &mut Window, cx: &mut App| Tooltip::new(view.name()).build(window, cx);
            card.tooltip(name).on_click(cx.listener(move |this, _, _, cx| {
                if !on {
                    this.set(Kind::Banner, Choice::View(view), cx);
                }
            }))
        });
        let cards: Vec<_> = cards.collect();
        // The rings are outside of what lines up with everything else.
        div().mx(px(-5.)).grid().grid_cols(3).gap(px(2.)).children(cards)
    }

    /// Our profile as others will see it, with our pictures in reach.
    fn card(
        &self,
        who: &Who,
        photo: Option<Arc<Reel>>,
        banner: Option<Arc<Reel>>,
        view: Option<View>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette(cx);
        let round = corner(8., cx);
        let behind = match view {
            Some(view) => Some(self.app.update(cx, |app, cx| {
                let scenery = Scenery::Open(view, sky::LOOK);
                app.parts.skies.show(("you-card", 0), scenery, cx)
            })),
            None => banner.and_then(|banner| cover(&banner, cx)),
        };
        let words = self.written(cx).1.words;
        let doing = if words.is_empty() { "Here now".to_owned() } else { words };
        let (size, has_photo) = (Spot::Photo.width(), photo.is_some());
        let face = self.app.update(cx, |app, cx| {
            let face = match who.bird {
                // Before there were birds, a photo was all of it.
                None if has_photo => circle(app, photo, size, true, cx),
                _ => {
                    let bird = birds::bird_of(who);
                    let shown =
                        birds::Shown { size, whole: false, over: false, moving: true, ink: style(cx).ink, sun: None };
                    app.tried(bird, photo.filter(|_| bird.picture), Mood::Here, shown, cx)
                }
            };
            face.child(sign(app.being(&who.key), size, p.panel))
        });
        // Under the photo, so that pointing at one of the two leaves the other as it is.
        let over_banner = self.over(Kind::Banner, cx).inset_0().rounded_t(round).test_support();
        let behind = div()
            .relative()
            .size_full()
            .rounded_t(round)
            .when(behind.is_none(), |this| this.bg(colour(&who.key)))
            .children(behind)
            .child(over_banner);
        let over_photo = self.over(Kind::Photo, cx).left(px(16.)).top(px(BANNER - size / 2.)).size(px(size));
        div()
            .relative()
            .w_full()
            .rounded(round)
            .bg(p.panel)
            .child(portrait(who, face, Some(behind.into_any_element()), None, cx))
            .child(div().px_4().pt_1().pb_4().text_color(p.secondary).child(doing))
            .child(over_photo.rounded_full().block_mouse_except_scroll().test_support())
            .child(div().absolute().top(px(BANNER + 12.)).right(px(12.)).child(self.controls(
                Kind::Photo,
                has_photo,
                cx,
            )))
    }

    fn code(&self, cx: &mut Context<Self>) -> Div {
        let (code, copy) = self.app.update(cx, |app, cx| (friends::my_code(app, false, cx), friends::copy_mine(app)));
        part("YOUR FRIEND CODE", cx)
            .child(boxed(cx).px_4().py(px(12.)).child(code))
            .children(copy.map(|copy| copy.w_full()))
            .child(card::buttons(&self.app, cx))
            .child(note(
                "Whoever has it can ask to be your friend. The picture is of your profile, with the code on it.",
                cx,
            ))
    }

    /// What the cross in the corner of the window does. This counts at once.
    fn closing(&self, cx: &mut Context<Self>) -> Div {
        let stays = tray::stays(&self.app.read(cx).client.node());
        let ways = [(false, "Close Earlybird"), (true, "Keep it running in the background")];
        let ways = ways.map(|(way, label)| {
            choice(("closing", usize::from(way)), label, way == stays, cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.app.update(cx, |app, cx| app.choose_stays(way, window, cx));
                    cx.notify();
                },
            ))
        });
        let about = match stays {
            false => "Nothing reaches you until you open it again. Friends' messages wait for you.",
            true => {
                "It waits by the clock as a small crow, and messages and files still reach you. Click the crow to come \
                 back, or right-click it to quit. A call ends when you close the window."
            }
        };
        part("WHEN YOU CLOSE THE WINDOW", cx)
            .child(div().flex().flex_wrap().gap_2().children(ways))
            .child(note(about, cx))
    }

    /// What stays in sight below the page.
    fn below(&self, cx: &mut Context<Self>) -> Div {
        let save = self.draft.button("save-profile", "Save", self.changed(cx));
        let save = save.when(self.busy(), |this| this.disabled(true));
        let line = div().flex().items_center().gap_4();
        let line = line.child(save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx))));
        foot(line.children(warning("picture-problem", &self.problem, cx)), cx)
    }
}

impl Render for You {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typed = self.name.read(cx).value().trim().to_owned();
        let (mut who, photo, banner) = self.app.update(cx, |app, cx| {
            let who = Who::me(&app.client.node());
            let shown = |choice: &Choice, id, spot, cx: &mut Context<Earlybird>| match choice {
                Choice::Keep => app.picture(id?, spot, cx),
                Choice::Use { picture, .. } => Some(picture.clone()),
                Choice::Remove | Choice::View(_) => None,
            };
            let photo = shown(&self.photo.choice, who.pictures.photo, Spot::Photo, cx);
            let banner = shown(&self.banner.choice, who.pictures.banner, Spot::Banner, cx);
            (who, photo, banner)
        });
        if !typed.is_empty() {
            who.name = typed.into();
        }
        let view = self.view(&who, cx);
        let has_banner = view.is_some() || banner.is_some();

        let game = self.switch(
            "show-game",
            ("Show the game I'm playing", "Found by the folder it is installed in"),
            self.game,
            |this, on| this.game = on,
            cx,
        );
        let music = self.switch(
            "show-music",
            ("Show the music I'm listening to", "From Spotify, Apple Music or iTunes, never from a browser"),
            self.music,
            |this, on| this.music = on,
            cx,
        );
        let left = div()
            .flex_1()
            .min_w(px(340.))
            .max_w(px(560.))
            .flex()
            .flex_col()
            .gap_5()
            .child(part("NAME", cx).child(Input::new(&self.name)))
            .child(part("WHAT YOU ARE UP TO, IN YOUR OWN WORDS", cx).child(Input::new(&self.words)))
            .child(div().flex().flex_col().gap_2().child(game).child(music))
            .child(self.closing(cx))
            .child(part("BEHIND YOUR PHOTO", cx).child(self.views(view, cx)).child(self.controls(
                Kind::Banner,
                has_banner,
                cx,
            )))
            .child(note(
                "Everyone on your servers gets a copy of your pictures: PNG, JPEG, WebP or GIF, cut to fit from the \
                 middle. What you are up to is seen only while you are here, and not kept on their PCs.",
                cx,
            ));
        let right = div()
            .w(px(Spot::Banner.width()))
            .flex_none()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.card(&who, photo, banner, view, cx))
            .child(self.code(cx));
        div()
            .max_w(px(980.))
            .child(head("You", "This is how your friends see you, on every server.", None, cx))
            .child(div().flex().flex_wrap().items_start().gap(px(32.)).child(left).child(right))
    }
}
