//! Windows notifications: what a friend wrote, a call that starts, a friend who asks, an event. Only while no window of
//! Earlybird has the keyboard, as the window says all of it by itself. For that, there is a pop-up in the window about
//! private messages, and those that name us, in another conversation than the one on screen.
//!
//! The toolkit has some too, but it gives the whole program another name in the taskbar for them, apart from an icon that
//! is pinned there, and does not show the crow.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};

use anyhow::Result;
use async_channel::Sender;
use earlybird_core::{ChannelKind, EventId, Node, ServerId, Tag, tags_in};
use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, SharedString, Window};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW};
use windows::core::{HSTRING, IInspectable, h};

use crate::app::{Earlybird, unread_there};
use crate::aside;
use crate::format::hex;
use crate::friends::Tab;
use crate::hush::{self, Tell};
use crate::pages::{Page, Place};
use crate::tray::Asked;
use crate::{channels, friends, model, tags, talks};

/// Which messages are worth one: "all", "private" or "none".
pub const MESSAGES: &str = "notices/messages";
/// Whether they show what was written.
pub const WORDS: &str = "notices/words";
/// Whether they say that a call starts.
pub const CALLS: &str = "notices/calls";

/// More conversations than this at once are one notification together, such as after the PC slept.
const MOST: usize = 3;
/// A voice channel has to be empty for this long before someone in it is news again.
const QUIET: Duration = Duration::from_secs(60);

/// Who Windows says a notification is from.
const SENDER: &str = "Earlybird.Friends";
const GROUP: &str = "earlybird";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Messages {
    All,
    Private,
    None,
}

/// Where a click on a notification leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Conversation(ServerId, EventId),
    Server(ServerId),
    Events(ServerId),
    Friends(Tab),
    Window,
}

#[derive(Clone, Debug)]
pub struct Notice {
    /// A newer one with the same tag takes its place.
    pub tag: String,
    pub title: String,
    pub body: String,
    pub target: Target,
}

enum Order {
    Show(Notice),
    TakeBack(String),
    /// Take all of them back, and say when that is done.
    Clear(SyncSender<()>),
}

static ORDERS: OnceLock<std::sync::mpsc::Sender<Order>> = OnceLock::new();
#[cfg(feature = "driver")]
static NEWEST: std::sync::Mutex<Option<(Notice, Sender<Asked>)>> = std::sync::Mutex::new(None);

fn order(order: Order) {
    if let Some(orders) = ORDERS.get() {
        let _ = orders.send(order);
    }
}

pub fn show(notice: Notice) {
    order(Order::Show(notice));
}

pub fn take_back(tag: &str) {
    order(Order::TakeBack(tag.to_owned()));
}

/// Takes all of them back before the program ends: nothing would answer a click on them. Waits only a moment.
pub fn clear() {
    let (done, wait) = sync_channel(1);
    order(Order::Clear(done));
    let _: Result<(), RecvTimeoutError> = wait.recv_timeout(Duration::from_millis(200));
}

/// Windows can take its time to answer, so they have a thread of their own.
pub fn start(data: &Path, asked: Sender<Asked>) {
    let (sender, orders) = channel();
    if ORDERS.set(sender).is_err() {
        return;
    }
    let picture = data.join("crow.png");
    let run = move || if cfg!(feature = "driver") { pretend(orders, asked) } else { serve(orders, asked, picture) };
    let _ = std::thread::Builder::new().name("earlybird-notices".into()).spawn(run);
}

/// Tests leave the desktop as it is, and say it instead.
fn pretend(orders: Receiver<Order>, asked: Sender<Asked>) {
    for order in orders {
        match order {
            Order::Show(notice) => {
                eprintln!("notice: {} | {}", notice.title, notice.body);
                #[cfg(feature = "driver")]
                NEWEST.lock().unwrap().replace((notice, asked.clone()));
                let _ = &asked;
            }
            Order::TakeBack(tag) => eprintln!("notice taken back: {tag}"),
            Order::Clear(done) => drop(done),
        }
    }
}

#[cfg(feature = "driver")]
pub fn click_newest() {
    if let Some((notice, asked)) = NEWEST.lock().unwrap().take() {
        let _ = asked.try_send(Asked::Go(notice.target));
    }
}

fn place_in_registry() -> HSTRING {
    HSTRING::from(format!(r"Software\Classes\AppUserModelId\{SENDER}"))
}

/// Tells Windows what to call us, and the picture that goes with it.
fn introduce(picture: &Path) {
    if !picture.exists() {
        let _ = std::fs::write(picture, include_bytes!("../assets/crow-small.png"));
    }
    for (name, value) in [("DisplayName", "Earlybird".to_owned()), ("IconUri", picture.display().to_string())] {
        let units: Vec<u16> = value.encode_utf16().chain([0]).collect();
        // SAFETY: Windows reads exactly what `units` holds.
        let _ = unsafe {
            let (value, bytes) = (Some(units.as_ptr().cast()), size_of_val(&units[..]) as u32);
            RegSetKeyValueW(HKEY_CURRENT_USER, &place_in_registry(), &HSTRING::from(name), REG_SZ.0, value, bytes)
        };
    }
}

/// Whether Windows keeps ours to itself, because they were turned off there: for every program, or only for this one.
pub fn are_held_back() -> bool {
    // Tests are to look the same on every PC.
    if cfg!(feature = "driver") {
        return std::env::var_os("EARLYBIRD_TEST_HELD_BACK").is_some();
    }
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&SENDER.into());
    notifier.and_then(|notifier| notifier.Setting()).is_ok_and(|setting| setting != NotificationSetting::Enabled)
}

/// Has Windows forget us, when the program is removed.
pub fn forget() {
    // SAFETY: the name is one of our own.
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &place_in_registry()) };
}

fn serve(orders: Receiver<Order>, asked: Sender<Asked>, picture: PathBuf) {
    // SAFETY: once, before anything else in this thread, which lasts as long as the program.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    introduce(&picture);
    // Left by a copy that was ended by force.
    let _ = clear_all();
    let mut notifier = None;
    for order in orders {
        let done = match order {
            Order::Show(notice) => put(notice, &mut notifier, &asked),
            Order::TakeBack(tag) => ToastNotificationManager::History()
                .and_then(|all| all.RemoveGroupedTagWithId(&short(&tag), &GROUP.into(), &SENDER.into())),
            Order::Clear(done) => {
                let cleared = clear_all();
                let _ = done.send(());
                cleared
            }
        };
        if let Err(error) = done {
            // Such as when they are turned off in Windows.
            eprintln!("a notification did not work: {error}");
        }
    }
}

fn clear_all() -> windows::core::Result<()> {
    ToastNotificationManager::History()?.ClearWithId(&SENDER.into())
}

/// Windows takes tags of up to 64 letters.
fn short(tag: &str) -> HSTRING {
    HSTRING::from(tag.chars().take(64).collect::<String>())
}

fn put(notice: Notice, notifier: &mut Option<ToastNotifier>, asked: &Sender<Asked>) -> windows::core::Result<()> {
    let notifier = match notifier {
        Some(notifier) => notifier,
        None => notifier.insert(ToastNotificationManager::CreateToastNotifierWithId(&SENDER.into())?),
    };
    let toast = ToastNotification::CreateToastNotification(&written(&notice)?)?;
    toast.SetTag(&short(&notice.tag))?;
    toast.SetGroup(&GROUP.into())?;
    let (asked, target) = (asked.clone(), notice.target);
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
        let _ = asked.try_send(Asked::Go(target.clone()));
        Ok(())
    }))?;
    notifier.Show(&toast)
}

/// What Windows is given. The words go in as words, so nothing a friend writes can be taken for more than that.
fn written(notice: &Notice) -> windows::core::Result<XmlDocument> {
    let document = XmlDocument::new()?;
    let toast = document.CreateElement(h!("toast"))?;
    document.AppendChild(&toast)?;
    let visual = document.CreateElement(h!("visual"))?;
    toast.AppendChild(&visual)?;
    let binding = document.CreateElement(h!("binding"))?;
    binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;
    visual.AppendChild(&binding)?;
    for words in [&notice.title, &notice.body] {
        let text = document.CreateElement(h!("text"))?;
        // Some that people can write have no place in such a document.
        let words: String = words.chars().filter(|c| !c.is_control()).collect();
        text.SetInnerText(&words.into())?;
        binding.AppendChild(&text)?;
    }
    // Someone in a call would hear it, and so might the others.
    let audio = document.CreateElement(h!("audio"))?;
    audio.SetAttribute(h!("silent"), h!("true"))?;
    toast.AppendChild(&audio)?;
    Ok(document)
}

type Spot = (ServerId, EventId);

/// Those in the window, among all others there.
struct PopUp;

/// How much there is to read in a conversation, and how much of that names us.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct New {
    messages: usize,
    tags: usize,
}

/// What has changed since the last look.
#[derive(Debug, Default, PartialEq, Eq)]
struct Changes {
    /// The conversations with more to read.
    more: Vec<Spot>,
    /// Those of them with more that names us.
    tagged: Vec<Spot>,
    /// Those that were read.
    read: Vec<Spot>,
}

/// What has been said already.
#[derive(Default)]
pub struct Noticed {
    /// What there was in each conversation. Nothing, until the first look.
    unread: Option<HashMap<Spot, New>>,
    /// The voice channels that had someone in them: nothing while they have, or since when they are empty.
    voices: HashMap<Spot, Option<Instant>>,
}

impl Noticed {
    /// What there is to read now is no news.
    pub fn take_note(&mut self, node: &Node) {
        self.unread = Some(all_unread(node));
    }

    fn compare(&mut self, now: HashMap<Spot, New>) -> Changes {
        let Some(before) = self.unread.replace(now.clone()) else { return Changes::default() };
        let (mut more, mut tagged) = (Vec::new(), Vec::new());
        for (spot, new) in &now {
            let old = before.get(spot).copied().unwrap_or_default();
            if new.messages > old.messages {
                more.push(*spot);
                if new.tags > old.tags {
                    tagged.push(*spot);
                }
            }
        }
        let is_read = |spot: &Spot| now.get(spot).is_none_or(|new| new.messages == 0);
        let read = before.iter().filter(|(spot, old)| old.messages > 0 && is_read(spot)).map(|(spot, _)| *spot);
        Changes { more, tagged, read: read.collect() }
    }

    /// The voice channels in which a call has started.
    fn started(&mut self, talking: &[Spot], now: Instant) -> Vec<Spot> {
        for (spot, empty) in &mut self.voices {
            if empty.is_none() && !talking.contains(spot) {
                *empty = Some(now);
            }
        }
        let fresh = |spot: &&Spot| match self.voices.get(*spot) {
            Some(empty) => empty.is_some_and(|since| now.duration_since(since) > QUIET),
            None => true,
        };
        let started = talking.iter().filter(fresh).copied().collect();
        self.voices.extend(talking.iter().map(|spot| (*spot, None)));
        started
    }
}

fn tag((_, channel): Spot) -> String {
    hex(&channel[..16])
}

pub fn messages(node: &Node) -> Messages {
    match node.setting(MESSAGES).as_deref() {
        Some("private") => Messages::Private,
        Some("none") => Messages::None,
        _ => Messages::All,
    }
}

pub fn words(node: &Node) -> bool {
    node.setting(WORDS).as_deref() != Some("off")
}

pub fn calls(node: &Node) -> bool {
    node.setting(CALLS).as_deref() != Some("off")
}

/// What there is to read in each conversation.
fn all_unread(node: &Node) -> HashMap<Spot, New> {
    let me = node.me();
    let new = |spot: Spot| {
        let new = unread_there(node, &spot.0, &spot.1).fold(New::default(), |new, message| New {
            messages: new.messages + 1,
            tags: new.tags + usize::from(tags::is_for(&message.text, &me)),
        });
        (spot, new)
    };
    let servers = node.my_servers();
    let public = servers
        .iter()
        .filter_map(|id| node.server(id))
        .flat_map(|state| channels::listed(node, state, None).into_iter().map(|c| new((state.id, c.id))));
    let private = node.talks().into_iter().map(|id| new((id, id)));
    public.chain(private).collect()
}

/// What to say about the newest message there, or if one has just `tagged` us, about the newest that does.
fn about_message(node: &Node, (server, channel): Spot, new: usize, tagged: bool, words: bool) -> Option<Notice> {
    let state = node.server(&server)?;
    let me = node.me();
    let mut there = unread_there(node, &server, &channel);
    let newest = there.find(|message| !tagged || tags::is_for(&message.text, &me))?;
    let who = state.name_of(&newest.author);
    let named = |tag: Tag| tags_in(&newest.text).any(|one| one == tag);
    let who_did = match tagged {
        true if named(Tag::Person(me)) => format!("{who} mentioned you"),
        true => format!("{who} mentioned everyone"),
        false => who.clone(),
    };
    let title = match node.talk(&server) {
        Some(talk) if talk.is_pair() => who,
        Some(talk) if talk.is_channel() => format!("{who_did} in #{}", talks::title(node, &server)),
        Some(_) => format!("{who_did} in {}", talks::title(node, &server)),
        None => {
            let place = state.channel(&channel)?;
            let mark = if place.kind == ChannelKind::Thread { "" } else { "#" };
            format!("{who_did} in {mark}{}, {}", place.name, state.name)
        }
    };
    let body = match (words, new) {
        (true, _) => model::preview(state, &newest.text),
        (false, 1) => "1 new message".to_owned(),
        (false, new) => format!("{new} new messages"),
    };
    Some(Notice { tag: tag((server, channel)), title, body, target: Target::Conversation(server, channel) })
}

impl Earlybird {
    /// Whether nobody would see what a window of ours says.
    fn is_away(&self, cx: &App) -> bool {
        self.hidden || cx.active_window().is_none()
    }

    /// The same as the window says, for someone who does not see it.
    pub fn tell_if_away(&self, notice: Notice, cx: &App) {
        if self.is_away(cx) && !self.is_undisturbed() {
            show(notice);
        }
    }

    /// Notices what is new since the last time, and says it if nobody is looking. For the main window.
    pub fn notice_news(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.main.is_some() {
            return;
        }
        let client = self.client.clone();
        let away = self.is_away(cx);
        let for_window = !away;
        let (mut now, asking, rooms) = {
            let node = client.node();
            let servers = node.my_servers();
            let rooms: Vec<Spot> = servers
                .iter()
                .filter_map(|id| node.server(id))
                .flat_map(|state| state.channels_of(ChannelKind::Voice).map(|room| (state.id, room.id)))
                .collect();
            (all_unread(&node), friends::waiting(&node), rooms)
        };
        // What a window of its own shows is read there in a moment.
        let beside = cx.active_window().and_then(|active| self.shown_beside(active));
        let listed = self.lists_aside();
        // So are the columns beside the first one.
        for spot in beside.into_iter().chain(self.read_beside().into_iter().filter(|_| for_window)) {
            if let Some(new) = now.get_mut(&spot) {
                *new = New::default();
            }
        }
        let to_read = {
            let node = client.node();
            let counted = |(spot, new): (&Spot, &New)| {
                if hush::is_quiet(&node, &spot.0, &spot.1) { new.tags } else { new.messages }
            };
            now.iter().map(counted).sum::<usize>()
        };
        self.tell_tray(to_read + asking);
        let Changes { more, tagged, read } = self.noticed.compare(now.clone());
        read.iter().for_each(|spot| take_back(&tag(*spot)));
        self.take_down(read.into_iter().map(tag).collect(), window, cx);

        let mut found = Vec::new();
        {
            let node = client.node();
            let wanted = messages(&node);
            let is_ours =
                |spot: &Spot| tagged.contains(spot) || node.talk(&spot.0).is_some_and(|talk| !talk.is_channel());
            // What was chosen for one place counts for more than what holds for all of them.
            let shown = |spot: &&Spot| match (hush::told_about(&node, &spot.0, &spot.1), wanted) {
                _ if hush::is_quiet(&node, &spot.0, &spot.1) => false,
                // It would only lie over the list that says so.
                _ if for_window && listed && aside::is_private(&node, &spot.0) => false,
                (Some(Tell::Nothing), _) | (None, Messages::None) => false,
                (Some(Tell::Tags), _) => tagged.contains(spot),
                (Some(Tell::All), _) | (None, Messages::All) => !for_window || is_ours(spot),
                (None, Messages::Private) => is_ours(spot),
            };
            let more: Vec<&Spot> = more.iter().filter(shown).collect();
            if more.len() > MOST {
                let new: usize = more.iter().map(|spot| now[*spot].messages).sum();
                let title = format!("{new} new messages in {} conversations", more.len());
                let body = if for_window { "" } else { "Click here to see them." }.into();
                found.push(Notice { tag: "many".into(), title, body, target: Target::Window });
            } else {
                // The window shows the words anyway.
                let words = for_window || words(&node);
                let about =
                    |spot: &&Spot| about_message(&node, **spot, now[*spot].messages, tagged.contains(*spot), words);
                found.extend(more.iter().filter_map(about));
            }
        }

        // It is still counted by the clock, and still there to be read later.
        let undisturbed = self.is_undisturbed();
        if undisturbed {
            found.clear();
        }
        if for_window {
            found.drain(..).for_each(|notice| self.pop_up(notice, window, cx));
        }

        let ours = client.voice().map(|spot| (spot.server, spot.channel));
        let talking: Vec<Spot> =
            rooms.into_iter().filter(|spot| !client.voice_members(spot.0, spot.1).is_empty()).collect();
        let started = self.noticed.started(&talking, Instant::now());
        // Whoever is in a call does not need to hear about another.
        if away && !undisturbed && ours.is_none() && calls(&client.node()) {
            for (server, room) in started {
                if hush::is_quiet(&client.node(), &server, &room) {
                    continue;
                }
                let people = client.voice_members(server, room);
                let node = client.node();
                let place = node.server(&server).and_then(|state| {
                    let who = state.name_of(&people.first()?.key);
                    Some((who, state.channel(&room)?.name.clone(), state.name.clone()))
                });
                if let Some((who, room_name, server_name)) = place {
                    let title = format!("{who} is in {room_name}");
                    let body = format!("There is a call on {server_name}.");
                    found.push(Notice {
                        tag: format!("call-{}", tag((server, room))),
                        title,
                        body,
                        target: Target::Server(server),
                    });
                }
            }
        }
        found.into_iter().for_each(show);
    }

    /// Closes the pop-ups about what was read, in whichever window they are.
    fn take_down(&self, tags: Vec<String>, window: &Window, cx: &mut Context<Self>) {
        if tags.is_empty() {
            return;
        }
        let main = window.window_handle();
        let windows: Vec<_> = self.outside.iter().map(|outside| outside.window).chain([main]).collect();
        cx.defer(move |cx| {
            for one in windows {
                let _ = one.update(cx, |_, window, cx| {
                    tags.iter()
                        .for_each(|tag| window.remove_notification1::<PopUp>(SharedString::from(tag.clone()), cx));
                });
            }
        });
    }

    /// Says it in the window that is being used. A newer one about the same takes its place.
    fn pop_up(&self, notice: Notice, window: &Window, cx: &mut Context<Self>) {
        let (app, main) = (cx.weak_entity(), window.window_handle());
        let used = cx.active_window().filter(|active| self.shown_beside(*active).is_some()).unwrap_or(main);
        let Notice { tag, title, body, target } = notice;
        #[cfg(feature = "driver")]
        eprintln!("pop-up: {title} | {body}");
        let note = Notification::new().id1::<PopUp>(SharedString::from(tag)).title(title).message(body);
        let note = note.on_click(move |_, _, cx| {
            let (app, target) = (app.clone(), target.clone());
            // Not now: it may be this very window that is clicked.
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, window, cx| {
                    window.activate_window();
                    app.update(cx, |app, cx| app.follow(target, window, cx))
                });
            });
        });
        cx.defer(move |cx| {
            let _ = used.update(cx, |_, window, cx| window.push_notification(note, cx));
        });
    }

    /// Goes to what a notification was about.
    pub fn follow(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let there = |server: &ServerId| {
            let node = self.client.node();
            node.my_servers().contains(server) || node.talks().contains(server)
        };
        match target {
            Target::Conversation(server, channel) if there(&server) => {
                let private = aside::is_private(&self.client.node(), &server);
                // Whoever is on a server stays there.
                if private {
                    self.open_aside(server, window, cx)
                } else {
                    self.open_channel(server, channel, window, cx)
                }
            }
            Target::Server(server) if there(&server) => self.select_server(server, window, cx),
            Target::Events(server) if there(&server) => self.open_page(Place::Server(server, Page::Events), window, cx),
            Target::Friends(tab) => self.open_friends(tab, window, cx),
            _ => {}
        }
    }

    /// Keeps one of the settings above.
    pub fn choose_notice(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.client.node().set_setting(key, value);
        self.report(saved, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Spot = ([1; 32], [1; 32]);
    const B: Spot = ([1; 32], [2; 32]);

    #[test]
    fn only_what_came_since_is_news() {
        let mut noticed = Noticed::default();
        let new = |messages, tags| New { messages, tags };
        let at = |a, b| HashMap::from([(A, a), (B, b)]);
        let mut changes = |now| {
            let Changes { more, tagged, read } = noticed.compare(now);
            (more, tagged, read)
        };
        assert_eq!(changes(at(new(4, 1), new(0, 0))), (vec![], vec![], vec![]), "what was there at the start is not");
        assert_eq!(changes(at(new(4, 1), new(1, 0))), (vec![B], vec![], vec![]));
        assert_eq!(changes(at(new(4, 1), new(1, 0))), (vec![], vec![], vec![]));
        assert_eq!(changes(at(new(4, 1), new(2, 1))), (vec![B], vec![B], vec![]), "this one names us");
        assert_eq!(changes(at(new(4, 1), new(3, 1))), (vec![B], vec![], vec![]), "and this one does not");
        // Changing an old message to name us is no news.
        assert_eq!(changes(at(new(4, 2), new(3, 1))), (vec![], vec![], vec![]));
        assert_eq!(changes(at(new(0, 0), new(4, 1))), (vec![B], vec![], vec![A]), "one was read, the other goes on");
        // A server we are no longer on.
        assert_eq!(changes(HashMap::from([(A, new(0, 0))])), (vec![], vec![], vec![B]));
    }

    #[test]
    fn a_call_is_news_once() {
        let (mut noticed, start) = (Noticed::default(), Instant::now());
        let second = Duration::from_secs(1);
        assert_eq!(noticed.started(&[A], start), [A]);
        assert_eq!(noticed.started(&[A], start + second), []);
        // Someone whose connection comes and goes.
        assert_eq!(noticed.started(&[], start + 2 * second), []);
        assert_eq!(noticed.started(&[A, B], start + 20 * second), [B]);
        // A long call is not a new one, however long.
        let late = start + 5 * QUIET;
        assert_eq!(noticed.started(&[A], late), []);
        assert_eq!(noticed.started(&[], late + second), []);
        assert_eq!(noticed.started(&[A, B], late + QUIET + 3 * second), [A, B], "both were empty for long");
    }

    #[test]
    #[ignore = "shows a notification on this desktop"]
    #[cfg(not(feature = "driver"))]
    fn windows_shows_it_and_takes_it_back() {
        let there = || {
            let all = ToastNotificationManager::History().and_then(|all| all.GetHistoryWithId(&SENDER.into()));
            all.and_then(|all| all.Size()).unwrap_or(0)
        };
        let becomes = |count: u32| {
            let found = (0..50).any(|_| {
                std::thread::sleep(Duration::from_millis(100));
                there() == count
            });
            assert!(found, "there are {} and not {count}", there());
        };
        let folder = tempfile::tempdir().unwrap();
        introduce(&folder.path().join("crow.png"));
        assert!(!are_held_back(), "notifications are turned off in Windows, so this cannot be tried here");
        start(folder.path(), async_channel::unbounded().0);
        let notice = |tag: &str| Notice {
            tag: tag.into(),
            title: "Earlybird test".into(),
            body: "This goes away by itself".into(),
            target: Target::Window,
        };
        show(notice("one"));
        show(notice("two"));
        // In place of the first.
        show(notice("one"));
        becomes(2);
        take_back("one");
        becomes(1);
        clear();
        becomes(0);
        forget();
    }

    #[test]
    fn what_a_friend_writes_stays_words() {
        // SAFETY: once in this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let title = "Bo".to_owned();
        let body = "</text><action content=\"x\"/> & \u{1}😀".to_owned();
        let made = written(&Notice { tag: "t".into(), title, body, target: Target::Window }).unwrap();
        let text = made.GetXml().unwrap().to_string();
        assert!(text.contains("&lt;/text&gt;&lt;action") && text.contains("&amp; 😀"), "{text}");
        assert!(!text.contains("<action"), "{text}");
    }
}
