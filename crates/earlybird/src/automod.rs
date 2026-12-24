//! Where admins choose what a server refuses to post.

use earlybird_core::{AutoMod, ServerId};
use gpui_kit::TestSupportExt;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::profile::small_heading;
use crate::theme::palette;

type Pick = fn(&mut AutoMod) -> &mut bool;

const CHOICES: [(&str, &str, Pick); 3] = [
    ("No links", "Refuses web addresses.", |rules| &mut rules.no_links),
    ("No invites", "Refuses invites to Earlybird servers.", |rules| &mut rules.no_invites),
    ("No flooding", "Refuses more than 8 messages from one person in 10 seconds.", |rules| &mut rules.no_flooding),
];

struct Rules {
    app: Entity<Earlybird>,
    server: ServerId,
    rules: AutoMod,
    words: Entity<TextareaState>,
    problem: Option<SharedString>,
}

pub fn open(app: &mut Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) {
    let rules = app.client.node().server(&server).map(|s| s.automod.clone()).unwrap_or_default();
    let entity = cx.entity();
    let form = cx.new(|cx| {
        let words = rules.words.join("\n");
        let words = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 8)
                .placeholder("One word or phrase on each line")
                .default_value(words)
        });
        Rules { app: entity, server, rules, words, problem: None }
    });
    window.open_dialog(cx, move |dialog, _, _| dialog.title("AutoMod").w(px(500.)).child(form.clone()));
}

impl Rules {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.words.read(cx).value();
        let words = words.lines().map(str::trim).filter(|word| !word.is_empty()).map(str::to_owned).collect();
        let rules = AutoMod { words, ..self.rules.clone() };
        let server = self.server;
        let result = self.app.update(cx, |app, _| app.client.act(server, |node| node.set_automod(server, rules)));
        match result {
            Ok(()) => window.close_dialog(cx),
            Err(error) => self.problem = Some(format!("That did not work: {error:#}.").into()),
        }
        cx.notify();
    }
}

impl Render for Rules {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let choices = CHOICES.map(|(label, about, pick)| {
            let on = *pick(&mut self.rules);
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(p.bright).child(label))
                        .child(div().text_size(px(12.)).text_color(p.muted).child(about)),
                )
                .child(Switch::new(label).checked(on).accessibility_label(label).on_click(cx.listener(
                    move |this, on: &bool, _, cx| {
                        *pick(&mut this.rules) = *on;
                        cx.notify();
                    },
                )))
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_color(p.secondary).child(
                "Messages that break these rules are refused on every member's PC. They do not apply to admins.",
            ))
            .children(choices)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(small_heading("WORDS TO REFUSE", cx))
                    .child(Textarea::new(&self.words))
                    .child(div().text_size(px(12.)).text_color(p.muted).child(
                        "Whole words only. A * reaches further: rot* also refuses \"rotten\", and *fish \"swordfish\".",
                    )),
            )
            .children(self.problem.clone().map(|problem| {
                div()
                    .id("automod-problem")
                    .aria_label(problem.clone())
                    .test_support()
                    .text_color(p.danger)
                    .child(problem)
            }))
            .child(
                div().flex().justify_end().child(
                    Button::new("save-rules")
                        .primary()
                        .label("Save rules")
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                ),
            )
    }
}
