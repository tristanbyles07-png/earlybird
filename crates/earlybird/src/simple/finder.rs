//! Going somewhere by writing its name where one writes: what fits is listed above the line. Enter sends what is
//! written, as ever, unless one has gone down the list. Tab goes to what fits best.

use std::rc::Rc;

use gpui_kit::TestSupportExt;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::chat;
use crate::design::Design;
use crate::dialogs::{Found, everything};
use crate::sidebar::count_badge;
use crate::theme::palette;

/// How many are shown.
const MOST: usize = 5;
/// Nobody writes the name of a place in more words than this.
const WORDS: usize = 3;

/// What fits what is being written.
pub struct Finding {
    everything: Rc<Vec<Found>>,
    fits: Vec<usize>,
    /// Which of them is chosen. Nothing: what is written is to be sent.
    at: Option<usize>,
}

/// What somebody may be looking for with this, if it could be the name of a place at all.
fn sought(text: &str) -> Option<String> {
    let words = text.trim_end();
    let short = words.split(' ').count() <= WORDS && words.chars().count() <= 30;
    let plain = words.chars().next().is_some_and(char::is_alphanumeric) && !words.contains('\n');
    // A space at the end is for the next word of a message.
    (plain && short && words.chars().count() >= 2 && words == text).then(|| words.to_lowercase())
}

/// How well a name fits, the lowest first: the name itself begins with it, or one of its words does.
fn fits(name: &str, sought: &str) -> Option<usize> {
    let name = name.to_lowercase();
    if name.starts_with(sought) {
        return Some(0);
    }
    let words = name.char_indices().filter(|(_, c)| !c.is_alphanumeric()).map(|(at, c)| at + c.len_utf8());
    words.into_iter().any(|at| name[at..].starts_with(sought)).then_some(1)
}

fn best(all: &[Found], sought: &str) -> Vec<usize> {
    let found = all.iter().enumerate().filter_map(|(n, one)| Some((fits(&one.name, sought)?, one.new == 0, n)));
    let mut found: Vec<_> = found.collect();
    found.sort();
    found.into_iter().map(|(_, _, n)| n).take(MOST).collect()
}

/// The list, for just above the line.
pub fn list(app: &Earlybird, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let p = palette(cx);
    let finding = app.simple.finding.as_ref().filter(|finding| !finding.fits.is_empty())?;
    let written = app.composer.read(cx).value();
    let server = app.server?;
    let (here, ..) = chat::named(app, server);
    let key = |key: &'static str| {
        let key = div().px(px(7.)).rounded(px(6.)).bg(p.surface).text_size(px(12.)).line_height(px(20.)).child(key);
        key.flex_none().text_color(p.secondary)
    };
    let row = |id: ElementId, chosen: bool| {
        let row = div().id(id).h(px(40.)).px_3().flex().items_center().gap(px(10.)).rounded(px(11.)).cursor_pointer();
        row.when(chosen, |this| this.bg(p.active)).hover(|s| s.bg(p.hover))
    };
    let write = row("write-it".into(), finding.at.is_none())
        .aria_label(format!("Write “{written}” to {here}"))
        .test_support()
        .child(div().flex_1().min_w_0().truncate().child(format!("Write “{written}” to {here}")))
        .child(key("Enter"))
        .on_click(cx.listener(|app, _, window, cx| {
            app.submit(window, cx);
            app.focus_composer(window, cx);
        }));
    let takes = finding.at.unwrap_or(0);
    let rows = finding.fits.iter().enumerate().map(|(n, at)| {
        let one = &finding.everything[*at];
        row(("goes-to", n).into(), finding.at == Some(n))
            .aria_label(format!("Go to {}, {}", one.name, one.on))
            .test_support()
            .child(Icon::new(one.icon).flex_none().size(px(17.)).text_color(p.muted))
            .child(
                div().min_w_0().truncate().font_weight(FontWeight::BOLD).text_color(p.bright).child(one.name.clone()),
            )
            .child(div().flex_1().min_w_0().truncate().text_color(p.muted).child(one.on.clone()))
            .when(one.new > 0, |this| this.child(count_badge(one.new, cx)))
            .when(n == takes, |this| this.child(key(if finding.at.is_some() { "Enter" } else { "Tab" })))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.go_to_found(n, window, cx);
            }))
    });
    let list = div()
        .id("finds")
        .test_support()
        .absolute()
        .bottom(px(8.))
        .left_0()
        .w(relative(0.62))
        .min_w(px(300.))
        .max_w(px(620.))
        .occlude()
        .p(px(7.))
        .rounded(px(18.))
        .bg(p.bg)
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .text_size(px(15.))
        .text_color(p.text)
        .child(write)
        .children(rows);
    Some(div().relative().w_full().child(list).into_any_element())
}

impl Earlybird {
    /// Opens, narrows or closes the list, going by what is in the box now.
    pub fn look_for_place(&mut self, cx: &mut Context<Self>) {
        if self.design != Design::Simple || self.main.as_ref().is_some_and(|main| !main.is_column()) {
            return;
        }
        let text = self.composer.read(cx).value();
        if text.trim().is_empty() {
            self.simple.not_finding = false;
        }
        let busy = self.simple.not_finding || self.editing.is_some() || !self.replying.is_empty();
        let sought = sought(&text).filter(|_| !busy && self.tagging.is_none());
        let was = self.simple.finding.as_ref().map_or(0, |finding| finding.fits.len());
        let Some(sought) = sought else {
            self.simple.finding = None;
            if was > 0 {
                cx.notify();
            }
            return;
        };
        let known = self.simple.finding.as_ref().map(|finding| finding.everything.clone());
        let everything = known.unwrap_or_else(|| {
            let here = self.server.zip(self.channel);
            // The names of the settings are everyday words, such as "You" and "Look": those are for Ctrl+K.
            let elsewhere = everything(self).into_iter().filter(|one| !one.is_page());
            let elsewhere = elsewhere.filter(|one| here.is_none() || one.conversation() != here);
            Rc::new(elsewhere.collect())
        });
        let fits = best(&everything, &sought);
        let shown = was > 0 || !fits.is_empty();
        self.simple.finding = Some(Finding { everything, fits, at: None });
        // What is written is in the list too.
        if shown {
            cx.notify();
        }
    }

    pub fn step_found(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let Some(finding) = self.simple.finding.as_mut().filter(|finding| !finding.fits.is_empty()) else {
            return false;
        };
        // What is written is the first of them.
        let count = finding.fits.len() as isize + 1;
        let at = finding.at.map_or(0, |at| at as isize + 1);
        finding.at = ((at + by).rem_euclid(count) as usize).checked_sub(1);
        cx.notify();
        true
    }

    /// Goes to one of the list. False if there is none.
    pub fn go_to_found(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(finding) = self.simple.finding.take() else { return false };
        let Some(at) = finding.fits.get(n) else { return false };
        // It was not a message.
        self.set_composer("", window, cx);
        self.keep_half_written(cx);
        let go = finding.everything[*at].go(&cx.entity());
        // It takes the app for itself.
        window.defer(cx, go);
        cx.notify();
        true
    }

    /// What Enter goes to, once one has gone down the list.
    pub fn chosen_find(&self) -> Option<usize> {
        self.simple.finding.as_ref()?.at
    }

    pub fn is_finding(&self) -> bool {
        self.simple.finding.as_ref().is_some_and(|finding| !finding.fits.is_empty())
    }

    /// Closes the list until something else is written. False if there is none.
    pub fn stop_finding(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.is_finding();
        self.simple.finding = None;
        if was {
            self.simple.not_finding = true;
            cx.notify();
        }
        was
    }
}

#[cfg(test)]
mod tests {
    use super::{fits, sought};

    #[test]
    fn only_what_may_be_a_name_is_looked_for() {
        assert_eq!(sought("Fi").as_deref(), Some("fi"));
        assert_eq!(sought("film club").as_deref(), Some("film club"));
        for text in ["", "f", "fi ", "@bo", ":smile", "/me", "one\ntwo", "who is up for a film"] {
            assert_eq!(sought(text), None, "{text}");
        }
    }

    #[test]
    fn a_name_fits_by_the_start_of_a_word() {
        assert_eq!(fits("film-club", "fi"), Some(0));
        assert_eq!(fits("film-club", "clu"), Some(1));
        assert_eq!(fits("Crème Été", "été"), Some(1));
        assert_eq!(fits("film-club", "lub"), None);
    }
}
