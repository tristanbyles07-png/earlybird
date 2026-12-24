//! What friends see us doing: words of our own and, only for those who turn it on, the game and the music.

use std::time::Duration;

use earlybird_net::Status;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::dialogs;
use crate::profile::small_heading;
use crate::theme::palette;

const WORDS: &str = "status/words";
const GAME: &str = "status/game";
const MUSIC: &str = "status/music";
const LOOK_EVERY: Duration = Duration::from_secs(15);

fn is_on(app: &Earlybird, setting: &str) -> bool {
    app.client.node().setting(setting).as_deref() == Some("on")
}

/// What is open and what plays, asked of Windows only for what is shown.
fn look(game: bool, music: bool) -> (Option<String>, Option<String>) {
    // Test builds never look at what this PC does.
    if cfg!(feature = "driver") {
        let made_up = |on: bool, name: &str| on.then(|| std::env::var(name).ok()).flatten();
        return (made_up(game, "EARLYBIRD_TEST_GAME"), made_up(music, "EARLYBIRD_TEST_MUSIC"));
    }
    (game.then(earlybird_screen::game).flatten(), music.then(earlybird_screen::music).flatten())
}

impl Earlybird {
    /// Looks now and then at what to show friends, and at what is about to start.
    pub fn keep_time(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let wanted = this.update_in(cx, |app, window, cx| {
                    app.announce_events(window, cx);
                    app.notice_time(window, cx);
                    (is_on(app, GAME), is_on(app, MUSIC))
                });
                let Ok((game, music)) = wanted else { return };
                let (playing, listening) = cx.background_executor().spawn(async move { look(game, music) }).await;
                let shown = this.update(cx, |app, _| {
                    // They may have turned it off since.
                    let playing = playing.filter(|_| is_on(app, GAME));
                    let listening = listening.filter(|_| is_on(app, MUSIC));
                    let words = app.client.node().setting(WORDS).unwrap_or_default();
                    app.client.set_status(Status { words, playing, listening });
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        })
    }

    fn restart_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tell_main(cx, Self::restart_status) {
            return;
        }
        self.clockwork = Self::keep_time(window, cx);
    }
}

struct Form {
    app: Entity<Earlybird>,
    words: Entity<InputState>,
    game: bool,
    music: bool,
}

pub fn edit(app: &mut Earlybird, window: &mut Window, cx: &mut Context<Earlybird>) {
    let words = app.client.node().setting(WORDS).unwrap_or_default();
    let (entity, game, music) = (cx.entity(), is_on(app, GAME), is_on(app, MUSIC));
    let form = cx.new(|cx| {
        let words = cx.new(|cx| InputState::new(window, cx).placeholder("Back in five minutes").default_value(words));
        dialogs::focus_later(&words, window, cx);
        Form { app: entity, words, game, music }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Your status").w(px(460.)).child(form.clone()));
}

impl Form {
    fn save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let on = |on: bool| if on { "on" } else { "off" };
        let words = self.words.read(cx).value().trim().to_owned();
        let (game, music) = (on(self.game), on(self.music));
        window.close_dialog(cx);
        self.app.update(cx, |app, cx| {
            let saved = {
                let node = app.client.node();
                let words = node.set_setting(WORDS, &words);
                words.and_then(|()| node.set_setting(GAME, game)).and_then(|()| node.set_setting(MUSIC, music))
            };
            app.report(saved, window, cx);
            app.restart_status(window, cx);
        });
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let choice = |id: &'static str, label: &'static str, about: &'static str, on: bool| {
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().text_color(p.bright).child(label))
                .child(div().text_size(px(12.)).text_color(p.muted).child(about));
            (div().flex().items_center().gap_4().child(words), Switch::new(id).checked(on).accessibility_label(label))
        };
        let (game, game_switch) = choice(
            "show-game",
            "Show the game I'm playing",
            "Found by the folder it is installed in: Steam, Epic, Xbox, GOG, Riot, EA and Ubisoft games.",
            self.game,
        );
        let (music, music_switch) = choice(
            "show-music",
            "Show the music I'm listening to",
            "The song in Spotify, Apple Music, iTunes and similar players. Never what plays in a web browser.",
            self.music,
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(small_heading("IN YOUR WORDS", cx))
                    .child(Input::new(&self.words)),
            )
            .child(game.child(game_switch.on_click(cx.listener(|this, on: &bool, _, cx| {
                this.game = *on;
                cx.notify();
            }))))
            .child(music.child(music_switch.on_click(cx.listener(|this, on: &bool, _, cx| {
                this.music = *on;
                cx.notify();
            }))))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child("Everyone on your servers sees this while you are online. It is not stored on their PCs."),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("save-status")
                        .primary()
                        .label("Save status")
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                ),
            )
    }
}
