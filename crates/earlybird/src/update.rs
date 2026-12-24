//! Newer versions: looking for them now and then, saying so in a pop-up, and changing to one.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use earlybird_net::Reach;
use earlybird_net::update::{self, PAGE, Release, Source, Version};
use gpui_kit::TestSupportExt;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::install;
use crate::profile::small_heading;
use crate::theme::palette;

/// How often to look by itself.
const LOOK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// How long to wait when that did not work, such as before there is a connection.
const TRY_AGAIN: Duration = Duration::from_secs(if cfg!(feature = "driver") { 1 } else { 10 * 60 });
/// How often to see whether there is something to ask, and whether it is a good moment.
const TICK: Duration = if cfg!(feature = "driver") { Duration::from_millis(300) } else { Duration::from_secs(5) };
/// The setting for not looking by itself.
const OFF: &str = "updates/off";
/// The setting for the version that was here last.
const LAST: &str = "updates/last";

pub enum News {
    /// Not looked yet.
    Nothing,
    Looking,
    /// This is the newest.
    Latest,
    Found(Release),
    /// It is on its way: this many bytes so far.
    Coming(Release, Arc<AtomicU64>),
    Problem(SharedString),
}

/// What we know about newer versions. The pop-up and the settings both show it.
pub struct Updates {
    /// Nowhere for copies that keep to this computer.
    source: Option<Source>,
    pub news: News,
    /// What the pop-up was shown for.
    told: Option<Version>,
    looked: Option<Instant>,
    work: Task<()>,
    /// Draws how far it is.
    redraw: Task<()>,
}

impl Updates {
    pub fn new(reach: Reach) -> Self {
        let source = if cfg!(feature = "driver") {
            std::env::var("EARLYBIRD_TEST_UPDATES").ok().map(|address| Source::stand_in(&address))
        } else {
            // One that is being worked on is not to be replaced.
            (reach == Reach::Internet && !cfg!(debug_assertions)).then(Source::github)
        };
        let idle = || Task::ready(());
        Self { source, news: News::Nothing, told: None, looked: None, work: idle(), redraw: idle() }
    }

    pub fn can_look(&self) -> bool {
        self.source.is_some()
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone().filter(|_| !matches!(self.news, News::Coming(..))) else { return };
        (self.news, self.looked) = (News::Looking, Some(Instant::now()));
        let answer = cx.background_executor().spawn(async move { update::newer(&source, Version::ours()) });
        self.work = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.news = match answer {
                    Ok(Some(release)) => News::Found(release),
                    Ok(None) => News::Latest,
                    Err(error) => News::Problem(format!("Could not look for a new version: {error:#}.").into()),
                };
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Fetches what was found, puts it in the place of this program, and starts it.
    pub fn change(&mut self, cx: &mut Context<Self>) {
        let (News::Found(release), Some(source)) = (&self.news, self.source.clone()) else { return };
        let (release, so_far) = (release.clone(), Arc::new(AtomicU64::new(0)));
        self.news = News::Coming(release.clone(), so_far.clone());
        let work = cx.background_executor().spawn(async move {
            let program = std::env::current_exe().context("cannot tell where this program is")?;
            let new = program.with_extension("new");
            update::fetch(&source, &release, &new, &so_far)?;
            install::change_to(&new, &program, install::hand_over)
        });
        self.work = cx.spawn(async move |this, cx| {
            let result: Result<()> = work.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => {
                    this.redraw = Task::ready(());
                    this.news = News::Problem(format!("The update did not work: {error:#}.").into());
                    cx.notify();
                }
            });
        });
        self.redraw = cx.spawn(async move |this, cx| {
            while this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        });
    }
}

/// Whether to look by itself.
pub fn is_on(app: &Earlybird) -> bool {
    app.client.node().setting(OFF).is_none_or(|off| off.is_empty())
}

pub fn turn(app: &Earlybird, on: bool) {
    let _ = app.client.node().set_setting(OFF, if on { "" } else { "1" });
}

impl Earlybird {
    /// Looks for newer versions as long as the window is open, and asks about them at a good moment.
    pub fn watch_for_updates(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.background_executor().spawn(async { install::tidy() }).detach();
        cx.spawn_in(window, async move |this, cx| {
            while this.update_in(cx, |app, window, cx| app.mind_updates(window, cx)).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        })
    }

    /// Says so if we were changed for a newer version since last time.
    pub fn say_if_updated(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ours = env!("CARGO_PKG_VERSION");
        let node = self.client.node();
        let last = node.setting(LAST);
        if last.as_deref() == Some(ours) {
            return;
        }
        let _ = node.set_setting(LAST, ours);
        drop(node);
        if last.is_some() {
            let text = SharedString::from(format!("Earlybird is now version {ours}"));
            window.push_notification((NotificationType::Success, text), cx);
        }
    }

    fn mind_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Not over a call, a pop-up, or something they are writing.
        let writing = !self.composer.read(cx).value().is_empty();
        let named = self.client.node().display_name().is_some();
        if self.call.is_some() || writing || !named || window.has_active_dialog(cx) {
            return;
        }
        let updates = self.updates.read(cx);
        let wait = if matches!(updates.news, News::Problem(_)) { TRY_AGAIN } else { LOOK_EVERY };
        if updates.can_look() && is_on(self) && updates.looked.is_none_or(|looked| looked.elapsed() > wait) {
            self.updates.update(cx, |updates, cx| updates.look(cx));
        }
        let found = match &self.updates.read(cx).news {
            News::Found(release) => Some(release.version),
            _ => None,
        };
        if found.is_some() && found != self.updates.read(cx).told {
            self.updates.update(cx, |updates, _| updates.told = found);
            offer(self, window, cx);
        } else if found.is_none() && install::should_ask(self) {
            install::offer(self, window, cx);
        }
    }
}

/// The pop-up.
struct Offer {
    updates: Entity<Updates>,
    _changes: Subscription,
}

pub fn offer(app: &Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let updates = app.updates.clone();
    let offer = cx.new(|cx| {
        let changes = cx.observe(&updates, |_, _, cx| cx.notify());
        Offer { updates, _changes: changes }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("A new version").w(px(460.)).child(offer.clone()));
}

/// What changed, as the change log has it: headings, points and plain words.
fn notes(text: &str, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    let plain = text.replace("**", "").replace('`', "");
    let line = |line: &str| {
        if let Some(heading) = line.strip_prefix('#') {
            let heading = heading.trim_start_matches('#').trim().to_uppercase();
            return div().pt_2().child(small_heading(heading, cx)).into_any_element();
        }
        let point = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        let words = div().flex_1().min_w_0().child(point.unwrap_or(line).to_owned());
        div().flex().gap_2().text_color(p.text).children(point.map(|_| "•")).child(words).into_any_element()
    };
    plain.lines().map(str::trim).filter(|line| !line.is_empty()).map(line).collect()
}

/// How far it is, with a bar.
pub fn progress(release: &Release, so_far: &AtomicU64, cx: &App) -> AnyElement {
    let p = palette(cx);
    let here = so_far.load(Ordering::Relaxed);
    let megabytes = |bytes: u64| bytes / 1_000_000;
    let words = match here == release.bytes {
        true => "Starting the new version…".to_owned(),
        false => format!("{} of {} MB", megabytes(here), megabytes(release.bytes)),
    };
    let part = here as f32 / release.bytes.max(1) as f32;
    div()
        .id("update-progress")
        .aria_label(words.clone())
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_color(p.secondary).child(words))
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .bg(p.field)
                .child(div().h_full().rounded_full().bg(p.accent).w(relative(part.clamp(0., 1.)))),
        )
        .into_any_element()
}

/// To get it by hand when that did not work.
pub fn page_button() -> Button {
    Button::new("download-page").label("Open the download page").on_click(|_, _, cx| cx.open_url(PAGE))
}

impl Render for Offer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let page = div().flex().flex_col().gap_4();
        let later = |label: &'static str| {
            Button::new("later").ghost().label(label).on_click(|_, window, cx| window.close_dialog(cx))
        };
        let buttons = |buttons: [Button; 2]| div().flex().justify_end().gap_2().children(buttons);
        match &self.updates.read(cx).news {
            News::Found(release) => {
                let title = format!("Earlybird {} is ready", release.version);
                let most = (window.viewport_size().height * 0.4).min(px(280.));
                let what = div().id("update-notes").max_h(most).overflow_y_scroll().flex().flex_col().gap_1();
                let about = format!(
                    "It downloads {} MB, then Earlybird closes and opens again. Your servers and messages stay.",
                    release.bytes / 1_000_000
                );
                let now = Button::new("update-now").primary().label("Update now");
                let now = now.on_click(cx.listener(|this, _, _, cx| {
                    this.updates.update(cx, |updates, cx| updates.change(cx));
                }));
                page.child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(p.bright).child(title))
                    .child(what.children(notes(&release.notes, cx)))
                    .child(div().text_size(px(13.)).text_color(p.secondary).child(about))
                    .child(buttons([later("Later"), now]))
            }
            News::Coming(release, so_far) => page.child(progress(release, so_far, cx)),
            News::Problem(problem) => page
                .child(div().id("update-problem").aria_label(problem.clone()).test_support().child(problem.clone()))
                .child(buttons([later("Close"), page_button().primary()])),
            News::Nothing | News::Looking | News::Latest => page.child("This is the newest version."),
        }
    }
}
