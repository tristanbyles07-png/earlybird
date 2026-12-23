//! What is planned on a server: seeing it, saying who comes, planning something, and being told when it starts.

use chrono::{Local, NaiveDate, NaiveTime, TimeZone};
use earlybird_core::{Channel, ChannelKind, EventId, Gathering, Power, ServerId, now_ms};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::format::{day_label, local, time};
use crate::profile::small_heading;
use crate::theme::palette;
use crate::{channels, dialogs, roles};

const MINUTE: u64 = 60 * 1000;
/// How long before it starts people are told, besides when it does.
const WARNING: u64 = 10 * MINUTE;
/// A start missed by more than this, while Earlybird was closed or the PC asleep, is not announced any more.
const STALE: u64 = 10 * MINUTE;
const LENGTHS: [(u64, &str); 6] = [
    (30 * MINUTE, "30 minutes"),
    (60 * MINUTE, "1 hour"),
    (120 * MINUTE, "2 hours"),
    (240 * MINUTE, "4 hours"),
    (480 * MINUTE, "8 hours"),
    (1440 * MINUTE, "A day"),
];

/// Something planned, as shown in the list.
struct Row {
    id: EventId,
    plan: Gathering,
    by: String,
    place: Option<String>,
    going: Vec<String>,
    coming: bool,
    mine: bool,
    /// Whether it has a channel of its own.
    room: bool,
}

/// How many are still to come, or on now.
pub fn ahead(app: &Earlybird, server: &ServerId) -> usize {
    let now = now_ms();
    app.client.node().server(server).map_or(0, |s| s.scheduled.iter().filter(|one| one.plan.ends > now).count())
}

fn rows(app: &Earlybird, server: &ServerId) -> Vec<Row> {
    let node = app.client.node();
    let Some(state) = node.server(server) else { return Vec::new() };
    let (me, now) = (node.me(), now_ms());
    let may = roles::may(&node, app.sight, server, Power::Events);
    let mut rows: Vec<Row> = state
        .scheduled
        .iter()
        .filter(|one| one.plan.ends > now)
        .map(|one| (one, state.channels.iter().find(|c| c.gathering == Some(one.id))))
        .map(|(one, room)| Row {
            id: one.id,
            plan: one.plan.clone(),
            by: state.name_of(&one.by),
            place: room.or_else(|| state.channel(&one.plan.channel?)).map(|c| c.name.clone()),
            going: one.going.iter().filter(|who| state.members.contains_key(*who)).map(|k| state.name_of(k)).collect(),
            coming: one.going.contains(&me),
            mine: may || one.by == me,
            room: room.is_some(),
        })
        .collect();
    rows.sort_by_key(|row| (row.plan.starts, row.id));
    rows
}

/// "Tomorrow, 20:00 to 22:00"
fn when(plan: &Gathering) -> String {
    let (start, end) = (local(plan.starts).date_naive(), local(plan.ends).date_naive());
    let day = |day: NaiveDate| {
        if Local::now().date_naive().succ_opt() == Some(day) { "Tomorrow".into() } else { day_label(day) }
    };
    let (from, to) = (time(plan.starts), time(plan.ends));
    if start == end {
        format!("{}, {from} to {to}", day(start))
    } else {
        format!("{}, {from} to {}, {to}", day(start), day(end))
    }
}

/// Opens what is planned on a server.
pub fn open(server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, window, cx| {
        let p = palette(cx);
        let rows = rows(app.read(cx), &server);
        let none = rows.is_empty().then(|| {
            div()
                .py_4()
                .text_color(p.muted)
                .child("Nothing is planned. Anyone here can plan something, like a film night.")
        });
        let cards = rows.into_iter().enumerate().map(|(n, row)| card(&app, server, n, row, cx)).collect::<Vec<_>>();
        let plan = {
            let app = app.clone();
            Button::new("plan").primary().icon(Icon::new(IconName::Plus)).label("Plan something").on_click(
                move |_, window, cx| {
                    window.close_dialog(cx);
                    app.update(cx, |_, cx| edit(server, None, false, window, cx));
                },
            )
        };
        let height = px(420.).min(window.viewport_size().height - px(260.));
        dialog
            .title("Events")
            .w(px(520.))
            .child(
                div()
                    .id("events")
                    .max_h(height)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(none)
                    .children(cards),
            )
            .footer(div().flex().justify_end().child(plan))
    });
}

fn card(app: &Entity<Earlybird>, server: ServerId, n: usize, row: Row, cx: &App) -> AnyElement {
    let p = palette(cx);
    let (id, coming) = (row.id, row.coming);
    let on_now = row.plan.starts <= now_ms();
    let people = match row.going.len() {
        0 => "Nobody has said they are coming".to_owned(),
        1..=6 => format!("Coming: {}", row.going.join(", ")),
        more => format!("Coming: {} and {} more", row.going[..5].join(", "), more - 5),
    };
    let place = row.place.map_or(String::new(), |place| format!(" · in {place}"));
    let answer = {
        let app = app.clone();
        Button::new(("going", n))
            .small()
            .icon(Icon::new(if coming { IconName::Check } else { IconName::Plus }))
            .label(if coming { "Coming" } else { "I'm coming" })
            .accessibility_label(format!("{} {}", if coming { "Not coming to" } else { "Coming to" }, row.plan.name))
            .selected(coming)
            .when(coming, |this| this.primary())
            .on_click(move |_, window, cx| {
                app.update(cx, |app, cx| {
                    let result = app.client.act(server, |node| node.attend(server, id, !coming));
                    app.report(result, window, cx);
                });
            })
    };
    let change = row.mine.then(|| {
        let (first, second, plan, room) = (app.clone(), app.clone(), row.plan.clone(), row.room);
        let edit = Button::new(("change", n))
            .small()
            .ghost()
            .icon(Icon::new(IconName::Pencil))
            .accessibility_label(format!("Change {}", row.plan.name))
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                first.update(cx, |_, cx| edit(server, Some((id, plan.clone())), room, window, cx));
            });
        let drop = Button::new(("call-off", n))
            .small()
            .ghost()
            .icon(Icon::new(IconName::Trash))
            .accessibility_label(format!("Call off {}", row.plan.name))
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                second.update(cx, |_, cx| {
                    dialogs::confirm(
                        "Call this off?",
                        "It disappears for everyone, with who said they were coming.",
                        "Call it off",
                        move |app, window, cx| {
                            let result = app.client.act(server, |node| node.call_off(server, id));
                            app.report(result, window, cx);
                        },
                        window,
                        cx,
                    );
                });
            });
        div().flex().child(edit).child(drop)
    });
    div()
        .id(("event", n))
        .aria_label(format!("Event {}", row.plan.name))
        .test_support()
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .rounded(px(8.))
        .bg(p.surface)
        .border_1()
        .border_color(if on_now { p.online } else { p.border })
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if on_now { p.online } else { p.secondary })
                .child(format!("{}{}{place}", if on_now { "On now · " } else { "" }, when(&row.plan))),
        )
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.bright)
                .child(row.plan.name.clone()),
        )
        .children((!row.plan.about.trim().is_empty()).then(|| div().text_color(p.text).child(row.plan.about.clone())))
        .child(div().text_size(px(12.)).text_color(p.muted).child(format!("{people} · planned by {}", row.by)))
        .child(div().flex().items_center().gap_2().child(answer).child(div().flex_1()).children(change))
        .into_any_element()
}

/// Planning something, or changing it.
struct Planner {
    app: Entity<Earlybird>,
    server: ServerId,
    change: Option<EventId>,
    name: Entity<InputState>,
    about: Entity<TextareaState>,
    day: Entity<InputState>,
    at: Entity<InputState>,
    lasts: u64,
    channel: Option<EventId>,
    /// It has a channel of its own already.
    room: bool,
    /// Whether to give it one: for text, or for voice.
    own: Option<bool>,
    problem: Option<SharedString>,
}

fn edit(
    server: ServerId,
    change: Option<(EventId, Gathering)>,
    room: bool,
    window: &mut Window,
    cx: &mut Context<Earlybird>,
) {
    let app = cx.entity();
    // On the hour, at least an hour from now.
    let hour = 60 * MINUTE;
    let (id, plan) = change.map_or_else(
        || {
            let starts = (now_ms() / hour + 2) * hour;
            let (name, about) = (String::new(), String::new());
            (None, Gathering { name, about, starts, ends: starts + 2 * hour, channel: None })
        },
        |(id, plan)| (Some(id), plan),
    );
    let planner = cx.new(|cx| {
        let mut input = |placeholder: &'static str, value: String| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let starts = local(plan.starts);
        let name = input("Film night", plan.name.clone());
        let day = input("2027-01-31", starts.format("%Y-%m-%d").to_string());
        let at = input("20:00", starts.format("%H:%M").to_string());
        let about = plan.about.clone();
        let about = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 5).placeholder("What to know or bring").default_value(about)
        });
        dialogs::focus_later(&name, window, cx);
        let (lasts, channel) = (plan.ends - plan.starts, plan.channel);
        Planner { app, server, change: id, name, about, day, at, lasts, channel, room, own: None, problem: None }
    });
    let title = if id.is_some() { "Change an event" } else { "Plan something" };
    window.open_dialog(cx, move |dialog, _, _| dialog.title(title).w(px(500.)).child(planner.clone()));
}

/// The moment someone means by a day and a time on their own clock.
fn moment(day: &str, at: &str) -> Option<u64> {
    let day = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").ok()?;
    let at = NaiveTime::parse_from_str(at.trim(), "%H:%M").ok()?;
    // When clocks go forward an hour does not exist: nothing can be planned in it.
    u64::try_from(Local.from_local_datetime(&day.and_time(at)).earliest()?.timestamp_millis()).ok()
}

impl Planner {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(starts) = moment(&self.day.read(cx).value(), &self.at.read(cx).value()) else {
            self.problem = Some("Write the day like 2027-01-31 and the time like 20:00.".into());
            return;
        };
        let gathering = Gathering {
            name: self.name.read(cx).value().trim().to_owned(),
            about: self.about.read(cx).value().trim().to_owned(),
            starts,
            ends: starts + self.lasts,
            channel: self.channel,
        };
        let (server, change, own) = (self.server, self.change, self.own);
        let result = self.app.update(cx, |app, cx| {
            cx.notify();
            let (mut planned, name) = (change, gathering.name.clone());
            app.client.act(server, |node| {
                let event = node.schedule(server, change, gathering)?;
                planned = planned.or(Some(event.id()));
                Ok(event)
            })?;
            match own.zip(planned) {
                Some((voice, id)) => {
                    let name = channels::neat(&name, voice);
                    app.client.act(server, |node| node.open_for(server, id, &name, voice))
                }
                None => Ok(()),
            }
        });
        match result {
            Ok(()) => {
                window.close_dialog(cx);
                self.app.update(cx, |app, cx| {
                    app.refresh(window, cx);
                    open(server, window, cx);
                });
            }
            Err(error) => self.problem = Some(format!("That did not work: {error:#}.").into()),
        }
    }
}

impl Render for Planner {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let places: Vec<_> = {
            let app = self.app.read(cx);
            let node = app.client.node();
            let channels = node.server(&self.server).map_or_else(Vec::new, |s| s.channels.clone());
            let lasting = |c: &Channel| c.kind != ChannelKind::Thread && c.gathering.is_none();
            let named = channels.into_iter().filter(lasting).map(|c| (Some(c.id), c.name));
            std::iter::once((None, "Nowhere set".to_owned())).chain(named).collect()
        };
        let part = |heading: &'static str, cx: &App| div().flex().flex_col().gap_2().child(small_heading(heading, cx));
        let mut lengths = LENGTHS.map(|(length, label)| (length, label.to_owned())).to_vec();
        if !lengths.iter().any(|(length, _)| *length == self.lasts) {
            lengths.push((self.lasts, format!("{} minutes", self.lasts / MINUTE)));
        }
        let lengths = lengths.into_iter().enumerate().map(|(n, (length, label))| {
            let on = length == self.lasts;
            Button::new(("lasts", n)).small().label(label).selected(on).when(on, |this| this.primary()).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.lasts = length;
                    cx.notify();
                }),
            )
        });
        let places_in = places.into_iter().enumerate().map(|(n, (id, label))| {
            let on = id == self.channel && self.own.is_none();
            Button::new(("place", n)).small().label(label).selected(on).when(on, |this| this.primary()).on_click(
                cx.listener(move |this, _, _, cx| {
                    (this.channel, this.own) = (id, None);
                    cx.notify();
                }),
            )
        });
        let own = [(false, "A text channel of its own"), (true, "A voice channel of its own")].map(|(voice, label)| {
            let on = self.own == Some(voice);
            Button::new(label).small().label(label).selected(on).when(on, |this| this.primary()).on_click(cx.listener(
                move |this, _, _, cx| {
                    (this.channel, this.own) = (None, Some(voice));
                    cx.notify();
                },
            ))
        });
        let where_about = match (self.room, self.own) {
            (true, _) => Some("It has a channel of its own, which opens a little before it starts."),
            (_, Some(_)) => Some("It opens 15 minutes before the start and closes at the end. What was said stays."),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(part("NAME", cx).child(Input::new(&self.name)))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(part("DAY", cx).flex_1().child(Input::new(&self.day)))
                    .child(part("STARTS AT, ON YOUR CLOCK", cx).flex_1().child(Input::new(&self.at))),
            )
            .child(part("LASTS", cx).child(div().flex().flex_wrap().gap_2().children(lengths)))
            .child(
                part("WHERE", cx)
                    .when(!self.room, |this| {
                        let places = div().id("places").max_h(px(90.)).overflow_y_scroll().flex().flex_wrap().gap_2();
                        this.child(places.children(places_in).children(own))
                    })
                    .children(where_about.map(|about| div().text_size(px(12.)).text_color(p.muted).child(about))),
            )
            .child(part("ABOUT IT", cx).child(Textarea::new(&self.about)))
            .children(self.problem.clone().map(|problem| {
                div().id("event-problem").aria_label(problem.clone()).test_support().text_color(p.danger).child(problem)
            }))
            .child(
                div().flex().justify_end().child(
                    Button::new("save-event")
                        .primary()
                        .label("Save event")
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                ),
            )
    }
}

/// What to say about something that starts at `starts`, having last looked at `before`.
fn due(starts: u64, before: u64, now: u64) -> Option<&'static str> {
    if before < starts && starts <= now && now - starts < STALE {
        return Some("starts now");
    }
    let warn = starts.saturating_sub(WARNING);
    (before < warn && warn <= now && now + MINUTE < starts).then_some("starts soon")
}

impl Earlybird {
    /// Says what is about to start, to those who said they would come.
    pub fn announce_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let before = std::mem::replace(&mut self.looked_at_events, now);
        let found: Vec<(ServerId, String)> = {
            let node = self.client.node();
            let me = node.me();
            let servers = node.my_servers();
            let states = servers.iter().filter_map(|id| node.server(id).map(|state| (*id, state)));
            states
                .flat_map(|(id, state)| state.scheduled.iter().map(move |one| (id, state, one)))
                .filter(|(_, _, one)| one.going.contains(&me))
                .filter_map(|(id, state, one)| {
                    let word = due(one.plan.starts, before, now)?;
                    Some((id, format!("{} {word}, at {} ({})", one.plan.name, time(one.plan.starts), state.name)))
                })
                .collect()
        };
        for (server, message) in found {
            let app = cx.entity();
            let note = Notification::info(message).autohide(false).on_click(move |_, window, cx| {
                app.update(cx, |_, cx| open(server, window, cx));
            });
            window.push_notification(note, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MINUTE, due, local, moment};

    #[test]
    fn a_start_is_announced_twice_and_never_late() {
        let start = 100 * MINUTE;
        let said = |before: u64, now: u64| due(start, before * MINUTE, now * MINUTE);
        assert_eq!(said(80, 89), None);
        assert_eq!(said(89, 90), Some("starts soon"));
        assert_eq!(said(90, 91), None);
        assert_eq!(said(99, 100), Some("starts now"));
        assert_eq!(said(100, 101), None);
        // The PC slept through both, a little or a lot.
        assert_eq!(said(80, 103), Some("starts now"));
        assert_eq!(said(80, 200), None);
        // Opened just before it starts: one message, not two.
        assert_eq!(said(80, 99), None);
    }

    #[test]
    fn days_and_times_people_write() {
        let at = moment(" 2027-03-10 ", "20:05").unwrap();
        assert_eq!(local(at).format("%Y-%m-%d %H:%M").to_string(), "2027-03-10 20:05");
        for (day, at) in [("10/03/2027", "20:00"), ("2027-02-30", "20:00"), ("2027-03-10", "25:00"), ("", "")] {
            assert!(moment(day, at).is_none(), "{day} {at}");
        }
    }
}
