//! What friends see us doing: words of our own and, only for those who turn it on, the game and the music.

use std::time::Duration;

use anyhow::Result;
use earlybird_net::Status;
use gpui_kit::*;

use crate::app::Earlybird;

const WORDS: &str = "status/words";
const GAME: &str = "status/game";
const MUSIC: &str = "status/music";
const LOOK_EVERY: Duration = Duration::from_secs(15);

/// What friends are to see of what we do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub words: String,
    pub game: bool,
    pub music: bool,
}

pub fn shown(app: &Earlybird) -> Shown {
    let words = app.client.node().setting(WORDS).unwrap_or_default();
    Shown { words, game: is_on(app, GAME), music: is_on(app, MUSIC) }
}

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

    /// Keeps what friends are to see of what we do, and shows it from now on.
    pub fn show_others(&mut self, shown: &Shown, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let on = |on: bool| if on { "on" } else { "off" };
        {
            let node = self.client.node();
            node.set_setting(WORDS, &shown.words)?;
            node.set_setting(GAME, on(shown.game))?;
            node.set_setting(MUSIC, on(shown.music))?;
        }
        self.restart_status(window, cx);
        Ok(())
    }

    fn restart_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tell_main(cx, Self::restart_status) {
            return;
        }
        self.clockwork = Self::keep_time(window, cx);
    }
}
