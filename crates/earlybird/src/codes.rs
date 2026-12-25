//! Invites and friend codes in messages: a card that opens the pop-up for it, with the code filled in. Nothing happens
//! before someone says so there.

use earlybird_core::{TicketKind, codes_in};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters};
use crate::dialogs;
use crate::theme::palette;

/// The cards for what a message has of them. Our own have no button.
pub fn cards(text: &str, mine: bool, cx: &mut Context<Earlybird>) -> Vec<AnyElement> {
    let p = palette(cx);
    let codes = codes_in(text).into_iter().enumerate();
    codes
        .map(|(n, (kind, code))| {
            let (icon, what, verb) = match kind {
                TicketKind::Invite => (IconName::Mail, "An invite to a server", "Look at it"),
                TicketKind::Friend => (IconName::UserPlus, "A friend code", "Add friend"),
                TicketKind::Guest => (IconName::Volume2, "An invitation to a call", "Join the call"),
            };
            let open = code.clone();
            let button = (!mine).then(|| {
                Button::new(("use-code", n)).primary().label(verb).on_click(cx.listener(move |app, _, window, cx| {
                    match kind {
                        TicketKind::Friend => app.ask_with(&open, window, cx),
                        TicketKind::Invite | TicketKind::Guest => dialogs::join(&open, window, cx),
                    }
                }))
            });
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().text_color(p.bright).font_weight(FontWeight::SEMIBOLD).child(what))
                .child(
                    div()
                        .font_family("Consolas")
                        .text_size(letters(12., cx))
                        .text_color(p.secondary)
                        .child(code.clone()),
                );
            div()
                .id(("code", n))
                .aria_label(format!("{what}, {code}"))
                .test_support()
                .my_1()
                .w(px(400.))
                .max_w_full()
                .p_3()
                .flex()
                .items_center()
                .gap_3()
                .rounded(corner(8., cx))
                .bg(p.surface)
                .border_1()
                .border_color(p.border)
                .child(Icon::new(icon).size(px(22.)).text_color(p.secondary))
                .child(words)
                .children(button)
                .into_any_element()
        })
        .collect()
}
