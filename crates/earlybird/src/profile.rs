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
use crate::design::{Design, corner, label, letters, style};
use crate::format::{colour, hex, initials};
use crate::gallery::{Reel, Spot, draw};
use crate::model::Who;
use crate::roles::{self, tinted};
use crate::theme::palette;
use crate::{dialogs, friends, volume, you};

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
            // The friends page is not a part of its own. Nor is the top bar of Skies, where we are during a call.
            if self.server.is_none() || (self.design == Design::Skies && self.call.is_some()) {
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

/// Someone who is away: only the outline of their photo.
pub fn outline(app: &Earlybird, who: &Who, size: f32, cx: &mut Context<Earlybird>) -> Div {
    let soft = style(cx).soft;
    let around = div().flex_none().size(px(size)).rounded_full().border(px(1.5)).border_color(soft.opacity(0.7));
    let around = around.flex().items_center().justify_center();
    if who.pictures.photo.is_some() {
        return around.child(face(app, who, size - 7., false, cx).opacity(0.45));
    }
    around
        .text_size(px(size * 0.36))
        .line_height(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(soft)
        .child(initials(&who.name))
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
    let (color, size) = (palette(cx).secondary, style(cx).label);
    div().text_size(px(size)).font_weight(FontWeight::SEMIBOLD).text_color(color).child(label(text.into(), cx))
}

/// A picture across the top of a profile.
pub fn cover(picture: &Reel, cx: &App) -> Option<AnyElement> {
    draw(picture, true, |image| image.rounded_t(corner(8., cx)), cx)
}

/// The top of a profile: what is behind it, the photo over its edge, and the name.
pub fn portrait(
    who: &Who,
    photo: Option<Arc<Reel>>,
    behind: Option<AnyElement>,
    online: bool,
    rank: Option<Rank>,
    cx: &App,
) -> Div {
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
    div().m_4().mt_3().p_3().flex().flex_col().gap_3().rounded(corner(8., cx)).bg(p.elevated).text_size(px(13.))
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
                    you::open(app, false, window, cx);
                }),
            ),
        );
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
    let doing = doing.into_iter().flatten().enumerate().map(|(n, line)| {
        div().id(("doing", n)).aria_label(line.clone()).test_support().text_color(p.bright).child(line)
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
        .child(portrait(&who, photo, banner.and_then(|banner| cover(&banner, cx)), online, rank, cx))
        .child(
            details(cx)
                .children(doing)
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
                        .child(div().font_family("Consolas").text_size(letters(12., cx)).child(fingerprint))
                        .child(div().text_size(letters(12., cx)).text_color(p.muted).child(if mine {
                            "Friends can compare this with what they see, to be sure it is you."
                        } else {
                            "Names and pictures can be copied. This cannot."
                        })),
                )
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
