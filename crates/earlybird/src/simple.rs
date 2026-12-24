//! The plain design: a title bar across the top, and below it servers, channels, the conversation and members, each in
//! a column of its own.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::sidebar::COLUMN;
use crate::{chat, friends, home, pages, sidebar};

/// The whole window. `stage` is the screen we watch, if it is shown here.
pub fn frame(app: &mut Earlybird, stage: Option<AnyElement>, cx: &mut Context<Earlybird>) -> AnyElement {
    let full = app.stage_is_full();
    let bar = (!full).then(|| sidebar::top_bar(app, cx));
    let body = if app.client.node().display_name().is_none() {
        home::welcome(app, cx)
    } else {
        let body = div().flex().flex_1().min_h_0();
        let body = body.when(!full, |this| this.child(app.parts.rail()).child(app.parts.left(COLUMN)));
        let page = pages::view(app, cx);
        match (stage, app.server) {
            (Some(stage), _) => body.child(stage),
            (None, _) if page.is_some() => body.children(page),
            (None, Some(server)) => body
                .child(chat::view(app, server, cx))
                .when(app.show_members && chat::is_ours(app, &server), |this| this.child(app.parts.members(COLUMN))),
            (None, None) => body.child(friends::view(app, cx)),
        }
        .into_any_element()
    };
    div().size_full().flex().flex_col().children(bar).child(body).into_any_element()
}
