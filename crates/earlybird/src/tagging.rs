//! Tags on the screen: how they look in a message, and the list of people that opens at an `@` in the message box.

use earlybird_core::Tag;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Enter, IndentInline, MoveDown};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters};
use crate::model::{self, Who};
use crate::profile::{self, face};
use crate::tags::{self, Taggable};
use crate::theme::palette;

/// The list, while a name is being written.
pub struct Tagging {
    /// Where its `@` is in the message box.
    from: usize,
    written: String,
    found: Vec<Taggable>,
    /// The one that Enter picks. Nobody after an `@` alone, so that Enter still sends that.
    at: Option<usize>,
}

/// One in a message: pressing it opens their profile. `ink`: that of the words around it, if they lie on
/// a colour.
pub fn shown(app: &Earlybird, id: ElementId, tag: Tag, ink: Option<Hsla>, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let name = app.server.and_then(|id| Some(app.client.node().server(&id)?.name_tagged(&tag)));
    let name = SharedString::from(format!("@{}", name.unwrap_or_default()));
    let colour = ink.unwrap_or(p.link);
    let one = div()
        .id(id)
        .aria_label(name.clone())
        .test_support()
        .max_w_full()
        .truncate()
        .px(px(4.))
        .rounded(px(5.))
        .bg(colour.opacity(if ink.is_some() { 0.24 } else { 0.16 }))
        .text_color(colour)
        .font_weight(FontWeight::SEMIBOLD)
        .child(name);
    let Tag::Person(key) = tag else { return one.into_any_element() };
    one.cursor_pointer()
        .hover(|s| s.underline())
        .on_click(cx.listener(move |app, _, window, cx| profile::show(app, key, app.server, window, cx)))
        .into_any_element()
}

/// The list, for just above the message box.
pub fn list(app: &Earlybird, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let p = palette(cx);
    let tagging = app.tagging.as_ref()?;
    let server = app.server?;
    let mut rows = Vec::new();
    for (n, one) in tagging.found.iter().enumerate() {
        let who = match one.tag {
            Tag::Person(key) => app.client.node().server(&server).map(|state| Who::on(state, &key)),
            Tag::Everyone => None,
        };
        let picture = match &who {
            Some(who) => face(app, who, 28., false, cx).into_any_element(),
            None => div()
                .flex_none()
                .size(px(28.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.accent)
                .child(Icon::new(IconName::Users).size(px(16.)).text_color(p.on_accent))
                .into_any_element(),
        };
        // What tells them from someone of the same name.
        let about = match who {
            Some(_) => one.typed.strip_prefix(&one.name).unwrap_or_default().to_owned(),
            None => "Tells all who can read this".to_owned(),
        };
        rows.push(
            div()
                .id(("tag-choice", n))
                .aria_label(format!("Tag {}", one.typed))
                .test_support()
                .h(px(40.))
                .px_2()
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(corner(6., cx))
                .cursor_pointer()
                .when(tagging.at == Some(n), |this| this.bg(p.active))
                .hover(|s| s.bg(p.hover))
                .child(picture)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.bright)
                        .child(one.name.clone()),
                )
                .child(div().flex_none().text_size(letters(12., cx)).text_color(p.muted).child(about))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.pick_tag(n, window, cx);
                })),
        );
    }
    let list = div()
        .id("tag-list")
        .absolute()
        .bottom(px(6.))
        .left_0()
        .w(px(340.))
        .max_w_full()
        .occlude()
        .p(px(6.))
        .rounded(corner(10., cx))
        .bg(p.elevated)
        .border_1()
        .border_color(p.strong_border)
        .shadow_lg()
        .children(rows);
    Some(div().relative().w_full().child(list).into_any_element())
}

impl Earlybird {
    /// A message of the chat on screen in words alone.
    pub fn in_words(&self, text: &str) -> String {
        let node = self.client.node();
        let state = self.server.and_then(|id| node.server(&id));
        state.map_or_else(String::new, |state| model::in_words(state, text))
    }

    /// Opens, narrows or closes the list, going by what is in the message box now.
    pub fn look_for_tag(&mut self, cx: &mut Context<Self>) {
        let (text, caret) = {
            let composer = self.composer.read(cx);
            (composer.value(), composer.cursor())
        };
        let typed = tags::being_typed(&text, caret);
        // One that was closed stays closed, until another is begun.
        self.tag_closed = self.tag_closed.filter(|closed| typed.is_some_and(|(from, _)| from == *closed));
        let typed = typed.filter(|_| self.tag_closed.is_none()).zip(self.server);
        let tagging = typed.and_then(|((from, written), server)| {
            let found = tags::fitting(&tags::people(&self.client.node(), &server), written);
            let at = (!written.is_empty()).then_some(0);
            (!found.is_empty()).then(|| Tagging { from, written: written.to_owned(), found, at })
        });
        if tagging.is_some() || self.tagging.is_some() {
            self.tagging = tagging;
            cx.notify();
        }
    }

    /// Puts one of the list into the message box. False if the caret has left the name since.
    pub fn pick_tag(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tagging) = self.tagging.take() else { return false };
        cx.notify();
        let (text, caret) = {
            let composer = self.composer.read(cx);
            (composer.value(), composer.cursor())
        };
        let there = tags::being_typed(&text, caret) == Some((tagging.from, &tagging.written));
        let Some(one) = tagging.found.get(n).filter(|_| there) else { return false };
        let space = if text[caret..].starts_with(' ') { "" } else { " " };
        let name = format!("@{}{space}", one.typed);
        self.composer.update(cx, |composer, cx| {
            composer.set_selected_range(tagging.from..caret, cx);
            composer.replace(name, window, cx);
        });
        self.focus_composer(window, cx);
        true
    }

    /// Goes up or down the list. False if there is none.
    pub fn step_tag(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(tagging) = &mut self.tagging else { return false };
        let count = tagging.found.len() as isize;
        let next = match tagging.at {
            Some(at) => at as isize + by,
            None if by > 0 => 0,
            None => -1,
        };
        tagging.at = Some(next.rem_euclid(count) as usize);
        cx.notify();
        true
    }

    /// Closes the list for this `@`. False if there is none.
    pub fn close_tags(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tagging) = self.tagging.take() else { return false };
        self.tag_closed = Some(tagging.from);
        cx.notify();
        true
    }

    pub fn on_enter(&mut self, enter: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        let sends = enter.shift || enter.secondary;
        if let Some(n) = self.chosen_find().filter(|_| !sends)
            && self.go_to_found(n, window, cx)
        {
            return cx.stop_propagation();
        }
        let chosen = self.tagging.as_ref().filter(|_| !enter.shift && !enter.secondary);
        let Some((n, tagging)) = chosen.and_then(|tagging| Some((tagging.at?, tagging))) else { return };
        // A whole name needs no picking: it is sent.
        if tagging.found[n].typed.to_lowercase() != tagging.written.to_lowercase() && self.pick_tag(n, window, cx) {
            cx.stop_propagation();
        }
    }

    pub fn on_down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.step_tag(1, cx) || self.step_found(1, cx) {
            cx.stop_propagation();
        }
    }

    pub fn on_tab(&mut self, _: &IndentInline, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.is_finding().then(|| self.chosen_find().unwrap_or(0));
        if found.is_some_and(|n| self.go_to_found(n, window, cx)) {
            return cx.stop_propagation();
        }
        let at = self.tagging.as_ref().map(|tagging| tagging.at.unwrap_or(0));
        if at.is_some_and(|n| self.pick_tag(n, window, cx)) {
            cx.stop_propagation();
        }
    }
}
