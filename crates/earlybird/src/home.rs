//! The first pages anyone sees.

use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::corner;
use crate::ease::Reachable;
use crate::friends::Tab;
use crate::profile::small_heading;
use crate::theme::palette;
use crate::{chat, dialogs};

/// First run: all we need is a name.
pub fn welcome(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.rail)
        .child(
            div()
                .w(px(460.))
                .p_8()
                .flex()
                .flex_col()
                .items_center()
                .gap_4()
                .rounded(corner(12., cx))
                .bg(p.bg)
                .child(app.crow(96., cx))
                .child(
                    div()
                        .text_size(px(24.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.bright)
                        .child("Welcome to Earlybird"),
                )
                .child(div().text_center().text_color(p.secondary).child(
                    "Pick the name your friends will see. There is no account and no password: \
                     who you are is a key kept on this computer.",
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(small_heading("NAME", cx))
                        .child(Input::new(&app.name_input)),
                )
                .child(
                    Button::new("continue")
                        .primary()
                        .w_full()
                        .label("Continue")
                        .on_click(cx.listener(|app, _, window, cx| app.save_first_name(window, cx))),
                )
                .child(
                    Button::new("restore")
                        .link()
                        .label("Restore a backup")
                        .on_click(cx.listener(|_, _, window, cx| dialogs::restore(window, cx))),
                ),
        )
        .into_any_element()
}

/// Something to choose, with a word about what it is for.
pub fn way(id: &'static str, icon: IconName, label: &'static str, about: &'static str, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    let picture = div()
        .flex_none()
        .size(px(40.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(p.accent)
        .child(Icon::new(icon).size_5().text_color(p.on_accent));
    let words = div()
        .flex_1()
        .min_w_0()
        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(label))
        .child(div().text_size(px(13.)).text_color(p.secondary).child(about));
    div()
        .id(id)
        .aria_label(label)
        .w_full()
        .p_4()
        .flex()
        .items_center()
        .gap_4()
        .rounded(corner(8., cx))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.bg(p.active))
        .child(picture)
        .child(words)
        .child(Icon::new(IconName::ChevronRight).size_5().text_color(p.muted))
}

/// Home, for someone with no servers and no friends yet.
pub fn start(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let title = div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).text_color(p.bright).child("Home");
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(p.bg)
        .child(chat::header(title, None, cx))
        .child(
            div().flex_1().flex().flex_col().items_center().justify_center().child(
                div()
                    .w(px(440.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(app.crow(112., cx))
                    .child(
                        div()
                            .mt_2()
                            .text_size(px(24.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.bright)
                            .child("Bring your friends together"),
                    )
                    .child(div().mb_2().text_center().text_color(p.secondary).child(
                        "A server is a place for you and your friends. It lives on your computers: \
                         everyone keeps a copy, and there is no company or host in the middle.",
                    ))
                    .child(
                        way("create", IconName::Plus, "Create a server", "A new place, with you in charge.", cx)
                            .test_support()
                            .on_click(cx.listener(|app, _, window, cx| dialogs::create_server(app, window, cx))),
                    )
                    .child(
                        way("join", IconName::Mail, "Join with an invite", "Paste what a friend sent you.", cx)
                            .test_support()
                            .on_click(cx.listener(|_, _, window, cx| dialogs::join("", window, cx))),
                    )
                    .child(
                        way("befriend", IconName::UserPlus, "Add a friend", "With a code, and no server needed.", cx)
                            .test_support()
                            .on_click(cx.listener(|app, _, window, cx| app.open_friends(Tab::Add, window, cx))),
                    )
                    // Once this identity is in use, a backup may not replace it.
                    .child(
                        Button::new("restore")
                            .link()
                            .label("Restore a backup")
                            .on_click(cx.listener(|_, _, window, cx| dialogs::restore(window, cx))),
                    ),
            ),
        )
        .into_any_element()
}
