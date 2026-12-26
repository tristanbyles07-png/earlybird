//! People as they are shown: their photo, their profile, and the place to change our own.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use earlybird_core::{EventId, Key, Node, Pictures, Power, Rank, Role, ServerId, Standing, now_ms};
use earlybird_net::Client;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::birds::{Being, Shown, sign};
use crate::design::{Design, corner, label, style};
use crate::format::colour;
use crate::gallery::{Reel, Spot, draw};
use crate::model::Who;
use crate::pages::Place;
use crate::roles::{self, tinted};
use crate::settings::Section;
use crate::theme::palette;
use crate::{birds, dialogs, friends, mood, volume, you};

/// The parts of a profile: how high the banner is, and the gap cut around the photo.
pub const BANNER: f32 = 120.;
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
        Some(Who { key: *key, name, pictures: Pictures::default(), bird: None, tint: None })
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
            // The friends page is not a part of its own. Nor is the top bar of Skies, where we are during a call.
            if self.server.is_none() || (self.design == Design::Skies && self.call.is_some()) {
                cx.notify();
            }
        }
    }
}

/// Someone's face: the head of their bird, or their photo for those who went by one before there were birds.
pub fn face(app: &Earlybird, who: &Who, size: f32, moving: bool, cx: &mut Context<Earlybird>) -> Div {
    let photo = who.pictures.photo.filter(|_| who.bird.is_none());
    let Some(id) = photo else { return birds::head(app, who, size, moving, cx) };
    let spot = if size > Spot::Row.width() { Spot::Photo } else { Spot::Row };
    let shown = Shown { size, whole: false, over: false, moving, ink: style(cx).ink, sun: None };
    app.only_photo(who, app.picture(id, spot, cx), shown, cx)
}

/// A photo, and nothing else.
pub fn circle(app: &Earlybird, photo: Option<Arc<Reel>>, size: f32, moving: bool, cx: &App) -> Div {
    let photo = photo.and_then(|picture| draw(&picture, moving || app.always_move, |image| image.rounded_full(), cx));
    div().flex_none().relative().size(px(size)).rounded_full().children(photo)
}

/// The same, with a sign for whether they can be reached. `behind` is the colour around that. Those who are gone are
/// pale.
pub fn face_and_sign(
    app: &Earlybird,
    who: &Who,
    size: f32,
    moving: bool,
    behind: Hsla,
    cx: &mut Context<Earlybird>,
) -> Div {
    let being = app.being(&who.key);
    let face = face(app, who, size, moving && being.is_here(), cx);
    if being == Being::Gone { face.opacity(0.5) } else { face.child(sign(being, size, behind)) }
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
    let (color, size) = (palette(cx).secondary, style(cx).label);
    div().text_size(px(size)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(label(text.into(), cx))
}

/// A picture across the top of a profile.
pub fn cover(picture: &Reel, cx: &App) -> Option<AnyElement> {
    draw(picture, true, |image| image.rounded_t(corner(8., cx)), cx)
}

/// The top of a profile: what is behind it, the face over its edge as large as a photo, and the name.
pub fn portrait(who: &Who, face: Div, behind: Option<AnyElement>, rank: Option<Rank>, cx: &App) -> Div {
    let p = palette(cx);
    let size = Spot::Photo.width();
    let cover = div().relative().w_full().h(px(BANNER)).rounded_t(corner(8., cx)).overflow_hidden();
    let cover = match behind {
        Some(behind) => cover.child(behind),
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
                .child(face),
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
    div().m_4().mt_3().p_3().flex().flex_col().gap_3().rounded(corner(8., cx)).bg(p.elevated).text_size(px(13.))
}

/// Opens someone's profile, with what an admin can do about them. Ours leads to where it is changed.
pub fn show(app: &Earlybird, key: Key, server: Option<ServerId>, window: &mut Window, cx: &mut Context<Earlybird>) {
    let who = known(&app.client, &app.client.node(), server, &key);
    let volumes = who.and_then(|who| volume::panel(app, key, &who.name, cx));
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, window, cx| {
        let card = app.update(cx, |app, cx| card(app, key, server, volumes.clone(), cx));
        // It begins a tenth of the way down. A low window may not have room for all of it.
        let most = window.viewport_size().height * 0.9 - px(12.);
        let card = div().id("profile-card").max_h(most).overflow_y_scroll().child(card);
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
    let face = face_and_sign(app, &who, Spot::Photo.width(), true, p.panel, cx);
    let banner = who.pictures.banner.and_then(|id| app.picture(id, Spot::Banner, cx));

    let status = app.client.status_of(&key);
    let doing = [
        // Ours is chosen right there.
        app.being(&key).words().filter(|_| !mine).map(str::to_owned),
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
                    you::open(app, false, window, cx);
                }),
            ),
        );
        actions.push(Button::new("change-bird").icon(Icon::new(IconName::Bird)).label("Your bird").on_click(
            cx.listener(|app, _, window, cx| {
                window.close_dialog(cx);
                app.open_page(Place::App(Section::Bird), window, cx);
            }),
        ));
        actions.push(Button::new("set-status").label("Set status").on_click(cx.listener(|app, _, window, cx| {
            window.close_dialog(cx);
            you::open(app, true, window, cx);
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
            actions.push(Button::new("roles").when(!mine, |this| this.small()).label("Roles").on_click(cx.listener(
                move |_, _, window, cx| {
                    window.close_dialog(cx);
                    roles::give(server, key, window, cx);
                },
            )));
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
    let doing = doing.into_iter().flatten().enumerate().map(|(n, line)| {
        div().id(("doing", n)).aria_label(line.clone()).test_support().text_color(p.bright).child(line)
    });
    let place = guest.or(place.map(|place| match rank {
        Some(Rank::Owner) => format!("Owner of {place}"),
        Some(Rank::Admin) => format!("Admin of {place}"),
        _ => format!("Member of {place}"),
    }));
    div()
        .id("profile")
        .aria_label(format!("Profile of {}", who.name))
        .test_support()
        .w_full()
        .child(portrait(&who, face, banner.and_then(|banner| cover(&banner, cx)), rank, cx))
        .children(mine.then(|| mood::picker(app, cx).px(px(6.)).pt_3()))
        .child(
            details(cx)
                .children(doing)
                .children(place.map(|place| div().text_color(p.text).child(place)))
                .when(!held.is_empty(), |this| {
                    let chips = held.iter().enumerate().map(|(n, role)| roles::chip(n, role, &key, cx));
                    this.child(div().flex().flex_wrap().gap(px(6.)).children(chips))
                })
                .children(volumes)
                .when(!actions.is_empty(), |this| this.child(div().flex().flex_wrap().gap_2().children(actions))),
        )
        .into_any_element()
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
