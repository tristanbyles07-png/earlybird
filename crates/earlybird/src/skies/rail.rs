//! Your servers, behind the crow until one clicks on it: they slide out to its right, each with its view and how much is
//! new there, and back again with the next click. A double-click on the crow goes home.

use std::time::{Duration, Instant};

use earlybird_core::ServerId;
use gpui_kit::TestSupportExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::frame::TOP;
use super::moves::slowing;
use super::sky::{self, Scenery};
use super::view::View;
use super::{count, frame};
use crate::app::Earlybird;
use crate::design::style;
use crate::ease::Reachable;
use crate::{channels, friends, menus, talks};

/// How long one of them takes, and how much later each next one starts.
const OUT: Duration = Duration::from_millis(300);
const NEXT: Duration = Duration::from_millis(35);
const BACK: Duration = Duration::from_millis(180);
/// All after these start together, however many there are.
const TURNS: usize = 8;

const WIDE: f32 = 60.;
const HIGH: f32 = 44.;
const HOME: f32 = 84.;
const GAP: f32 = 12.;

/// Whether they are out, and since when. The number tells one movement from another.
#[derive(Default)]
pub struct Rail {
    out: bool,
    moved: Option<(usize, Instant)>,
    count: usize,
}

impl Rail {
    pub fn is_out(&self) -> bool {
        self.out
    }

    /// Has them slide out, or back. False if that is where they are.
    pub fn slide(&mut self, out: bool) -> bool {
        if self.out == out {
            return false;
        }
        self.out = out;
        self.count += 1;
        self.moved = Some((self.count, Instant::now()));
        true
    }

    /// Something else was opened, so they are gone at once.
    pub fn close(&mut self) {
        (self.out, self.moved) = (false, None);
    }

    /// Which movement they are in the middle of.
    fn moving(&self) -> Option<usize> {
        let long = OUT + NEXT * TURNS as u32;
        self.moved.filter(|(_, since)| since.elapsed() < long * 2).map(|(number, _)| number)
    }
}

/// How far out one of them is, from 0 to 1, when a part of the whole movement is done.
fn part_of(n: usize, done: f32, out: bool) -> f32 {
    if !out {
        return 1. - slowing(done);
    }
    let [one, next] = [OUT, NEXT].map(|time| time.as_secs_f32());
    let whole = one + next * TURNS as f32;
    slowing((done * whole - next * n.min(TURNS) as f32) / one)
}

struct Stop {
    server: Option<ServerId>,
    name: String,
    view: View,
    new: usize,
}

fn stops(app: &Earlybird) -> Vec<Stop> {
    let node = app.client.node();
    let home = talks::unread_at_home(&node) + friends::waiting(&node);
    let home = Stop { server: None, name: "Home".into(), view: View::City, new: home };
    let servers = node.my_servers().into_iter().filter_map(|id| {
        let state = node.server(&id)?;
        let new = channels::news(&node, state) + talks::unread_beside(&node, &id);
        Some(Stop { server: Some(id), name: state.name.clone(), view: View::of(state), new })
    });
    std::iter::once(home).chain(servers).collect()
}

/// The first letters of a name, to tell two servers with the same view apart: of its first two words, or two of its
/// only one.
fn letters(name: &str) -> String {
    let words = name.split_whitespace().map(|word| word.chars().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).take(2).collect();
    match &words[..] {
        [one, two] => one[0].to_uppercase().chain(two[0].to_uppercase()).collect(),
        [one] => one[0].to_uppercase().chain(one.get(1).copied()).collect(),
        _ => String::new(),
    }
}

/// What is to the right of the crow while they are out, or on their way back.
pub fn rail(app: &Earlybird, cx: &mut Context<Earlybird>) -> Option<AnyElement> {
    let (out, moving) = (app.rail.is_out(), app.rail.moving());
    if !out && moving.is_none() {
        return None;
    }
    let here = app.beside();
    let mut from = 0.;
    let mut row = Vec::new();
    for (n, stop) in stops(app).into_iter().enumerate() {
        let wide = if n == 0 { HOME } else { WIDE };
        let one = tile(app, n, stop, here, wide, cx);
        // They come from behind the crow, wherever they go.
        let way = from + wide + GAP;
        from += wide + GAP;
        let place = move |this: Div, part: f32| this.left(px(-way * (1. - part))).opacity(part.clamp(0., 1.));
        let one = div().flex_none().relative().child(one);
        row.push(match moving {
            Some(number) => {
                let long = if out { OUT + NEXT * TURNS as u32 } else { BACK };
                let slide = move |this: Div, done: f32| place(this, part_of(n, done, out));
                one.with_animation(("rail", number * 1000 + n), Animation::new(long), slide).into_any_element()
            }
            None => one.into_any_element(),
        });
    }
    let row = div()
        .id("rail")
        .h(px(TOP))
        .pl(px(6.))
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(GAP))
        .overflow_x_scroll()
        .children(row);
    // On their way back, what takes their place is already there.
    let row = if out { row.occlude().flex_1().min_w_0() } else { row.absolute().top_0().left_0().size_full() };
    Some(row.into_any_element())
}

fn tile(
    app: &Earlybird,
    n: usize,
    stop: Stop,
    here: Option<ServerId>,
    wide: f32,
    cx: &mut Context<Earlybird>,
) -> AnyElement {
    let Stop { server, name, view, new } = stop;
    let style = style(cx);
    let open = server.is_some() && server == here;
    let label = match server {
        Some(_) => format!("Server {name}"),
        None => name.clone(),
    };
    let (words, inside) = match server {
        Some(_) => {
            let sky = app.parts.skies.show(("rail", n), Scenery::Open(view, sky::TILE), cx);
            (letters(&name), Some(sky))
        }
        None => (name.clone(), None),
    };
    let line = server.and_then(|id| frame::here(app, &id)).map(|(here, all)| format!("{here} of {all} here now"));
    let tip = line.map_or(name.clone(), |line| format!("{name}, {line}"));
    let picture = div()
        .relative()
        .size_full()
        .rounded(px(13.))
        .overflow_hidden()
        .bg(style.over_sky)
        .flex()
        .items_center()
        .justify_center()
        .children(inside)
        .child(
            div()
                .relative()
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::BOLD)
                .text_color(if server.is_some() { white() } else { style.ink })
                .child(words),
        );
    let one = div()
        .id(("rail-stop", n))
        .aria_label(if open { format!("{label}, open") } else { label })
        .test_support()
        .relative()
        .w(px(wide))
        .h(px(HIGH))
        .cursor_pointer()
        .reachable(cx)
        .hover(|s| s.opacity(0.88))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(picture)
        .when(open, |this| {
            // Clear of the picture, all around it.
            this.child(div().absolute().inset(px(-5.)).rounded(px(18.)).border(px(3.)).border_color(style.ink))
        })
        .when(new > 0, |this| this.child(div().absolute().top(px(-10.)).right(px(-9.)).child(count(new, cx))))
        .on_click(cx.listener(move |app, _, window, cx| match server {
            Some(server) => app.select_server(server, window, cx),
            None => app.go_home(window, cx),
        }));
    match server {
        Some(server) => menus::on_server(one, server, cx).into_any_element(),
        None => menus::on_home(one, cx).into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Rail, TURNS, letters, part_of};

    #[test]
    fn they_slide_out_one_after_another_and_all_arrive() {
        for n in [0, 1, 5, 200] {
            assert!(part_of(n, 0., true).abs() < 1e-3, "{n} starts behind the crow");
            assert!((part_of(n, 1., true) - 1.).abs() < 1e-3, "{n} arrives");
            assert!((part_of(n, 0., false) - 1.).abs() < 1e-3 && part_of(n, 1., false).abs() < 1e-3, "{n} goes back");
        }
        assert!(part_of(0, 0.3, true) > part_of(TURNS, 0.3, true));
    }

    #[test]
    fn a_click_has_them_out_and_the_next_one_back() {
        let mut rail = Rail::default();
        assert!(!rail.slide(false) && rail.moving().is_none(), "there is nothing to put away");
        assert!(rail.slide(true) && rail.is_out());
        let first = rail.moving();
        assert!(rail.slide(false) && !rail.is_out() && rail.moving() != first);
        rail.slide(true);
        rail.close();
        assert!(!rail.is_out() && rail.moving().is_none());
    }

    #[test]
    fn a_server_has_the_first_letters_of_its_name() {
        assert_eq!(letters("Friends"), "Fr");
        assert_eq!(letters("Family"), "Fa");
        assert_eq!(letters("7"), "7");
        assert_eq!(letters("Night owls of Ghent"), "NO");
        assert_eq!(letters("  (the) élan  "), "TÉ");
        assert_eq!(letters("🎉"), "");
    }
}
