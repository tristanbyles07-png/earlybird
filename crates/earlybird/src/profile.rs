//! People as they are shown: their photo, their profile, and the place to change our own.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use earlybird_core::{EventId, Key, Node, Pictures, Power, Rank, Role, ServerId, Standing, now_ms};
use earlybird_net::Client;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::format::{colour, hex, initials};
use crate::gallery::{self, Reel, Spot, draw};
use crate::model::Who;
use crate::pictures::{self, Kind};
use crate::roles::{self, tinted};
use crate::theme::palette;
use crate::{dialogs, friends, status, volume};

/// The parts of a profile: how high the banner is, and the gap cut around the photo.
const BANNER: f32 = 120.;
const RING: f32 = 6.;

/// What the pointer is on. A photo that moves does so only while its owner is pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointed {
    Me,
    Member(Key),
    Message(EventId),
    /// The buttons that appear over a message.
    Tools(EventId),
}

/// Someone we know, or have met in a call with guests.
pub fn known(client: &Client, node: &Node, server: Option<ServerId>, key: &Key) -> Option<Who> {
    Who::find(node, server, key).or_else(|| {
        let name = client.guest_name(key)?.into();
        Some(Who { key: *key, name, pictures: Pictures::default(), tint: None })
    })
}

impl Earlybird {
    pub fn point(&mut self, at: Pointed, over: bool, cx: &mut Context<Self>) {
        let now = if over { Some(at) } else { self.pointed.filter(|before| *before != at) };
        if now != self.pointed {
            let before = std::mem::replace(&mut self.pointed, now);
            for what in before.into_iter().chain(now) {
                self.parts.redraw(what, cx);
            }
            // The friends page is not a part of its own.
            if self.server.is_none() {
                cx.notify();
            }
        }
    }
}

fn circle(picture: Option<Arc<Reel>>, who: &Who, size: f32, moving: bool, cx: &App) -> Div {
    let circle = div().flex_none().size(px(size)).rounded_full();
    match picture {
        Some(picture) => circle.children(draw(&picture, moving, |image| image.rounded_full(), cx)),
        None => circle
            .flex()
            .items_center()
            .justify_center()
            .bg(colour(&who.key))
            .text_color(rgb(0xFFFFFF))
            .text_size(px(size * 0.4))
            .line_height(px(size))
            .font_weight(FontWeight::SEMIBOLD)
            .child(initials(&who.name)),
    }
}

/// Someone's photo, or their initials until they have one.
pub fn face(app: &Earlybird, who: &Who, size: f32, moving: bool, cx: &mut Context<Earlybird>) -> Div {
    let spot = if size > Spot::Row.width() { Spot::Photo } else { Spot::Row };
    let picture = who.pictures.photo.and_then(|id| app.picture(id, spot, cx));
    circle(picture, who, size, moving || app.always_move, cx)
}

/// Whether someone is here, on the edge of their photo. `behind` is the colour around it.
pub fn light(online: bool, size: f32, behind: Hsla, cx: &App) -> Div {
    let p = palette(cx);
    let (dot, ring, inset) = if size > Spot::Row.width() { (16., 6., 4.) } else { (10., 3., 0.) };
    let hole = div().size(px(dot / 2.)).rounded_full().bg(behind);
    div().absolute().bottom(px(inset - ring)).right(px(inset - ring)).p(px(ring)).rounded_full().bg(behind).child(
        div()
            .size(px(dot))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if online { p.online } else { p.muted })
            .when(!online, |this| this.child(hole)),
    )
}

/// The owner's crown or an admin's shield. Goes inside something with an id of its own.
pub fn badge(rank: Option<Rank>, cx: &App) -> Option<AnyElement> {
    let p = palette(cx);
    let (icon, colour, name) = match rank? {
        Rank::Owner => (IconName::Crown, p.gold, "Owner"),
        Rank::Admin => (IconName::ShieldCheck, p.accent, "Admin"),
        Rank::Member => return None,
    };
    let icon = Icon::new(icon).size(px(14.)).text_color(colour);
    let tip = move |window: &mut Window, cx: &mut App| Tooltip::new(name).build(window, cx);
    Some(div().id("rank").flex_none().tooltip(tip).child(icon).into_any_element())
}

pub fn small_heading(text: impl Into<SharedString>, cx: &App) -> Div {
    let color = palette(cx).secondary;
    div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(text.into())
}

/// The top of a profile: the banner, the photo over its edge, and the name.
fn portrait(
    who: &Who,
    photo: Option<Arc<Reel>>,
    banner: Option<Arc<Reel>>,
    online: bool,
    rank: Option<Rank>,
    cx: &App,
) -> Div {
    let p = palette(cx);
    let size = Spot::Photo.width();
    let cover = div().w_full().h(px(BANNER)).rounded_t(px(8.));
    let cover = match banner {
        Some(picture) => cover.children(draw(&picture, true, |image| image.rounded_t(px(8.)), cx)),
        None => cover.bg(colour(&who.key)),
    };
    div()
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .child(cover)
        .child(
            div()
                .absolute()
                .left(px(16. - RING))
                .top(px(BANNER - size / 2. - RING))
                .p(px(RING))
                .rounded_full()
                .bg(p.panel)
                .child(circle(photo, who, size, true, cx).relative().child(light(online, size, p.panel, cx))),
        )
        .child(
            div()
                .px_4()
                .pt(px(size / 2. + RING + 6.))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(20.))
                        .line_height(px(26.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.bright)
                        .child(tinted(&who.name, who.tint, cx)),
                )
                .children(badge(rank, cx)),
        )
}

/// The box on a profile that holds everything below the name.
fn details(cx: &App) -> Div {
    let p = palette(cx);
    div().m_4().mt_3().p_3().flex().flex_col().gap_3().rounded(px(8.)).bg(p.elevated).text_size(px(13.))
}

/// Opens someone's profile, with what an admin can do about them. Ours leads to where it is changed.
pub fn show(app: &Earlybird, key: Key, server: Option<ServerId>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let who = known(&app.client, &app.client.node(), server, &key);
    let volumes = who.and_then(|who| volume::panel(app, key, &who.name, cx));
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let card = app.update(cx, |app, cx| card(app, key, server, volumes.clone(), cx));
        dialog.p_0().w(px(Spot::Banner.width())).border_0().bg(palette(cx).panel).close_button(false).child(card)
    });
}

pub fn card(
    app: &Earlybird,
    key: Key,
    server: Option<ServerId>,
    volumes: Option<Entity<volume::Panel>>,
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let p = palette(cx);
    let (who, mine, place, rank, my_rank, standing, in_touch, held, may_give, may_remove, owners) = {
        let node = app.client.node();
        let state = server.and_then(|id| node.server(&id));
        let rank = state.and_then(|s| s.rank_of(&key));
        let place = state.filter(|s| rank.is_some() && node.talk(&s.id).is_none()).map(|s| s.name.clone());
        let my_rank = server.and_then(|id| roles::my_rank(&node, app.sight, &id));
        let held: Vec<Role> = state.map_or_else(Vec::new, |s| s.roles_of(&key, now_ms()).cloned().collect());
        let may_give = state.is_some_and(|s| roles::may(&node, app.sight, &s.id, Power::Roles));
        let may_remove = state.is_some_and(|s| {
            roles::may(&node, app.sight, &s.id, Power::People) && s.may_remove(&node.me(), &key, now_ms())
        });
        let owners = state.map_or(0, |s| s.owners());
        let standing = node.friend(&key).map(|friend| friend.standing.clone());
        let in_touch = node.people().contains(&key);
        let who = known(&app.client, &node, server, &key).map(|who| {
            // Ours has no colour by itself: it is the server that gives it.
            let tint = state.and_then(|s| roles::tint_of(s, &key));
            Who { tint: who.tint.or(tint), ..who }
        });
        let mine = key == node.me();
        (who, mine, place, rank, my_rank, standing, in_touch, held, may_give, may_remove, owners)
    };
    let Some(who) = who else {
        return div().p_4().text_color(p.secondary).child("You are no longer in touch.").into_any_element();
    };
    let online = mine || app.client.is_online(&key);
    let photo = who.pictures.photo.and_then(|id| app.picture(id, Spot::Photo, cx));
    let banner = who.pictures.banner.and_then(|id| app.picture(id, Spot::Banner, cx));

    let status = app.client.status_of(&key);
    let doing = [
        Some(status.words).filter(|words| !words.is_empty()),
        status.playing.map(|game| format!("Playing {game}")),
        status.listening.map(|song| format!("Listening to {song}")),
    ];

    let mut actions = Vec::new();
    if mine {
        actions.push(
            Button::new("edit-profile").primary().icon(Icon::new(IconName::Pencil)).label("Edit profile").on_click(
                cx.listener(|app, _, window, cx| {
                    window.close_dialog(cx);
                    edit(app, window, cx);
                }),
            ),
        );
        actions.push(Button::new("set-status").label("Set status").on_click(cx.listener(|app, _, window, cx| {
            window.close_dialog(cx);
            status::edit(app, window, cx);
        })));
    }
    if !mine && in_touch {
        actions.push(
            Button::new("message")
                .primary()
                .small()
                .icon(Icon::new(IconName::MessageCircle))
                .label("Message")
                .on_click(cx.listener(move |app, _, window, cx| {
                    window.close_dialog(cx);
                    app.message(key, window, cx);
                })),
        );
    }
    if !mine && (in_touch || standing.is_some()) {
        let button = |id| Button::new(id).small();
        actions.push(match standing {
            None => button("add-friend")
                .icon(Icon::new(IconName::UserPlus))
                .label("Add friend")
                .on_click(cx.listener(move |app, _, window, cx| app.ask_member(key, window, cx))),
            Some(Standing::Asked { .. }) => button("take-back")
                .label("Cancel friend request")
                .on_click(cx.listener(move |app, _, window, cx| app.end_friendship(key, window, cx))),
            Some(Standing::Asking | Standing::Ignored) => button("accept-friend")
                .icon(Icon::new(IconName::UserPlus))
                .label("Accept as friend")
                .on_click(cx.listener(move |app, _, window, cx| app.answer_friend(key, true, window, cx))),
            Some(_) => button("remove-friend").label("Remove friend").on_click(cx.listener(move |_, _, window, cx| {
                window.close_dialog(cx);
                friends::confirm_ending(key, window, cx);
            })),
        });
    }
    if let Some(server) = server.filter(|_| rank.is_some()) {
        if may_give {
            actions.push(Button::new("roles").small().label("Roles").on_click(cx.listener(move |_, _, window, cx| {
                window.close_dialog(cx);
                roles::give(server, key, window, cx);
            })));
        }
        if my_rank == Some(Rank::Owner) {
            if !mine && rank != Some(Rank::Owner) {
                let make = rank != Some(Rank::Admin);
                let label = if make { "Make admin" } else { "Remove admin" };
                actions.push(
                    Button::new("admin")
                        .small()
                        .label(label)
                        .on_click(cx.listener(move |app, _, window, cx| app.set_admin(server, key, make, window, cx))),
                );
            }
            let make = rank != Some(Rank::Owner);
            let (label, question, about) = match (make, mine) {
                (true, _) => (
                    "Make owner",
                    "Make them an owner too?",
                    "They can then do everything you can, and that includes taking your place away.",
                ),
                (_, true) => ("Step down as owner", "Step down as owner?", "You stay on as an admin."),
                _ => ("Remove owner", "Take their ownership away?", "They stay on as an admin."),
            };
            if make || owners > 1 {
                actions.push(Button::new("owner").small().label(label).on_click(cx.listener(
                    move |_, _, window, cx| {
                        window.close_dialog(cx);
                        dialogs::confirm(
                            question,
                            about,
                            label,
                            move |app, window, cx| app.set_owner(server, key, make, window, cx),
                            window,
                            cx,
                        );
                    },
                )));
            }
        }
        if may_remove {
            for (id, label, ban, question, explanation) in [
                (
                    "kick",
                    "Kick",
                    false,
                    "Kick this member?",
                    "They can come back with a new invite. They see why, if you say so here.",
                ),
                (
                    "ban",
                    "Ban",
                    true,
                    "Ban this member?",
                    "They cannot come back unless someone unbans them. They see why, if you say so here.",
                ),
            ] {
                actions.push(Button::new(id).small().danger().label(label).on_click(cx.listener(
                    move |_, _, window, cx| {
                        window.close_dialog(cx);
                        dialogs::form(
                            question,
                            explanation,
                            "Why, if you like",
                            label,
                            move |app, why, window, cx| app.remove_member(server, key, ban, why.trim(), window, cx),
                            window,
                            cx,
                        );
                    },
                )));
            }
        }
    }

    if app.client.may_put_out(&key) {
        actions.push(Button::new("put-out").small().danger().label("Put out of the call").on_click(cx.listener(
            move |app, _, window, cx| {
                window.close_dialog(cx);
                let result = app.client.put_out(&key);
                app.report(result, window, cx);
            },
        )));
    }

    let guest = app.client.let_in_by(&key).map(|host| match known(&app.client, &app.client.node(), server, &host) {
        Some(host) => format!("A guest in this call, let in by {}", host.name),
        None => "A guest in this call".to_owned(),
    });
    let place = guest.or(place.map(|place| match rank {
        Some(Rank::Owner) => format!("Owner of {place}"),
        Some(Rank::Admin) => format!("Admin of {place}"),
        _ => format!("Member of {place}"),
    }));
    let fingerprint = hex(&key[..16]);
    div()
        .id("profile")
        .aria_label(format!("Profile of {}", who.name))
        .test_support()
        .w_full()
        .child(portrait(&who, photo, banner, online, rank, cx))
        .child(
            details(cx)
                .children(doing.into_iter().flatten().map(|line| div().text_color(p.bright).child(line)))
                .children(place.map(|place| div().text_color(p.text).child(place)))
                .when(!held.is_empty(), |this| {
                    let chips = held.iter().enumerate().map(|(n, role)| roles::chip(n, role, &key, cx));
                    this.child(div().flex().flex_wrap().gap(px(6.)).children(chips))
                })
                .children(volumes)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(small_heading("KEY FINGERPRINT", cx))
                        .child(div().font_family("Consolas").text_size(px(12.)).child(fingerprint))
                        .child(div().text_size(px(12.)).text_color(p.muted).child(if mine {
                            "Friends can compare this with what they see, to be sure it is you."
                        } else {
                            "Names and pictures can be copied. This cannot."
                        })),
                )
                .when(!actions.is_empty(), |this| this.child(div().flex().flex_wrap().gap_2().children(actions))),
        )
        .into_any_element()
}

/// What happens to one of our pictures when the changes are saved.
enum Choice {
    Keep,
    Remove,
    Use { data: Vec<u8>, picture: Arc<Reel> },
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
    fn change(&self) -> Option<Option<&[u8]>> {
        match &self.choice {
            Choice::Keep => None,
            Choice::Remove => Some(None),
            Choice::Use { data, .. } => Some(Some(data)),
        }
    }
}

/// Changing how others see us. Nobody sees any of it until it is saved.
pub struct Editor {
    app: Entity<Earlybird>,
    name: Entity<InputState>,
    photo: Side,
    banner: Side,
    problem: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

/// Lets go of a picture that was only shown while choosing.
fn discard(choice: Choice, cx: &mut App) {
    if let Choice::Use { picture, .. } = choice {
        // Not while a window is being drawn: the picture could not be taken out of that one.
        cx.defer(move |cx| picture.discard(cx));
    }
}

/// Asks which file to use. A build that tests can drive takes the one it was told: it cannot work the system's window.
pub fn pick_file(button: &'static str, cx: &mut App) -> Task<Result<Option<PathBuf>>> {
    if cfg!(feature = "driver") {
        return Task::ready(Ok(std::env::var_os("EARLYBIRD_TEST_PICTURE").map(PathBuf::from)));
    }
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(button.into()),
    });
    cx.background_executor().spawn(async move { Ok(picked.await??.and_then(|mut paths| paths.pop())) })
}

impl Editor {
    fn new(app: Entity<Earlybird>, name: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name).placeholder("Your name"));
        // The preview follows what is typed.
        let typing = cx.subscribe(&name, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let closing = cx.on_release(|this, cx| {
            for side in [&mut this.photo, &mut this.banner] {
                discard(std::mem::replace(&mut side.choice, Choice::Keep), cx);
            }
        });
        Self { app, name, photo: Side::new(), banner: Side::new(), problem: None, _subscriptions: [typing, closing] }
    }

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
                    Err(error) => this.problem = Some(format!("{error:#}").into()),
                }
                cx.notify();
            });
        }));
    }

    /// Returns whether it worked, and so whether to close.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy() {
            return false;
        }
        let name = self.name.read(cx).value().to_string();
        let (photo, banner) = (self.photo.change(), self.banner.change());
        self.app.update(cx, |app, cx| app.save_profile(&name, photo, banner, window, cx))
    }

    /// The buttons for one of the pictures.
    fn controls(&self, kind: Kind, has_one: bool, cx: &mut Context<Self>) -> Div {
        let (change, remove, add, take_away) = match kind {
            Kind::Photo => ("change-photo", "remove-photo", "Change photo", "Remove photo"),
            _ => ("change-banner", "remove-banner", "Change banner", "Remove banner"),
        };
        div()
            .flex()
            .gap_2()
            .child(
                Button::new(change)
                    .primary()
                    .label(add)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(kind, cx))),
            )
            .when(has_one, |this| {
                this.child(
                    Button::new(remove)
                        .ghost()
                        .label(take_away)
                        .on_click(cx.listener(move |this, _, _, cx| this.set(kind, Choice::Remove, cx))),
                )
            })
    }

    /// Laid over a picture in the preview: press it to change that picture.
    fn over(&self, kind: Kind, cx: &mut Context<Self>) -> Stateful<Div> {
        let (id, preparing) = match kind {
            Kind::Photo => ("photo-here", self.photo.preparing),
            _ => ("banner-here", self.banner.preparing),
        };
        let pencil = Icon::new(IconName::Pencil).size_5().text_color(rgb(0xFFFFFF));
        div()
            .id(id)
            .group(id)
            .absolute()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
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
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let typed = self.name.read(cx).value().trim().to_owned();
        let (mut who, photo, banner) = self.app.update(cx, |app, cx| {
            let who = Who::me(&app.client.node());
            let saved = |choice: &Choice, id, spot, cx: &mut Context<Earlybird>| match choice {
                Choice::Keep => app.picture(id?, spot, cx),
                Choice::Remove => None,
                Choice::Use { picture, .. } => Some(picture.clone()),
            };
            let photo = saved(&self.photo.choice, who.pictures.photo, Spot::Photo, cx);
            let banner = saved(&self.banner.choice, who.pictures.banner, Spot::Banner, cx);
            (who, photo, banner)
        });
        if !typed.is_empty() {
            who.name = typed.into();
        }
        let size = Spot::Photo.width();
        let section = |heading| div().flex().flex_col().gap_2().child(small_heading(heading, cx));
        let [name, photo_section, banner_section, preview] = ["NAME", "PHOTO", "BANNER", "PREVIEW"].map(section);
        div()
            .flex()
            .gap_6()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(name.child(Input::new(&self.name)))
                    .child(photo_section.child(self.controls(Kind::Photo, photo.is_some(), cx)))
                    .child(banner_section.child(self.controls(Kind::Banner, banner.is_some(), cx)))
                    .child(div().text_size(px(12.)).text_color(p.muted).child(
                        "PNG, JPEG, WebP or GIF. GIFs keep moving. A picture is cut to fit from its middle, \
                             and everyone on your servers gets a copy.",
                    ))
                    .children(self.problem.clone().map(|problem| {
                        let problem = SharedString::from(format!("That did not work: {problem}."));
                        div()
                            .id("picture-problem")
                            .aria_label(problem.clone())
                            .test_support()
                            .text_color(p.danger)
                            .child(problem)
                    })),
            )
            .child(
                preview.w(px(Spot::Banner.width())).flex_none().child(
                    div()
                        .relative()
                        .w_full()
                        .rounded(px(8.))
                        .bg(p.panel)
                        .child(portrait(&who, photo, banner, true, None, cx))
                        .child(details(cx).child(div().text_color(p.secondary).child("This is how friends see you.")))
                        .child(self.over(Kind::Banner, cx).top_0().left_0().w_full().h(px(BANNER)).rounded_t(px(8.)))
                        .child(
                            self.over(Kind::Photo, cx)
                                .left(px(16.))
                                .top(px(BANNER - size / 2.))
                                .size(px(size))
                                .rounded_full(),
                        ),
                ),
            )
    }
}

/// Opens the place to change our name and pictures.
pub fn edit(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let name = app.client.node().display_name().unwrap_or_default();
    let entity = cx.entity();
    let editor = cx.new(|cx| Editor::new(entity, name, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = editor.read(cx).busy();
        let (on_click, on_enter) = (editor.clone(), editor.clone());
        dialog
            .title("Edit profile")
            .w(px(720.))
            .child(editor.clone())
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel").ghost().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("save-profile").primary().label("Save").disabled(busy).on_click(
                        move |_, window, cx| {
                            if on_click.update(cx, |editor, cx| editor.save(window, cx)) {
                                window.close_dialog(cx);
                            }
                        },
                    )),
            )
            .on_ok(move |_, window, cx| on_enter.update(cx, |editor, cx| editor.save(window, cx)))
    });
}
