//! What was said last on each of our servers, shown at home, and answering it from there.

use std::collections::HashMap;

use earlybird_core::{ChannelKind, EventId, Node, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Earlybird, unread};
use crate::design::{corner, is_skies, style};
use crate::ease::Reachable;
use crate::format::hex;
use crate::skies::{Kind, button};
use crate::theme::palette;
use crate::{channels, emoji, model, tags};

/// A channel and the message in it that is answered.
type About = (EventId, EventId);

/// What was said last on a server.
pub struct Last {
    about: About,
    /// Who said it. Nobody, if it was us or if it is gone.
    who: Option<String>,
    /// Who said it and where.
    pub title: String,
    pub text: String,
    /// Whether anyone can write there now.
    open: bool,
}

/// `about`: what is being answered already, which stays even if something newer is said meanwhile.
fn last(node: &Node, server: &ServerId, about: Option<About>) -> Option<Last> {
    let state = node.server(server)?;
    let held = about.and_then(|(channel, id)| Some((state.channel(&channel)?, id)));
    let (channel, id) = held.or_else(|| {
        let channels = state.channels_of(ChannelKind::Text);
        let newest = channels.filter_map(|channel| Some((channel, state.messages(&channel.id).last()?)));
        newest.max_by_key(|(_, message)| message.ts).map(|(channel, message)| (channel, message.id))
    })?;
    let message = state.message(&id);
    let who = message.filter(|m| m.author != node.me()).map(|m| state.name_of(&m.author));
    let title = match (&who, message) {
        (Some(who), _) => format!("{who} in {}", channel.name),
        (None, Some(_)) => format!("You in {}", channel.name),
        (None, None) => format!("In {}", channel.name),
    };
    Some(Last {
        about: (channel.id, id),
        who,
        title,
        text: message.map_or_else(|| "Deleted message".into(), |m| model::preview(state, &m.text)),
        open: channels::closed(state, channel).is_none() && !node.is_catching_up(server),
    })
}

/// Where a server is answered from home.
pub struct Answer {
    input: Entity<InputState>,
    about: Option<About>,
    hint: &'static str,
    _typing: Subscription,
}

pub type Answers = HashMap<ServerId, Answer>;

impl Earlybird {
    pub fn last_on(&self, server: &ServerId) -> Option<Last> {
        last(&self.client.node(), server, self.answers.get(server).and_then(|answer| answer.about))
    }

    /// Whether something is written in the box of a server, and not sent yet.
    pub fn is_answering(&self, server: &ServerId) -> bool {
        self.answers.get(server).is_some_and(|answer| answer.about.is_some())
    }

    /// Has a box ready for each of our servers.
    pub fn keep_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.main.is_some() {
            return;
        }
        let servers = self.client.node().my_servers();
        self.answers.retain(|server, _| servers.contains(server));
        for server in servers {
            // Who and where is right above it. There is little room for a hint in a small window.
            let hint = match self.last_on(&server) {
                Some(Last { who: Some(_), .. }) => "Reply",
                Some(_) => "Write",
                None => "",
            };
            let answer = self.answers.entry(server).or_insert_with(|| {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
                let typing = cx.subscribe_in(&input, window, move |app, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => app.send_answer(server, window, cx),
                    InputEvent::Change => {
                        let empty = input.read(cx).value().trim().is_empty();
                        app.answering(server, !empty);
                        cx.notify();
                    }
                    _ => {}
                });
                Answer { input, about: None, hint, _typing: typing }
            });
            if answer.hint != hint {
                answer.hint = hint;
                answer.input.update(cx, |input, cx| input.set_placeholder(hint, window, cx));
            }
        }
    }

    /// Whoever writes answers what they saw when they began.
    fn answering(&mut self, server: ServerId, on: bool) {
        let newest = self.last_on(&server).map(|last| last.about);
        if let Some(answer) = self.answers.get_mut(&server) {
            answer.about = if on { newest } else { None };
        }
    }

    fn send_answer(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((last, answer)) = self.last_on(&server).zip(self.answers.get(&server)) else { return };
        let input = answer.input.clone();
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return input.update(cx, |input, cx| input.focus(window, cx));
        }
        let (channel, id) = last.about;
        let text = tags::encode(&text, &tags::people(&self.client.node(), &server));
        let text = emoji::encode(&text, &self.typed_emoji(Some(server)));
        // Our own message is not something to answer: this comes after it.
        let replying: &[EventId] = if last.who.is_some() { &[id] } else { &[] };
        let result = self.client.act(server, |node| node.answer(server, channel, &text, replying));
        if result.is_ok() {
            self.saw_only(server, channel, id);
            self.answering(server, false);
            input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        }
        self.report(result, window, cx);
    }

    /// If this was all that was new in a channel, nothing is any more. What else is new has not been seen at home.
    fn saw_only(&self, server: ServerId, channel: EventId, id: EventId) {
        let node = self.client.node();
        let Some(ts) = node.server(&server).and_then(|state| state.message(&id)).map(|message| message.ts) else {
            return;
        };
        let mut new = crate::app::unread_there(&node, &server, &channel);
        let only = new.next().is_some_and(|message| message.id == id) && new.next().is_none();
        drop(new);
        if only && unread(&node, &server, &channel) == 1 {
            drop(node);
            self.tell_read(server, channel);
            let node = self.client.node();
            let _ = node.set_setting(&format!("read/{}", hex(&channel)), &ts.to_string());
        }
    }
}

/// What was said, in so many lines at most. A click goes there.
pub fn said(
    server: ServerId,
    name: &str,
    last: &Last,
    lines: usize,
    cx: &mut Context<Earlybird>,
) -> impl IntoElement + Styled + use<> {
    let (channel, id) = last.about;
    let size = if is_skies(cx) { 17. } else { 14. };
    div()
        .id(ElementId::Name(format!("said-{}", hex(&server)).into()))
        .aria_label(format!("Last on {name}: {}: {}", last.title, last.text))
        .test_support()
        .min_w_0()
        .cursor_pointer()
        .reachable(cx)
        .child(
            div()
                .truncate()
                .text_size(px(size))
                .line_height(px(23.))
                .font_weight(FontWeight::BOLD)
                .child(last.title.clone()),
        )
        .child(
            div()
                .text_size(px(size - 2.))
                .line_height(px(LINE))
                .map(|this| if lines > 1 { this.line_clamp(lines).text_ellipsis() } else { this.truncate() })
                .child(last.text.clone()),
        )
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            app.show_message((server, channel), id, window, cx);
        }))
}

/// How high a line of what was said is, and the one above it that says who.
pub const LINE: f32 = 21.;
pub const WHO: f32 = 23.;

/// The box to answer in. None where nobody can write now.
pub fn write(
    app: &Earlybird,
    server: ServerId,
    name: &str,
    last: &Last,
    high: f32,
    cx: &mut Context<Earlybird>,
) -> Option<Div> {
    let answer = app.answers.get(&server).filter(|_| last.open)?;
    let skies = is_skies(cx);
    let p = palette(cx);
    // By day, dark words need a light box. On a view it is dark all around.
    let (over, words) = match (skies, style(cx).night) {
        (true, true) => (white().opacity(0.13), white()),
        (true, false) => (white(), p.text),
        (false, _) => (p.bg, p.text),
    };
    let round = px(if skies { 14. } else { 8. });
    let send = button("send-answer", Kind::OnCall, cx)
        .h(px(high))
        .w(px(high))
        .px_0()
        .rounded(round)
        .when(!skies, |this| this.bg(p.field))
        .icon(Icon::new(IconName::SendHorizontal).size(px(18.)).text_color(if skies { white() } else { p.bright }))
        .tooltip("Send")
        .accessibility_label(format!("Send to {name}"))
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            app.send_answer(server, window, cx);
        }));
    let input = Input::new(&answer.input)
        .appearance(false)
        .aria_label(format!("Write on {name}"))
        .text_size(px(15.))
        .text_color(words);
    Some(
        div()
            // What it is on can be clicked and dragged. This is neither.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(high))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .rounded(round)
                    .bg(over)
                    .cursor_text()
                    .child(input),
            )
            .child(send),
    )
}

/// What was said last on these of our servers, at home in Simple.
pub fn on_servers(app: &Earlybird, shown: impl Fn(&ServerId) -> bool, cx: &mut Context<Earlybird>) -> Option<Div> {
    let p = palette(cx);
    let servers: Vec<_> = {
        let node = app.client.node();
        let named = |id: ServerId| Some((id, node.server(&id)?.name.clone()));
        node.my_servers().into_iter().filter(|id| shown(id)).filter_map(named).collect()
    };
    let mut rows = Vec::new();
    for (server, name) in servers {
        let Some(last) = app.last_on(&server) else { continue };
        let said = said(server, &name, &last, 1, cx).flex_1().text_color(p.text);
        let place = div().truncate().text_size(px(12.)).text_color(p.muted).child(name.clone());
        rows.push(
            div()
                .id(ElementId::Name(format!("last-{}", hex(&server)).into()))
                .p_3()
                .flex()
                .items_center()
                .gap_4()
                .rounded(corner(8., cx))
                .bg(p.surface)
                .child(div().flex_1().min_w_0().child(place).child(said))
                .children(write(app, server, &name, &last, 40., cx).map(|this| this.w(relative(0.45)).flex_none())),
        );
    }
    let title = crate::sidebar::heading("Said last".to_owned(), cx);
    (!rows.is_empty())
        .then(|| div().flex_none().flex().flex_col().gap_2().child(div().px_3().pt_4().child(title)).children(rows))
}
