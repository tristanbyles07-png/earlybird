//! The window's state and what the person can do in it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use earlybird_core::{
    Backup, ChannelKind, EventId, Key, MAX_REPLIES, Message, Node, ServerId, ServerState, ShareId, files_shared_in,
    now_ms,
};
use earlybird_net::{Client, Reach, Update};
use earlybird_voice::SoundCheck;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Escape, InputEvent, InputState, MoveUp, Position, TextareaState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::around::{Regions, Trail};
use crate::aside::Aside;
use crate::binds::Listening;
use crate::birds::Moods;
use crate::chimes::Chimes;
use crate::design::{self, Design, Light};
use crate::format::hex;
use crate::gallery::Gallery;
use crate::memory::last_channel;
use crate::model::{self, Row};
use crate::notices::Noticed;
use crate::pages::{Inside, Open, Place};
use crate::part::Parts;
use crate::popout::{Main, Outside};
use crate::profile::Pointed;
use crate::replies::Answers;
use crate::roles::Sight;
use crate::settings::Section;
use crate::simple::Simple;
use crate::skies::moves::Moves;
use crate::skies::ours::Ours;
use crate::skies::rail::Rail;
use crate::sounds::Kept;
use crate::stage::{self, Stage};
use crate::tagging::Tagging;
use crate::theme::Look;
use crate::update::Updates;
use crate::voice::Call;
use crate::{
    FillScreen, GoBack, GoForward, GoTo, LeaveCall, LeaveFullScreen, MakeLarger, MakeSmaller, MarkRead, NextChannel,
    NextNew, NextPart, OpenBeside, OpenSettings, PopOut, PreviousChannel, PreviousNew, PreviousPart, QuickSwitch,
    SearchMessages, ShowAside, ShowPlaces, ShowShortcuts, ToggleDeafen, ToggleMembers, ToggleMute, ToggleShare,
    UsualSize,
};
use crate::{
    channels, dialogs, ease, emoji, friends, looks, mirror, search, simple, skies, sounds, tags, talks, theme,
};

/// Messages loaded at first, and added by "Show earlier messages".
const PAGE: usize = 300;
/// How far beyond what shows messages are made ready. All of it is drawn, so no more than a turn of the wheel.
const BEYOND: f32 = 200.;

pub struct Earlybird {
    pub client: Rc<Client>,
    pub data_dir: PathBuf,
    pub reach: Reach,
    /// What is on screen.
    pub server: Option<ServerId>,
    pub channel: Option<EventId>,
    /// The channel that the message box and `rows` are for.
    pub page: Option<EventId>,
    /// Servers we were in when the screen was last drawn, so losing one can be said out loud.
    member_of: HashMap<ServerId, String>,
    pub rows: Vec<Row>,
    pub list: ListState,
    limit: usize,
    /// The message that was looked for, which stands out for a moment.
    pub sought: Option<EventId>,
    seeking: Task<()>,
    /// The message that the keyboard is on, and the one whose menu is open.
    pub picked: Option<EventId>,
    pub held: Option<EventId>,
    /// What was said later than this was new when we came. A line above it says so.
    pub new_after: Option<u64>,
    /// Whether we have been at that line.
    pub saw_new: bool,
    /// The channel where a message was marked as unread. Looking at it does not count as reading until one comes back.
    pub left_unread: Option<EventId>,
    /// Whether it was on screen when it was last drawn.
    pub new_in_sight: Rc<Cell<bool>>,
    /// Whether what is said now is seen at once.
    looking: bool,
    /// When the last message was said that has been on screen.
    pub seen: u64,
    /// Keys that work whichever program is in front.
    pub listening: Listening,
    pub trail: Trail,
    pub regions: Regions,
    pub composer: Entity<TextareaState>,
    pub name_input: Entity<InputState>,
    pub editing: Option<EventId>,
    pub replying: Vec<EventId>,
    /// The role we see a server as, instead of as ourselves.
    pub sight: Sight,
    pub show_members: bool,
    /// The same, where there is only room for them over the conversation. Skies only.
    pub members_over: bool,
    /// Which of the two designs, and whether Skies is dark or bright.
    pub design: Design,
    pub light: Light,
    /// How large the window is.
    pub room: Size<Pixels>,
    /// Whether what the server's name opens is open. Skies only.
    pub menu_open: bool,
    /// The servers beside the crow. Skies only.
    pub rail: Rail,
    /// Whether the page of the voice channel we are in is open, if there is one: see `at_lounge`.
    pub lounge: bool,
    /// What is shown in place of the conversation, if anything is.
    pub pages: Option<Open>,
    /// Pages one has left with something on them that is not saved yet.
    pub drafts: Vec<(Place, Inside)>,
    /// The theme in use, and those that did not come with the app.
    pub look: Look,
    pub looks: Vec<Look>,
    /// Whether photos that are GIFs play all the time, or only when pointed at.
    pub always_move: bool,
    /// What lies behind our own messages in Skies, and what writes it down.
    pub ours: Ours,
    pub keeping_ours: Option<Task<()>>,
    /// What the pointer is on.
    pub pointed: Option<Pointed>,
    /// Whether there is anything in the message box.
    pub writing: bool,
    /// The list of people to name, while an `@` is being written.
    pub tagging: Option<Tagging>,
    /// The `@` for which that was closed.
    pub tag_closed: Option<usize>,
    /// At home by choice. Otherwise the first server opens by itself.
    pub at_home: bool,
    /// Where this window is, once that is known.
    pub window_at: Option<WindowBounds>,
    pub remembering: Task<()>,
    /// The voice call we are in, if any.
    pub call: Option<Call>,
    /// While we test our microphone and headphones.
    pub sound_check: Option<SoundCheck>,
    pub stage: Stage,
    /// Kept from one call to the next.
    pub muted: bool,
    pub deafened: bool,
    pub chimes: Chimes,
    /// The sound packs we have.
    pub sounds: Vec<Kept>,
    pub gallery: Gallery,
    pub parts: Parts,
    pub moves: Moves,
    /// What everybody was when they were last drawn.
    pub moods: RefCell<Moods>,
    pub friends: friends::Page,
    /// What only the plain design keeps.
    pub simple: Simple,
    /// Private messages at the right edge.
    pub aside: Aside,
    /// The window this is in.
    pub window: Option<AnyWindowHandle>,
    /// The boxes at home, to answer each server from there.
    pub answers: Answers,
    /// The picture of our profile, while it is made.
    pub making_card: Option<Task<()>>,
    /// In a window with one conversation: the main window.
    pub main: Option<Main>,
    /// In the main window: those with one conversation.
    pub outside: Vec<Outside>,
    /// The small window with the call.
    pub small_call: Option<AnyWindowHandle>,
    focus: FocusHandle,
    pub subscriptions: Vec<Subscription>,
    _listen: Task<()>,
    /// What happens now and then: see `keep_time`.
    pub clockwork: Task<()>,
    /// Looks at whether we are awake.
    minding: Task<()>,
    /// Newer versions, and looking for them.
    pub updates: Entity<Updates>,
    watching: Task<()>,
    /// Whether the window is out of sight, with Earlybird going on by the clock.
    pub hidden: bool,
    /// What is asked for there, or by a click on a notification.
    pub outside_asks: Task<()>,
    pub noticed: Noticed,
    /// When we last looked at what is about to start.
    pub looked_at_events: u64,
    /// Downloads under way when we last looked.
    pub arriving: BTreeSet<ShareId>,
}

/// The setting that holds when the identity was last backed up.
pub const BACKED_UP: &str = "backed-up";
/// The setting for GIFs that always play.
const ALWAYS_MOVE: &str = "photos/always-move";

fn on_disk_full(full: bool, window: &mut Window, cx: &mut App) {
    let note = if full {
        let text =
            "Your disk is nearly full. What others write arrives once there is room again, half a gigabyte at least.";
        Notification::warning(text).autohide(false)
    } else {
        Notification::info("There is room on your disk again. What you missed is on its way.")
    };
    window.push_notification(note, cx);
}

/// When we last saw a channel, so later messages count as unread.
pub fn read_up_to(node: &Node, server: &ServerId, channel: &EventId) -> u64 {
    let stored = |key: String| node.setting(&key).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    stored(format!("read/{}", hex(channel))).max(stored(format!("joined/{}", hex(server))))
}

/// Says who ended a server, if someone did.
fn deleted_by(state: &ServerState) -> Option<String> {
    let deleted = state.deleted.as_ref()?;
    Some(format!("{} was deleted by {}", state.name, state.name_of(&deleted.by)))
}

/// What others have said there since, the newest first.
pub fn unread_there<'a>(node: &'a Node, server: &ServerId, channel: &EventId) -> impl Iterator<Item = &'a Message> {
    let after = read_up_to(node, server, channel);
    let me = node.me();
    let all = node.server(server).map_or(&[][..], |state| state.messages(channel));
    all.iter().rev().take_while(move |m| m.ts > after).filter(move |m| m.author != me)
}

pub fn unread(node: &Node, server: &ServerId, channel: &EventId) -> usize {
    unread_there(node, server, channel).count()
}

/// Whether one of those names us, or everyone.
pub fn tagged(node: &Node, server: &ServerId, channel: &EventId) -> bool {
    let me = node.me();
    unread_there(node, server, channel).any(|message| tags::is_for(&message.text, &me))
}

impl Earlybird {
    pub fn new(
        client: Client,
        data_dir: PathBuf,
        reach: Reach,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::empty(Rc::new(client), data_dir, reach, None, window, cx);
        this.hidden = hidden;
        this.settle_by_the_clock(window, cx);
        this.dress(window, cx);
        let follow = cx.observe_window_appearance(window, |this, window, cx| this.dress(window, cx));
        this.subscriptions.push(follow);
        this._listen = Self::listen(&this.client, window, cx);
        this.sounds = sounds::kept(&this.data_dir);
        this.start_remembering(window, cx);
        this.go_back();
        this.refresh(window, cx);
        this.restore_columns(window, cx);
        this.restore_aside(window, cx);
        this.load_sounds(cx);
        if this.client.node().display_name().is_none() {
            this.name_input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            this.focus_composer(window, cx);
        }
        // Once the window exists: until then it cannot show notifications, and panics.
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |this, window, cx| {
                this.remind_to_back_up(window, cx);
                this.clockwork = Self::keep_time(window, cx);
                this.minding = Self::mind_mood(window, cx);
                this.say_if_updated(window, cx);
                this.say_what_is_new(window, cx);
                this.watching = Self::watch_for_updates(window, cx);
            });
        })
        .detach();
        this
    }

    /// One conversation, in a window beside the main one.
    pub fn beside_main(
        client: Rc<Client>,
        data_dir: PathBuf,
        reach: Reach,
        main: Main,
        place: (ServerId, EventId),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::empty(client, data_dir, reach, Some(main), window, cx);
        (this.server, this.channel) = (Some(place.0), Some(place.1));
        (this.at_home, this.show_members) = (true, false);
        this.refresh(window, cx);
        this.focus_composer(window, cx);
        this
    }

    /// Everything a window needs, with nothing in it yet.
    fn empty(
        client: Rc<Client>,
        data_dir: PathBuf,
        reach: Reach,
        main: Option<Main>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (design, light) = design::kept(&client.node());
        let (look, looks) = looks::kept(&client.node());
        // They play unless someone chose otherwise: a GIF that stays still looks broken to whoever picked it.
        let always_move = client.node().setting(ALWAYS_MOVE).as_deref() != Some("off");
        let ours = Ours::kept(&client.node());
        let simple = Simple::kept(&client.node());
        let inside = main.as_ref().is_some_and(Main::is_inside);
        let aside = Aside::kept(&client.node());
        let composer =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder("Message"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Your name"));
        let regions = Regions::new(cx);
        let mut subscriptions = vec![
            cx.on_focus_out(&regions.messages, window, |this, _, _, cx| this.forget_picked(cx)),
            cx.subscribe_in(&composer, window, |this, composer, event, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                InputEvent::Change => {
                    this.remember_soon(window, cx);
                    this.look_for_tag(cx);
                    this.look_for_place(cx);
                    let writing = !composer.read(cx).value().trim().is_empty();
                    if this.writing != writing {
                        this.writing = writing;
                        cx.notify();
                    }
                }
                _ => {}
            }),
            cx.subscribe_in(&name_input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save_first_name(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                // Tests see in the log that it was this which had everything drawn.
                #[cfg(feature = "driver")]
                eprintln!("turned: {}", window.is_window_active());
                this.refresh(window, cx);
            }),
        ];
        // The window itself sees to that for all that is in it.
        if !inside {
            // What had the keyboard has gone from the screen. Without it, no shortcut would work.
            subscriptions.push(cx.on_focus_lost(window, |this, window, cx| {
                if !window.has_active_dialog(cx) {
                    this.focus_composer(window, cx);
                }
            }));
            ease::follow(window, main.is_some());
        }
        let list = ListState::new(0, ListAlignment::Bottom, px(BEYOND));
        list.set_follow_mode(FollowMode::Tail);
        let stage = Stage::of(&client.node());
        Self {
            client,
            data_dir,
            reach,
            server: None,
            channel: None,
            page: None,
            member_of: HashMap::new(),
            rows: Vec::new(),
            list,
            limit: PAGE,
            sought: None,
            seeking: Task::ready(()),
            picked: None,
            held: None,
            new_after: None,
            saw_new: false,
            left_unread: None,
            new_in_sight: Rc::default(),
            looking: false,
            seen: 0,
            trail: Trail::default(),
            listening: Listening::default(),
            regions,
            composer,
            name_input,
            editing: None,
            replying: Vec::new(),
            sight: None,
            // In Simple they come when asked for, unless the list of places stays as well.
            show_members: design == Design::Skies || simple.kept,
            members_over: false,
            design,
            light,
            room: window.viewport_size(),
            menu_open: false,
            rail: Rail::default(),
            lounge: false,
            pages: None,
            drafts: Vec::new(),
            look,
            looks,
            always_move,
            ours,
            keeping_ours: None,
            pointed: None,
            writing: false,
            tagging: None,
            tag_closed: None,
            at_home: false,
            window_at: None,
            remembering: Task::ready(()),
            call: None,
            sound_check: None,
            stage,
            muted: false,
            deafened: false,
            chimes: Chimes::default(),
            sounds: Vec::new(),
            gallery: Gallery::default(),
            parts: Parts::new(&cx.entity(), cx),
            moves: Moves::default(),
            moods: RefCell::default(),
            friends: friends::Page::new(window, cx),
            simple,
            aside,
            window: Some(window.window_handle()),
            answers: Answers::new(),
            making_card: None,
            main,
            outside: Vec::new(),
            small_call: None,
            focus: cx.focus_handle(),
            subscriptions,
            _listen: Task::ready(()),
            clockwork: Task::ready(()),
            minding: Task::ready(()),
            updates: cx.new(|_| Updates::new(reach)),
            watching: Task::ready(()),
            hidden: false,
            outside_asks: Task::ready(()),
            noticed: Noticed::default(),
            looked_at_events: now_ms(),
            arriving: BTreeSet::new(),
        }
    }

    /// Keeps the screen up to date with what the network brings.
    fn listen(client: &Client, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let updates = client.updates();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = updates.recv().await {
                // Take everything waiting, then redraw once.
                let (mut joined, mut sounds, mut friends) = (Vec::new(), Vec::new(), Vec::new());
                let (mut changed, mut files, mut put_out) = (false, false, false);
                let (mut full, mut too_much) = (None, Vec::new());
                let mut next = Some(first);
                while let Some(update) = next {
                    match update {
                        Update::Joined(server) => {
                            joined.push(server);
                            changed = true;
                        }
                        Update::Files => files = true,
                        Update::Sound(sound) => sounds.push(sound),
                        Update::Friend(key, news) => friends.push((key, news)),
                        Update::VisitOver => put_out = true,
                        Update::DiskFull(is) => full = Some(is),
                        Update::TooMuch(server, key) => too_much.push((server, key)),
                        Update::Changed => changed = true,
                    }
                    next = updates.try_recv().ok();
                }
                if this
                    .update_in(cx, |this, window, cx| {
                        sounds.into_iter().for_each(|sound| this.hear_sound(sound, cx));
                        if files {
                            this.on_files(window, cx);
                        }
                        for (key, news) in friends {
                            this.on_friend_news(key, news, window, cx);
                        }
                        if put_out {
                            let text = "You were put out of the call, or your invitation has run out.";
                            window.push_notification((NotificationType::Info, text), cx);
                        }
                        if let Some(full) = full {
                            on_disk_full(full, window, cx);
                        }
                        for (server, who) in too_much {
                            this.on_too_much(server, &who, window, cx);
                        }
                        if changed {
                            this.on_updates(joined, window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    fn on_too_much(&self, server: ServerId, who: &Key, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.client.node();
        let Some(state) = node.server(&server).filter(|state| state.names.contains_key(who)) else { return };
        let text = format!(
            "{} is sending more on {} than Earlybird takes in at once. The rest comes later.",
            state.name_of(who),
            state.name
        );
        window.push_notification(Notification::warning(text), cx);
    }

    /// Said at each start, until there is a backup, to anyone with something to lose.
    fn remind_to_back_up(&self, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.client.node();
        if !node.my_servers().is_empty() && node.setting(BACKED_UP).is_none() {
            let app = cx.entity();
            let reminder = Notification::warning("Your identity only exists on this PC. Click here to back it up.")
                .on_click(move |_, window, cx| {
                    app.update(cx, |app, cx| app.open_page(Place::App(Section::Identity), window, cx));
                });
            window.push_notification(reminder, cx);
        }
    }

    /// Becomes the person in a backup. Offered only until this identity has been used.
    pub fn restore(&mut self, code: &str, passphrase: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = Backup::open(code, passphrase).and_then(|backup| {
            let client = Rc::get_mut(&mut self.client).context("Earlybird is busy, try again in a moment")?;
            client.restore(&backup)
        });
        self._listen = Self::listen(&self.client, window, cx);
        if result.is_ok() {
            // They have the backup they just used.
            let _ = self.client.node().set_setting(BACKED_UP, &now_ms().to_string());
            let message =
                "Welcome back. Your friends return as you meet. For each server, ask someone on it for a new invite.";
            window.push_notification((NotificationType::Success, SharedString::from(message)), cx);
        }
        self.report(result, window, cx)
    }

    fn on_updates(&mut self, joined: Vec<ServerId>, window: &mut Window, cx: &mut Context<Self>) {
        // They may have gone elsewhere while waiting to join. If so, that is where they stay.
        let arrived = self.server.is_some_and(|server| joined.contains(&server));
        for server in joined {
            let name = {
                let node = self.client.node();
                let _ = node.set_setting(&format!("joined/{}", hex(&server)), &now_ms().to_string());
                node.server(&server).map(|s| s.name.clone()).unwrap_or_default()
            };
            window.push_notification((NotificationType::Success, SharedString::from(format!("You joined {name}"))), cx);
        }
        self.refresh(window, cx);
        if arrived && !window.has_active_dialog(cx) {
            self.focus_composer(window, cx);
        }
        self.notice_room();
    }

    /// Brings the screen up to date with our copy.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.main.is_some() && !self.still_there() {
            // The main window says why. It also closes what is in it.
            if !self.is_inside() {
                window.remove_window();
            }
            return;
        }
        self.left_unread = self.left_unread.filter(|left| self.reading() == Some(*left));
        let client = self.client.clone();
        let lost: Vec<String>;
        {
            let node = client.node();
            let mine = node.my_servers();
            let gone = self.member_of.iter().filter(|(id, _)| !mine.contains(id));
            // One that we were still waiting to join, too.
            let awaited = self.server.filter(|id| !mine.contains(id) && !self.member_of.contains_key(id));
            let awaited = awaited.and_then(|id| node.server(&id)).filter(|_| self.main.is_none());
            let awaited = awaited.filter(|state| state.deleted.as_ref().is_some_and(|end| end.by != node.me()));
            lost = gone
                .map(|(id, name)| {
                    if let Some(words) = node.server(id).and_then(deleted_by) {
                        return words;
                    }
                    let why = node.server(id).and_then(|state| state.reasons.get(&node.me()));
                    let why = why.map_or(String::new(), |why| format!(": “{why}”"));
                    format!("You are no longer a member of {name}{why}")
                })
                .chain(awaited.and_then(deleted_by))
                .collect();
            let seen =
                |(server, role): &(ServerId, EventId)| node.server(server).is_some_and(|s| s.role(role).is_some());
            self.sight = self.sight.filter(seen).filter(|(server, _)| mine.contains(server));
            // Losing one is said in the main window, once.
            let watched = mine.iter().filter(|_| self.main.is_none());
            self.member_of = watched.filter_map(|id| Some((*id, node.server(id)?.name.clone()))).collect();
            let waiting: Vec<_> =
                node.pending_invites().iter().map(|i| i.server).filter(|s| !mine.contains(s)).collect();
            let here =
                self.server.is_some_and(|s| mine.contains(&s) || waiting.contains(&s) || node.talks().contains(&s));
            // In Skies, home is where all of them are.
            if !here && !self.at_home && self.design == Design::Simple {
                self.server = mine.first().or_else(|| waiting.first()).copied();
                self.channel = None;
            } else if !here {
                // Such as a group we have left.
                (self.server, self.channel, self.at_home) = (None, None, true);
            }
            // Voice is joined, not opened.
            let state = self.server.filter(|id| !waiting.contains(id)).and_then(|id| node.server(&id));
            let there = |id: &EventId| state.and_then(|s| s.channel(id)).is_some_and(|c| c.kind != ChannelKind::Voice);
            if !self.channel.is_some_and(|c| there(&c)) {
                let remembered = self.server.and_then(|server| last_channel(&node, &server));
                let first = || state.and_then(|s| s.channels_of(ChannelKind::Text).find(|c| c.gathering.is_none()));
                self.channel = remembered.filter(there).or_else(|| first().map(|c| c.id));
            }
        }
        self.keep_page();
        self.keep_columns(cx);
        self.keep_aside(cx);
        self.keep_answers(window, cx);
        self.keep_news(window, cx);
        self.see_rooms();
        self.turn_page(window, cx);
        self.note_place();
        for message in lost {
            #[cfg(feature = "driver")]
            eprintln!("told: {message}");
            window.push_notification(Notification::warning(message).autohide(false), cx);
        }
        self.note_new(window);
        self.rebuild_rows();
        if self.mark_read(window) {
            // It counts them.
            self.tell_main(cx, |_, _, cx| cx.notify());
        }
        let name = self
            .server
            .zip(self.channel)
            .and_then(|(s, c)| client.node().server(&s)?.channel(&c).map(|c| (c.kind, c.name.clone())));
        let talk = self.server.filter(|id| client.node().talk(id).is_some());
        let placeholder = match (talk, name) {
            // There is only little room, and its name is above it.
            _ if self.chat_beside() => "Message".to_owned(),
            // It is right above this. While the list is away, its name goes there too.
            (_, Some((_, name))) if self.design == Design::Simple && self.hints_at_finding() => {
                format!(
                    "Write to {}, or type where you want to go",
                    talk.map_or(name, |id| talks::title(&client.node(), &id))
                )
            }
            (Some(id), _) => talks::hint(&client.node(), &id),
            (None, Some((ChannelKind::Thread, name))) => format!("Message in {name}"),
            (None, Some((_, name))) => format!("Message #{name}"),
            (None, None) => "Message".to_owned(),
        };
        self.composer.update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        let always_move = self.always_move;
        self.tell_outside(cx, move |app, window, cx| {
            app.always_move = always_move;
            app.refresh(window, cx);
        });
        self.notice_news(window, cx);
        cx.notify();
    }

    /// Starts afresh when another channel is open than before.
    fn turn_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == self.channel {
            return;
        }
        self.keep_half_written(cx);
        self.page = self.channel;
        self.editing = None;
        self.replying.clear();
        self.limit = PAGE;
        (self.picked, self.held, self.new_after) = (None, None, None);
        (self.saw_new, self.looking, self.seen) = (false, false, 0);
        self.rows.clear();
        self.list.reset(0);
        self.list.set_follow_mode(FollowMode::Tail);
        self.show_half_written(window, cx);
    }

    fn rebuild_rows(&mut self) {
        let rows = match self.server.zip(self.channel) {
            Some((server, channel)) => {
                let node = self.client.node();
                let state = node.server(&server);
                state.map_or_else(Vec::new, |state| {
                    model::rows(&node, state, self.sight, &channel, self.limit, self.new_after)
                })
            }
            None => Vec::new(),
        };
        // Re-measure only what changed, so the scroll position holds.
        let start = self.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let end = self.rows[start..].iter().rev().zip(rows[start..].iter().rev()).take_while(|(a, b)| a == b).count();
        self.list.splice(start..self.rows.len() - end, rows.len() - start - end);
        self.rows = rows;
    }

    /// Whether somebody looks at the conversation. Windows does not always tell a window that was hidden that it has lost
    /// the keyboard.
    pub fn is_looked_at(&self, window: &Window) -> bool {
        self.reading().is_some() && !self.hidden && window.is_window_active()
    }

    /// Notes from where on what others have said is new to somebody who comes back to this conversation.
    fn note_new(&mut self, window: &Window) {
        let looking = self.is_looked_at(window);
        if let Some((server, channel)) = self.server.zip(self.channel).filter(|_| !self.looking) {
            let node = self.client.node();
            if unread(&node, &server, &channel) > 0 {
                let after = Some(read_up_to(&node, &server, &channel));
                self.saw_new &= self.new_after == after;
                self.new_after = after;
            }
        }
        self.looking = looking;
    }

    /// Whether there was anything new.
    fn mark_read(&self, window: &Window) -> bool {
        let Some((server, channel)) = self
            .server
            .zip(self.reading())
            .filter(|(_, channel)| self.is_looked_at(window) && self.left_unread != Some(*channel))
        else {
            return false;
        };
        // Each time, as something said before what we have read may only arrive now.
        self.tell_read(server, channel);
        let node = self.client.node();
        let latest = node.server(&server).and_then(|s| s.messages(&channel).last()).map_or(0, |m| m.ts);
        let new = latest > read_up_to(&node, &server, &channel);
        if new {
            let _ = node.set_setting(&format!("read/{}", hex(&channel)), &latest.to_string());
        }
        new
    }

    /// The channel whose messages are on screen.
    pub fn reading(&self) -> Option<EventId> {
        let elsewhere = self.on_stage() || self.at_lounge();
        self.channel.filter(|_| self.pages.is_none() && (!elsewhere || self.chat_beside()))
    }

    /// Whether there is room for columns on both sides of a conversation, and for one beside a screen.
    pub fn is_roomy(&self) -> bool {
        self.wide() >= skies::ROOMY
    }

    /// The same for the window with all that is in it.
    pub fn is_wide(&self) -> bool {
        self.room.width >= px(skies::ROOMY)
    }

    /// Whether the voice channel we are in has the window, with whoever is there and the screen we watch. In Simple there
    /// is only that screen.
    pub fn at_lounge(&self) -> bool {
        let open = self.call.is_some() && self.pages.is_none() && (self.lounge || self.on_stage());
        open && self.design == Design::Skies && self.main.is_none()
    }

    /// Whether the conversation is beside that, instead of making way for it.
    pub fn chat_beside(&self) -> bool {
        self.at_lounge() && self.stage.chat && !self.stage_is_full() && self.is_roomy() && self.server.is_some()
    }

    /// Whether the people on this server are listed.
    pub fn members_shown(&self) -> bool {
        // A window with one conversation has them beside it, however small it is.
        let over = self.design == Design::Skies && self.main.is_none() && !self.people_fit();
        if over { self.members_over } else { self.show_members && !self.people_give_way() }
    }

    /// Whether the box says that one can go somewhere by writing its name.
    fn hints_at_finding(&self) -> bool {
        self.main.is_none() && !self.simple.kept && self.simple.columns.is_empty()
    }

    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading().is_some() {
            self.composer.update(cx, |s, cx| s.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// True if typing goes nowhere. A pop-up may give the keyboard back to a button that has gone since, or to where it
    /// was before there was a channel to write in.
    fn keyless(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(focused) = window.focused(cx).filter(|_| !window.has_active_dialog(cx)) else {
            return !window.has_active_dialog(cx);
        };
        !focused.is_rendered(window) || (self.reading().is_some() && focused == self.focus)
    }

    pub fn set_composer(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        (self.tagging, self.tag_closed) = (None, None);
        self.composer.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// The server whose channels are listed: the one that is open, or that the open group is shown with.
    pub fn beside(&self) -> Option<ServerId> {
        let node = self.client.node();
        self.server.and_then(|id| if node.talk(&id).is_some() { talks::home_of(&node, &id) } else { Some(id) })
    }

    pub fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, |app, window, cx| app.go_home(window, cx)) {
            return;
        }
        self.clear_stage();
        self.moves.stop();
        self.leave_page(None, window, cx);
        (self.friends.open, self.menu_open) = (false, false);
        self.rail.close();
        self.simple.open = false;
        (self.server, self.channel, self.at_home) = (None, None, true);
        self.refresh(window, cx);
        self.focus_composer(window, cx);
    }

    pub fn select_server(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, move |app, window, cx| app.select_server(server, window, cx)) {
            return;
        }
        let from_home = self.at_panels();
        self.leave_page(None, window, cx);
        let to = {
            let node = self.client.node();
            if node.talk(&server).is_some() { talks::home_of(&node, &server) } else { Some(server) }
        };
        // What somebody shows is for the page of their voice channel, and nowhere else.
        self.clear_stage();
        self.rail.close();
        self.simple.open = false;
        (self.friends.open, self.menu_open, self.members_over) = (false, false, false);
        self.at_home = self.client.node().talk(&server).is_some();
        if self.server != Some(server) {
            (self.server, self.channel) = (Some(server), None);
        }
        if from_home {
            self.moves.grow(to)
        } else {
            self.moves.stop()
        }
        self.refresh(window, cx);
        self.focus_composer(window, cx);
    }

    pub fn open_channel(&mut self, server: ServerId, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_main(cx, move |app, window, cx| app.open_channel(server, channel, window, cx)) {
            return;
        }
        // One that is open beside others is where it is.
        if self.is_side_by_side() && self.pages.is_none() && self.go_to_column((server, channel), window, cx) {
            self.simple.open = false;
            self.clear_stage();
            return cx.notify();
        }
        self.select_server(server, window, cx);
        self.select_channel(channel, window, cx);
    }

    /// Opens a channel of the server on screen.
    pub fn select_channel(&mut self, channel: EventId, window: &mut Window, cx: &mut Context<Self>) {
        if self.main.is_some() {
            if let Some(server) = self.server {
                self.open_channel(server, channel, window, cx);
            }
            return;
        }
        self.leave_page(None, window, cx);
        self.clear_stage();
        self.channel = Some(channel);
        self.refresh(window, cx);
        self.focus_composer(window, cx);
    }

    /// Moves to the channel above or below.
    fn step_channel(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let next = {
            let node = self.client.node();
            let Some(state) = node.server(&server) else { return };
            let channels: Vec<EventId> =
                channels::listed(&node, state, self.channel).into_iter().map(|c| c.id).collect();
            let count = channels.len() as isize;
            let at = channels.iter().position(|c| Some(*c) == self.channel).unwrap_or(0) as isize;
            (count > 0).then(|| channels[(at + by).rem_euclid(count) as usize])
        };
        if let Some(channel) = next {
            self.select_channel(channel, window, cx);
        }
    }

    /// Shows a failure to the person. Returns whether it worked.
    pub fn report(&mut self, result: Result<()>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let worked = result.is_ok();
        if let Err(error) = result {
            window.push_notification((NotificationType::Error, SharedString::from(format!("{error:#}"))), cx);
        }
        self.refresh(window, cx);
        // Whatever was done here shows there too.
        self.tell_main(cx, |app, window, cx| app.refresh(window, cx));
        worked
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_owned();
        let Some((server, channel)) = self.server.zip(self.channel) else { return };
        if text.is_empty() {
            return;
        }
        self.left_unread = None;
        // Tags first: a name may have what looks like an emoji in it.
        let text = tags::encode(&text, &tags::people(&self.client.node(), &server));
        let text = emoji::encode(&text, &self.typed_emoji(self.server));
        let (editing, replying) = (self.editing, self.replying.clone());
        let result = self.client.act(server, |node| match editing {
            Some(target) => node.edit(server, target, &text),
            None => node.answer(server, channel, &text, &replying),
        });
        if result.is_ok() {
            self.replying.clear();
            if self.editing.take().is_some() {
                self.show_half_written(window, cx);
            } else {
                self.set_composer("", window, cx);
                self.keep_half_written(cx);
            }
        }
        if editing.is_none() {
            // Whoever answers has read it.
            self.new_after = None;
        }
        if self.report(result, window, cx) && editing.is_none() {
            self.list.scroll_to_end();
        }
    }

    /// Sends something as a message of its own, such as a sticker, leaving what is being written.
    pub fn send_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((server, channel)) = self.server.zip(self.channel) else { return };
        let replying = std::mem::take(&mut self.replying);
        let result = self.client.act(server, |node| node.answer(server, channel, text, &replying));
        if self.report(result, window, cx) {
            self.list.scroll_to_end();
        }
        self.focus_composer(window, cx);
    }

    /// Puts something where the caret is in the message box.
    pub fn write_in(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.composer.update(cx, |s, cx| s.insert(text, window, cx));
        self.focus_composer(window, cx);
    }

    pub fn start_edit(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.server.and_then(|s| Some(self.client.node().server(&s)?.message(&id)?.text.clone()));
        if let Some(text) = text {
            let people = self.server.map_or_else(Vec::new, |server| tags::people(&self.client.node(), &server));
            let text = emoji::decode(&text, &self.typed_emoji(self.server), &people);
            self.keep_half_written(cx);
            self.editing = Some(id);
            self.replying.clear();
            self.set_composer(&text, window, cx);
            // A multi-line box puts the caret at the start; edit from the end instead.
            let end = Position::new(text.matches('\n').count() as u32, u32::MAX);
            self.composer.update(cx, |s, cx| s.set_cursor_position(end, window, cx));
            self.focus_composer(window, cx);
            cx.notify();
        }
    }

    /// Answers a message, besides any others picked before. Once more leaves it out again.
    pub fn start_reply(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            self.show_half_written(window, cx);
        }
        if let Some(at) = self.replying.iter().position(|one| *one == id) {
            self.replying.remove(at);
        } else if self.replying.len() == MAX_REPLIES {
            let message = format!("You can answer up to {MAX_REPLIES} messages at once.");
            window.push_notification((NotificationType::Info, SharedString::from(message)), cx);
        } else {
            self.replying.push(id);
        }
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Leaves editing or replying. False if we were doing neither.
    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_editing = self.editing.take().is_some();
        if was_editing {
            self.show_half_written(window, cx);
        }
        let was_replying = !std::mem::take(&mut self.replying).is_empty();
        cx.notify();
        was_editing || was_replying
    }

    /// Up in an empty box edits your newest message.
    pub fn on_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.step_tag(-1, cx) || self.step_found(-1, cx) {
            return cx.stop_propagation();
        }
        if !self.composer.read(cx).value().is_empty() {
            return;
        }
        let mine = self.rows.iter().rev().find_map(|row| match row {
            // A card says nothing that could be changed.
            Row::Message(m) if m.mine && files_shared_in(&m.text).next().is_none() => Some(m.id),
            _ => None,
        });
        if let Some(id) = mine {
            self.start_edit(id, window, cx);
            cx.stop_propagation();
        }
    }

    pub fn on_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_tags(cx) || self.stop_finding(cx) || self.close_something(window, cx) || self.cancel(window, cx) {
            cx.stop_propagation();
        }
    }

    /// Closes what lies over the rest of the window. False if nothing did.
    fn close_something(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let menu = std::mem::take(&mut self.menu_open) || self.rail.slide(false);
        let list = std::mem::take(&mut self.simple.open);
        if list {
            self.focus_composer(window, cx);
        }
        let menu = menu || list;
        let over = !menu && !self.people_fit() && std::mem::take(&mut self.members_over);
        if menu || over {
            cx.notify();
        }
        menu || over || self.close_page(window, cx)
    }

    pub fn react(&mut self, id: EventId, emoji: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let result = self.client.act(server, |node| node.toggle_reaction(server, id, emoji));
        self.report(result, window, cx);
    }

    pub fn delete(&mut self, id: EventId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let result = self.client.act(server, |node| node.delete(server, id));
        self.report(result, window, cx);
    }

    pub fn load_earlier(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.limit += PAGE;
        self.refresh(window, cx);
    }

    /// Goes to a message, wherever it is, and makes it stand out for a moment.
    pub fn show_message(
        &mut self,
        (server, channel): (ServerId, EventId),
        id: EventId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        /// Messages before it that are shown too.
        const BEFORE: usize = 30;
        const STANDS_OUT: Duration = Duration::from_secs(3);
        if (self.server, self.channel) != (Some(server), Some(channel)) || self.pages.is_some() {
            if self.in_main(cx, move |app, window, cx| app.show_message((server, channel), id, window, cx)) {
                return;
            }
            self.open_channel(server, channel, window, cx);
        }
        let later = {
            let node = self.client.node();
            node.server(&server).and_then(|s| s.messages(&channel).iter().rev().position(|m| m.id == id))
        };
        let Some(later) = later else { return };
        self.limit = self.limit.max(later + BEFORE);
        self.refresh(window, cx);
        let is_it = |row: &Row| matches!(row, Row::Message(message) if message.id == id);
        let Some(at) = self.rows.iter().position(is_it) else { return };
        // With what was said just before it.
        self.list.scroll_to(ListOffset { item_ix: at.saturating_sub(2), offset_in_item: px(0.) });
        self.sought = Some(id);
        self.seeking = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STANDS_OUT).await;
            let _ = this.update(cx, |app, cx| {
                app.sought = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    pub fn pin(&mut self, id: EventId, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(server) = self.server else { return };
        let result = self.client.act(server, |node| node.pin(server, id, on));
        self.report(result, window, cx);
    }

    pub fn save_first_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().to_string();
        let result = self.client.set_display_name(&name);
        if self.report(result, window, cx) {
            window.focus(&self.focus, cx);
        }
    }

    /// Saves our name and pictures. For each picture: `None` leaves it, `Some(None)` takes it away.
    pub fn change_profile(
        &self,
        name: &str,
        photo: Option<Option<&[u8]>>,
        banner: Option<Option<&[u8]>>,
    ) -> Result<()> {
        // First, as it is the one part that may be refused.
        if self.client.node().display_name().as_deref() != Some(name.trim()) {
            self.client.set_display_name(name)?;
        }
        let before = self.client.node().my_pictures();
        let mut pictures = before;
        for (change, place) in [(photo, &mut pictures.photo), (banner, &mut pictures.banner)] {
            if let Some(data) = change {
                *place = data.map(|data| self.client.node().add_picture(data)).transpose()?;
            }
        }
        if pictures != before { self.client.set_my_pictures(pictures) } else { Ok(()) }
    }

    pub fn create_server(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = self.client.create_server(name);
        match result {
            Ok(server) => {
                self.select_server(server, window, cx);
                true
            }
            Err(error) => self.report(Err(error), window, cx),
        }
    }

    pub fn cancel_join(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.node().cancel_join(server);
        self.report(result, window, cx);
    }

    pub fn remove_member(
        &mut self,
        server: ServerId,
        member: Key,
        ban: bool,
        why: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = self.client.act(server, |node| node.remove_member(server, member, ban, why));
        self.report(result, window, cx)
    }

    pub fn unban(&mut self, server: ServerId, member: Key, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.client.act(server, |node| node.unban(server, member));
        self.report(result, window, cx);
    }

    pub fn set_admin(
        &mut self,
        server: ServerId,
        member: Key,
        admin: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.client.act(server, |node| node.set_admin(server, member, admin));
        self.report(result, window, cx);
    }

    pub fn set_owner(
        &mut self,
        server: ServerId,
        member: Key,
        owner: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.client.act(server, |node| node.set_owner(server, member, owner));
        self.report(result, window, cx);
    }

    /// Whether a thread can start from what is on screen.
    pub fn threads_here(&self) -> bool {
        let node = self.client.node();
        let place = self.server.filter(|id| node.talk(id).is_none()).and_then(|id| node.server(&id));
        place.zip(self.channel).and_then(|(s, id)| s.channel(&id)).is_some_and(|c| c.kind == ChannelKind::Text)
    }

    /// Draws again if something on screen may have changed by itself: a role that ran out, or a channel that opened.
    pub fn notice_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let timed = {
            let node = self.client.node();
            let mine = node.my_servers();
            mine.iter().filter_map(|id| node.server(id)).any(|state| {
                state.channels.iter().any(|c| c.gathering.is_some())
                    || state.roles.iter().any(|role| role.given.values().any(Option::is_some))
            })
        };
        if timed {
            self.refresh(window, cx);
        }
    }

    pub fn leave(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        // Leaving on purpose needs no warning.
        self.member_of.remove(&server);
        let result = self.client.act(server, |node| node.leave(server));
        self.report(result, window, cx);
    }

    /// Deletes a server for everyone. That was asked before.
    pub fn delete_server(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        self.member_of.remove(&server);
        let result = self.client.act(server, |node| node.delete_server(server));
        self.report(result, window, cx);
    }

    pub fn set_always_move(&mut self, always: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.always_move = always;
        let result = self.client.node().set_setting(ALWAYS_MOVE, if always { "on" } else { "off" });
        self.report(result, window, cx);
    }

    pub fn toggle_members(&mut self, cx: &mut Context<Self>) {
        let shown = self.members_shown();
        if self.people_give_way() {
            // Whoever asks for them now gets them in place of private messages.
            self.move_aside(false, cx);
            self.keep_aside(cx);
            self.show_members = true;
        } else if self.design == Design::Skies && self.main.is_none() && !self.people_fit() {
            self.members_over = !shown;
        } else {
            self.show_members = !shown;
        }
        cx.notify();
    }
}

impl Render for Earlybird {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        self.gallery.scale = window.scale_factor();
        self.room = window.viewport_size();
        if let Some(server) = self.server.filter(|_| self.is_inside()) {
            let inside = if self.is_aside() { self.as_aside(server, cx) } else { self.as_column(server, cx) };
            // The keys that are not for one conversation alone are for the window around it.
            return div()
                .track_focus(&self.focus)
                .on_action(cx.listener(|_, _: &SearchMessages, window, cx| search::open(window, cx)))
                .on_key_down(cx.listener(|this, event, window, cx| this.type_anywhere(event, window, cx)))
                .on_action(cx.listener(|this, _: &NextPart, window, cx| this.next_part(false, window, cx)))
                .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.next_part(true, window, cx)))
                .size_full()
                .flex()
                .child(inside);
        }
        if let Some(server) = self.server.filter(|_| self.main.is_some()) {
            return div()
                .key_context("Earlybird")
                .track_focus(&self.focus)
                .on_any_mouse_down(|_, window, _| window.prevent_default())
                .on_action(cx.listener(|this, _: &ToggleMembers, _, cx| this.toggle_members(cx)))
                .on_action(cx.listener(|this, _: &ToggleMute, _, cx| {
                    this.tell_main(cx, |app, _, cx| app.mute_by_key(cx));
                }))
                .on_action(cx.listener(|this, _: &ToggleDeafen, _, cx| {
                    this.tell_main(cx, |app, _, cx| app.deafen_by_key(cx));
                }))
                .on_action(cx.listener(|this, _: &LeaveCall, _, cx| {
                    this.tell_main(cx, |app, window, cx| app.leave_by_key(window, cx));
                }))
                .on_action(cx.listener(|this, _: &MakeLarger, window, cx| this.step_size(true, window, cx)))
                .on_action(cx.listener(|this, _: &MakeSmaller, window, cx| this.step_size(false, window, cx)))
                .on_action(cx.listener(|this, _: &UsualSize, window, cx| this.use_size(100, window, cx)))
                .on_key_down(cx.listener(|this, event, window, cx| this.type_anywhere(event, window, cx)))
                .on_action(cx.listener(|this, _: &NextPart, window, cx| this.next_part(false, window, cx)))
                .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.next_part(true, window, cx)))
                .size_full()
                .bg(p.rail)
                .text_color(p.text)
                .text_size(px(14.))
                .child(self.alone(server, cx));
        }
        let named = self.client.node().display_name().is_some();
        if named && self.keyless(window, cx) {
            // Unless it only has yet to be drawn.
            cx.on_next_frame(window, |this, window, cx| {
                if this.keyless(window, cx) {
                    this.focus_composer(window, cx);
                }
            });
        }
        self.note_spot();
        self.follow_stage(window, cx);
        let stage = stage::view(self, window, cx);
        let frame = match self.design {
            Design::Skies => skies::frame(self, stage, cx),
            Design::Simple => simple::frame(self, stage, cx),
        };
        let page = div()
            .key_context("Earlybird")
            .track_focus(&self.focus)
            // A click on nothing in particular leaves the keyboard where it is: mostly in the message box.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_action(cx.listener(|this, _: &QuickSwitch, window, cx| dialogs::quick_switch(this, window, cx)))
            .on_action(cx.listener(|_, _: &SearchMessages, window, cx| search::open(window, cx)))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_page(Place::App(Section::You), window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleMembers, _, cx| this.toggle_members(cx)))
            .on_action(cx.listener(|this, _: &NextChannel, window, cx| this.step_channel(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChannel, window, cx| this.step_channel(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextNew, window, cx| this.next_new(false, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousNew, window, cx| this.next_new(true, window, cx)))
            .on_action(cx.listener(|this, to: &GoTo, window, cx| this.go_to(to.0, window, cx)))
            .on_action(cx.listener(|this, _: &MarkRead, window, cx| {
                if let Some(server) = this.beside() {
                    this.read_server(server, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowShortcuts, window, cx| {
                this.open_page(Place::App(Section::Keys), window, cx);
            }))
            .on_action(cx.listener(|this, _: &MakeLarger, window, cx| this.step_size(true, window, cx)))
            .on_action(cx.listener(|this, _: &MakeSmaller, window, cx| this.step_size(false, window, cx)))
            .on_action(cx.listener(|this, _: &UsualSize, window, cx| this.use_size(100, window, cx)))
            .on_action(cx.listener(|this, _: &NextPart, window, cx| this.next_part(false, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousPart, window, cx| this.next_part(true, window, cx)))
            .on_key_down(cx.listener(|this, event, window, cx| this.type_anywhere(event, window, cx)))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.step_back(true, window, cx)))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| this.step_back(false, window, cx)))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.side_button(true, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.side_button(false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleMute, _, cx| this.mute_by_key(cx)))
            .on_action(cx.listener(|this, _: &ToggleDeafen, _, cx| this.deafen_by_key(cx)))
            .on_action(cx.listener(|this, _: &LeaveCall, window, cx| this.leave_by_key(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleShare, window, cx| this.toggle_share(window, cx)))
            .on_action(cx.listener(|this, _: &PopOut, window, cx| this.pop_out(window, cx)))
            .on_action(cx.listener(|this, _: &ShowAside, window, cx| this.toggle_aside(window, cx)))
            .on_action(cx.listener(|this, _: &ShowPlaces, window, cx| this.toggle_list(window, cx)))
            .on_action(cx.listener(|this, _: &OpenBeside, window, cx| simple::beside::pick(this, window, cx)))
            .on_action(cx.listener(|this, _: &FillScreen, window, cx| this.toggle_full(window, cx)))
            .on_action(cx.listener(|this, _: &LeaveFullScreen, window, cx| {
                if this.stage_is_full() {
                    this.fill_screen(false, window, cx);
                } else if !this.close_something(window, cx) {
                    cx.propagate();
                }
            }))
            .size_full()
            .bg(p.rail)
            .text_color(p.text)
            .text_size(px(14.))
            .child(frame)
            .children(mirror::view(self))
            .children((window.has_active_dialog(cx) && !window.is_fullscreen()).then(skies::frame::over_dialog))
            .child(crate::files::notice_files_held());
        #[cfg(feature = "driver")]
        let page = page
            .on_key_down(crate::files::stand_in_for_a_hand)
            .on_key_down(cx.listener(crate::shown::stand_in_for_hands));
        page
    }
}
