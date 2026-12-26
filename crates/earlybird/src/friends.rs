//! The friends page: who is here, who asks, and adding someone.

use std::collections::BTreeSet;

use anyhow::{Result, anyhow};
use earlybird_core::{Friend, FriendNews, Key, Node, Standing};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, is_skies};
use crate::dialogs::{big_code, confirm, focus_later};
use crate::ease::Reachable;
use crate::model::Who;
use crate::notices::{Notice, Target};
use crate::profile::{self, Pointed, face_and_sign, small_heading};
use crate::sidebar::{count_badge, heading, tool};
use crate::theme::palette;
use crate::{chat, home, menus, replies, skies};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Online,
    All,
    Pending,
    Add,
}

/// Something that takes a moment, and what came of it.
#[derive(Default)]
enum Said {
    #[default]
    Nothing,
    Waiting,
    Good(SharedString),
    Bad(SharedString),
}

pub struct Page {
    /// Whether it is this page that is open, of our own places. In the plain design nothing else can be.
    pub open: bool,
    pub tab: Tab,
    /// The code someone gave us.
    code: Entity<InputState>,
    words: Entity<InputState>,
    asked: Said,
    mine: Said,
    asking: Task<()>,
    making: Task<()>,
    _typing: [Subscription; 2],
}

impl Page {
    pub fn new(window: &mut Window, cx: &mut Context<Earlybird>) -> Self {
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Earlybird/@…"));
        let words = cx.new(|cx| InputState::new(window, cx).placeholder("Say who you are, if you like"));
        let typing = [&code, &words].map(|input| {
            cx.subscribe_in(input, window, |app: &mut Earlybird, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    app.ask_by_code(window, cx);
                }
            })
        });
        Self {
            open: false,
            tab: Tab::default(),
            code,
            words,
            asked: Said::Nothing,
            mine: Said::Nothing,
            asking: Task::ready(()),
            making: Task::ready(()),
            _typing: typing,
        }
    }

    /// Where one writes someone's code, and a few words to them.
    pub fn boxes(&self) -> [&Entity<InputState>; 2] {
        [&self.code, &self.words]
    }
}

/// How many wait for an answer from us.
pub fn waiting(node: &Node) -> usize {
    node.friends().filter(|friend| friend.standing == Standing::Asking).count()
}

fn stopped<T>(_: impl std::error::Error) -> Result<T> {
    Err(anyhow!("the network has stopped"))
}

impl Earlybird {
    pub fn open_friends(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, move |app, window, cx| app.open_friends(tab, window, cx)) {
            return;
        }
        let from_home = self.at_panels();
        self.go_home(window, cx);
        (self.friends.open, self.friends.tab) = (true, tab);
        if from_home {
            self.moves.grow(None);
        }
        if tab == Tab::Add {
            self.friends.asked = Said::Nothing;
            focus_later(&self.friends.code, window, cx);
        }
        // In Skies everything is on one page.
        if (tab == Tab::Add || is_skies(cx)) && !matches!(self.friends.mine, Said::Good(_) | Said::Waiting) {
            self.show_my_code(false, cx);
        }
        cx.notify();
    }

    /// Opens the page for adding someone, with their code filled in.
    pub fn ask_with(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let there = code.to_owned();
        if self.in_main(cx, move |app, window, cx| app.ask_with(&there, window, cx)) {
            return;
        }
        self.open_friends(Tab::Add, window, cx);
        self.friends.code.update(cx, |input, cx| input.set_value(code.to_owned(), window, cx));
    }

    /// Gets our code, unless it is there already.
    pub fn load_my_code(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.friends.mine, Said::Good(_) | Said::Waiting) {
            self.show_my_code(false, cx);
        }
    }

    pub fn show_my_code(&mut self, fresh: bool, cx: &mut Context<Self>) {
        self.friends.mine = Said::Waiting;
        let made = self.client.friend_code(fresh);
        self.friends.making = cx.spawn(async move |this, cx| {
            let made = made.recv().await.unwrap_or_else(stopped);
            let _ = this.update(cx, |this, cx| {
                this.friends.mine = match made {
                    Ok(code) => Said::Good(code.into()),
                    Err(error) => Said::Bad(format!("Your code cannot be used right now: {error:#}.").into()),
                };
                cx.notify();
            });
        });
        cx.notify();
    }

    fn ask_by_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.friends.code.read(cx).value().trim().to_owned();
        if code.is_empty() || matches!(self.friends.asked, Said::Waiting) {
            return;
        }
        self.friends.asked = Said::Waiting;
        let asked = self.client.ask_friend(&code, &self.friends.words.read(cx).value());
        self.friends.asking = cx.spawn_in(window, async move |this, cx| {
            let asked = asked.recv().await.unwrap_or_else(stopped);
            let _ = this.update_in(cx, |this, window, cx| {
                this.friends.asked = match asked {
                    Ok(key) => {
                        for input in [&this.friends.code, &this.friends.words] {
                            input.update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        Said::Good(this.how_it_went(&key).into())
                    }
                    Err(error) => Said::Bad(format!("That did not work: {error:#}.").into()),
                };
                this.refresh(window, cx);
            });
        });
        cx.notify();
    }

    fn how_it_went(&self, key: &Key) -> String {
        let node = self.client.node();
        let Some(friend) = node.friend(key) else { return "They are not interested.".into() };
        let name = &friend.look.name;
        match (friend.is_friend(), self.client.is_online(key)) {
            (true, _) => format!("You and {name} are friends now."),
            (false, true) => format!("{name} has your request."),
            (false, false) => format!("Your request goes to {name} once you are both online."),
        }
    }

    /// Asks someone on one of our servers.
    pub fn ask_member(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.befriend(key, |node| node.ask_member(key, ""));
        if self.report(result, window, cx) {
            let message = SharedString::from(self.how_it_went(&key));
            window.push_notification((NotificationType::Success, message), cx);
        }
    }

    pub fn answer_friend(&mut self, key: Key, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.befriend(key, |node| node.answer_friend(key, yes));
        self.report(result, window, cx);
    }

    /// Ends a friendship, or takes back a request.
    pub fn end_friendship(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.befriend(key, |node| node.end_friendship(key));
        self.report(result, window, cx);
    }

    /// Says that someone asks to be our friend, or has agreed to be.
    pub fn on_friend_news(&mut self, key: Key, news: FriendNews, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.client.node().friend(&key).map(|friend| friend.look.name.clone());
        let Some(name) = name else { return };
        let all_in_one = self.friends.open && is_skies(cx) && self.pages.is_none();
        if news == FriendNews::Asked && self.server.is_none() && (all_in_one || self.friends.tab == Tab::Pending) {
            // They are looking at it.
            return;
        }
        if self.is_undisturbed() {
            // It waits among the friends.
            return;
        }
        let title = match news {
            FriendNews::Asked => format!("{name} wants to be your friend"),
            FriendNews::Accepted => format!("You and {name} are friends now"),
        };
        let app = cx.entity();
        let (message, tab) = match news {
            FriendNews::Asked => (format!("{name} wants to be your friend. Click here to answer."), Tab::Pending),
            FriendNews::Accepted => (format!("You and {name} are friends now."), Tab::Online),
        };
        let note = Notification::success(message)
            .on_click(move |_, window, cx| app.update(cx, |app, cx| app.open_friends(tab, window, cx)));
        window.push_notification(note, cx);
        let body = if news == FriendNews::Asked { "Click here to answer." } else { "Click here to say hello." }.into();
        self.tell_if_away(Notice { tag: "friends".into(), title, body, target: Target::Friends(tab) }, cx);
    }
}

/// The words for removing someone, wherever that is chosen.
pub fn confirm_ending(key: Key, window: &mut Window, cx: &mut Context<Earlybird>) {
    confirm(
        "Remove this friend?",
        "You disappear from each other's friends. You can still meet on servers you are both on, and ask again later.",
        "Remove",
        move |app, window, cx| app.end_friendship(key, window, cx),
        window,
        cx,
    );
}

fn tab_button(app: &Earlybird, tab: Tab, waiting: usize, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let p = palette(cx);
    let (id, label) = match tab {
        Tab::Online => ("tab-online", "Online"),
        Tab::All => ("tab-all", "All"),
        Tab::Pending => ("tab-pending", "Pending"),
        Tab::Add => ("tab-add", "Add friend"),
    };
    let open = app.friends.tab == tab;
    let add = tab == Tab::Add;
    div()
        .id(id)
        .aria_label(label)
        .test_support()
        .flex_none()
        .h(px(28.))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .rounded(corner(6., cx))
        .cursor_pointer()
        .reachable(cx)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .map(|this| match (add, open) {
            (true, false) => this.bg(p.accent).text_color(p.on_accent).hover(|s| s.opacity(0.9)),
            (true, true) => this.bg(p.active).text_color(p.link),
            (false, true) => this.bg(p.active).text_color(p.bright),
            (false, false) => this.text_color(p.secondary).hover(|s| s.bg(p.hover).text_color(p.text)),
        })
        .child(label)
        .when(tab == Tab::Pending && waiting > 0, |this| this.child(count_badge(waiting, cx)))
        .on_click(cx.listener(move |app, _, window, cx| app.open_friends(tab, window, cx)))
}

/// Someone in one of the lists, with what can be done on the right.
fn person(
    app: &Earlybird,
    n: usize,
    who: &Who,
    below: String,
    actions: Vec<Button>,
    cx: &mut Context<Earlybird>,
) -> Stateful<Div> {
    let p = palette(cx);
    let at = Pointed::Member(who.key);
    let photo = face_and_sign(app, who, 32., app.pointed == Some(at), p.bg, cx);
    div()
        .id(("friend", n))
        .aria_label(format!("Friend {}", who.name))
        .flex_none()
        .px_3()
        .min_h(px(58.))
        .flex()
        .items_center()
        .gap_3()
        .rounded(corner(8., cx))
        .hover(|s| s.bg(p.hover))
        .on_hover(cx.listener(move |app, over, _, cx| app.point(at, *over, cx)))
        .child(photo)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.bright)
                        .child(who.name.clone()),
                )
                .child(div().text_size(px(13.)).text_color(p.secondary).truncate().child(below)),
        )
        .child(div().flex_none().flex().gap_2().children(actions))
}

/// What a list says while there is nobody in it.
fn nobody(app: &Earlybird, text: &'static str, add: bool, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_4()
        .child(app.crow(96., cx))
        .child(div().max_w(px(380.)).text_center().text_color(p.secondary).child(text))
        .when(add, |this| {
            this.child(
                Button::new("add-first")
                    .primary()
                    .label("Add a friend")
                    .on_click(cx.listener(|app, _, window, cx| app.open_friends(Tab::Add, window, cx))),
            )
        })
}

fn doing(app: &Earlybird, key: &Key) -> String {
    match app.client.is_online(key) {
        true => app.doing(key).unwrap_or_else(|| "Online".into()),
        false => "Offline".into(),
    }
}

pub fn sorted(node: &Node, friends: Vec<Friend>) -> Vec<(Who, Friend)> {
    let mut people: Vec<_> = friends.into_iter().map(|friend| (Who::befriended(node, &friend), friend)).collect();
    people.sort_by_key(|(who, _)| who.name.to_lowercase());
    people
}

fn list_of_friends(app: &Earlybird, all: bool, cx: &mut Context<Earlybird>) -> AnyElement {
    let friends: Vec<Friend> = app.client.node().friends().filter(|friend| friend.is_friend()).cloned().collect();
    if friends.is_empty() {
        let text = "Friends show up here. You can write to each other and see who is around, \
                    without being on a server together.";
        return nobody(app, text, true, cx).into_any_element();
    }
    let shown = sorted(&app.client.node(), friends);
    let shown: Vec<_> = shown.into_iter().filter(|(who, _)| all || app.client.is_online(&who.key)).collect();
    if shown.is_empty() {
        return nobody(app, "None of your friends are here right now.", false, cx).into_any_element();
    }
    let mut list = div().flex().flex_col().child(section(if all { "ALL FRIENDS" } else { "ONLINE" }, shown.len(), cx));
    for (n, (who, _)) in shown.iter().enumerate() {
        let key = who.key;
        // Each button needs a name of its own, to be told apart from the others.
        let message = tool("write", IconName::MessageCircle, "Message")
            .accessibility_label(format!("Message {}", who.name))
            .on_click(cx.listener(move |app, _, window, cx| app.message(key, window, cx)));
        let profile = tool("profile", IconName::User, "Profile")
            .accessibility_label(format!("Profile of {}", who.name))
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                profile::show(app, key, None, window, cx);
            }));
        list = list.child(menus::on_person(
            person(app, n, who, doing(app, &key), vec![message, profile], cx)
                .cursor_pointer()
                .test_support()
                .on_click(cx.listener(move |app, _, window, cx| app.message(key, window, cx))),
            None,
            key,
            cx,
        ));
    }
    list.into_any_element()
}

fn section(title: &str, count: usize, cx: &App) -> Div {
    div().px_3().pt_4().pb_2().flex().child(heading(format!("{title} — {count}"), cx))
}

/// What is said about someone who is no friend yet, and what can be done.
pub fn waiting_for(app: &Earlybird, friend: &Friend, cx: &mut Context<Earlybird>) -> (String, Vec<Button>) {
    let (key, name) = (friend.key, friend.look.name.clone());
    let accept = Button::new("accept")
        .small()
        .primary()
        .label("Accept")
        .accessibility_label(format!("Accept {name}"))
        .on_click(cx.listener(move |app, _, window, cx| app.answer_friend(key, true, window, cx)));
    match friend.standing {
        Standing::Asked { .. } => {
            let there = app.client.is_online(&key);
            let below = if there { "Has your request" } else { "Gets your request once you are both online" };
            let cancel = Button::new("take-back")
                .small()
                .label("Cancel")
                .accessibility_label(format!("Cancel the request to {name}"))
                .on_click(cx.listener(move |app, _, window, cx| app.end_friendship(key, window, cx)));
            (below.to_owned(), vec![cancel])
        }
        Standing::Asking => {
            let ignore = Button::new("ignore")
                .small()
                .label("Ignore")
                .accessibility_label(format!("Ignore {name}"))
                .on_click(cx.listener(move |app, _, window, cx| app.answer_friend(key, false, window, cx)));
            let words = &friend.words;
            let below = if words.is_empty() { "Wants to be your friend".into() } else { words.clone() };
            (below, vec![accept, ignore])
        }
        _ => ("They are not told".to_owned(), vec![accept]),
    }
}

fn list_of_requests(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let all: Vec<Friend> = app.client.node().friends().filter(|friend| !friend.is_friend()).cloned().collect();
    if all.is_empty() {
        return nobody(app, "Nobody is waiting for an answer.", false, cx).into_any_element();
    }
    let kind = |wanted: fn(&Standing) -> bool| {
        sorted(&app.client.node(), all.iter().filter(|friend| wanted(&friend.standing)).cloned().collect())
    };
    let groups = [
        ("THEY ASKED YOU", kind(|standing| *standing == Standing::Asking)),
        ("YOU ASKED THEM", kind(|standing| matches!(standing, Standing::Asked { .. }))),
        ("IGNORED", kind(|standing| *standing == Standing::Ignored)),
    ];
    let mut list = div().flex().flex_col();
    let mut n = 0;
    for (title, people) in groups.into_iter().filter(|(_, people)| !people.is_empty()) {
        list = list.child(section(title, people.len(), cx));
        for (who, friend) in people {
            let (below, actions) = waiting_for(app, &friend, cx);
            list = list.child(menus::on_person(
                person(app, n, &who, below, actions, cx).test_support(),
                None,
                who.key,
                cx,
            ));
            n += 1;
        }
    }
    list.into_any_element()
}

/// What came of asking someone by their code.
pub fn outcome(app: &Earlybird, cx: &App) -> Option<AnyElement> {
    let p = palette(cx);
    let (text, colour) = match &app.friends.asked {
        Said::Good(text) => (text.clone(), p.online),
        Said::Bad(text) => (text.clone(), p.danger),
        Said::Nothing | Said::Waiting => return None,
    };
    let said = div().id("asked").aria_label(text.clone()).test_support().text_color(colour).child(text);
    Some(said.into_any_element())
}

pub fn ask(app: &Earlybird, label: &'static str, cx: &mut Context<Earlybird>) -> Button {
    let busy = matches!(app.friends.asked, Said::Waiting);
    Button::new("ask")
        .label(if busy { "Looking them up…" } else { label })
        .disabled(busy)
        .on_click(cx.listener(|app, _, window, cx| app.ask_by_code(window, cx)))
}

/// Our own code, or what there is instead. `large`: so that it can be read out from across a table.
pub fn my_code(app: &Earlybird, large: bool, cx: &App) -> AnyElement {
    let p = palette(cx);
    match &app.friends.mine {
        Said::Good(code) if large => big_code("friend-code", code, cx),
        Said::Good(code) => div()
            .id("friend-code")
            .aria_label(code.clone())
            .test_support()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(17.))
            .text_color(p.bright)
            .child(code.clone())
            .into_any_element(),
        Said::Bad(problem) => div().text_color(p.danger).child(problem.clone()).into_any_element(),
        Said::Nothing | Said::Waiting => {
            div().py_4().flex().justify_center().child(Spinner::new().color(p.secondary)).into_any_element()
        }
    }
}

pub fn copy_mine(app: &Earlybird) -> Option<Button> {
    let Said::Good(code) = &app.friends.mine else { return None };
    let code = code.clone();
    Some(Button::new("copy-code").icon(Icon::new(IconName::Copy)).label("Copy code").on_click(move |_, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
        window.push_notification((NotificationType::Success, SharedString::from("Friend code copied")), cx);
    }))
}

pub fn renew_mine(app: &Earlybird, cx: &mut Context<Earlybird>) -> Button {
    let ask = |window: &mut Window, cx: &mut Context<Earlybird>| {
        confirm(
            "Make a new friend code?",
            "The one you have now stops working. Your friends stay your friends.",
            "Make a new one",
            |app, _, cx| app.show_my_code(true, cx),
            window,
            cx,
        );
    };
    Button::new("new-code")
        .ghost()
        .label("Make a new one")
        .disabled(matches!(app.friends.mine, Said::Waiting))
        .on_click(cx.listener(move |_, _, window, cx| ask(window, cx)))
}

/// People on our servers who are no friends, and were not asked either.
pub fn strangers(app: &Earlybird) -> Vec<Who> {
    let node = app.client.node();
    let strangers: BTreeSet<Key> = node.known_members().into_iter().filter(|key| node.friend(key).is_none()).collect();
    let mut known: Vec<_> = strangers.iter().filter_map(|key| Who::find(&node, None, key)).collect();
    known.sort_by_key(|who| who.name.to_lowercase());
    known
}

pub fn add_known(who: &Who, cx: &mut Context<Earlybird>) -> Button {
    let key = who.key;
    Button::new("add")
        .small()
        .label("Add friend")
        .accessibility_label(format!("Add {}", who.name))
        .on_click(cx.listener(move |app, _, window, cx| app.ask_member(key, window, cx)))
}

/// Asking someone by their code, giving out ours, and asking people we know from servers.
fn adding(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    let p = palette(cx);
    let title = |text| div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(p.bright).child(text);
    let about = |text| div().text_color(p.secondary).child(text);
    let part = || div().flex().flex_col().gap_3();
    let ask = part()
        .child(title("Add a friend"))
        .child(about("Type the friend code they gave you. You need not be on a server together."))
        .children(app.friends.boxes().map(Input::new))
        .children(outcome(app, cx))
        .child(div().flex().justify_end().child(ask(app, "Send request", cx).primary()));
    let mine = part()
        .child(title("Your friend code"))
        .child(about("Give it to someone and they can ask to be your friend. You decide each time."))
        .child(my_code(app, true, cx))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(renew_mine(app, cx))
                .children(copy_mine(app).map(ButtonVariants::primary)),
        );
    let known = strangers(app);
    let known = (!known.is_empty()).then(|| {
        let rows = known.iter().enumerate().map(|(n, who)| {
            let add = add_known(who, cx);
            let row = person(app, n, who, doing(app, &who.key), vec![add], cx).test_support();
            menus::on_person(row, None, who.key, cx).into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        div().flex().flex_col().gap_1().child(small_heading("ON YOUR SERVERS", cx)).children(rows)
    });

    let line = || div().h(px(1.)).w_full().bg(p.border);
    div()
        .w_full()
        .max_w(px(640.))
        .mx_auto()
        .px_3()
        .py_5()
        .flex()
        .flex_col()
        .gap_5()
        .child(ask)
        .child(line())
        .child(mine)
        .children(known.map(|known| div().flex().flex_col().gap_5().child(line()).child(known)))
        .into_any_element()
}

/// Opens this page where there is something to do, or else where it was left.
pub fn go(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let kept = if is_skies(cx) { Tab::Online } else { app.friends.tab };
    let tab = if waiting(&app.client.node()) > 0 { Tab::Pending } else { kept };
    app.open_friends(tab, window, cx);
}

/// The row that opens this page, for the column at home.
pub fn row(app: &Earlybird, cx: &mut Context<Earlybird>) -> impl IntoElement + use<> {
    let waiting = waiting(&app.client.node());
    let open = app.server.is_none() && !app.on_stage();
    crate::sidebar::place("friends", IconName::Users, "Friends".into(), open, waiting > 0, cx)
        .aria_label("Friends")
        .test_support()
        .on_click(cx.listener(|app, _, window, cx| go(app, window, cx)))
        .when(waiting > 0, |this| this.child(count_badge(waiting, cx)))
}

pub fn view(app: &Earlybird, cx: &mut Context<Earlybird>) -> AnyElement {
    if is_skies(cx) {
        return skies::friends::page(app, cx);
    }
    let p = palette(cx);
    let (waiting, new_here) = {
        let node = app.client.node();
        (waiting(&node), node.is_unused())
    };
    // Someone with nothing yet is shown how to begin, until they choose.
    if new_here && app.friends.tab != Tab::Add {
        return home::start(app, cx);
    }
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child(Icon::new(IconName::Users).size(px(20.)).text_color(p.muted))
        .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).text_color(p.bright).child("Friends"))
        .child(div().mx_2().w(px(1.)).h(px(22.)).bg(p.border))
        .children([Tab::Online, Tab::All, Tab::Pending, Tab::Add].map(|tab| tab_button(app, tab, waiting, cx)));
    let said = (app.friends.tab == Tab::Online).then(|| replies::on_servers(app, cx)).flatten();
    let body = match app.friends.tab {
        Tab::Online => list_of_friends(app, false, cx),
        Tab::All => list_of_friends(app, true, cx),
        Tab::Pending => list_of_requests(app, cx),
        Tab::Add => adding(app, cx),
    };
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(p.bg)
        .child(chat::header(title, None, cx))
        .child(
            div()
                .id("friends-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_4()
                .pb_4()
                .flex()
                .flex_col()
                .children(said)
                .child(body),
        )
        .into_any_element()
}
