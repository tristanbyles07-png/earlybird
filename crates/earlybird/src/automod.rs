//! The page where admins choose what a server refuses to post.

use earlybird_core::{AutoMod, ServerId};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::pages::{Draft, Inside, boxed, head, note, part, warning};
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
    draft: Draft,
    _typing: Subscription,
}

pub fn page(app: &Earlybird, server: ServerId, window: &mut Window, cx: &mut Context<Earlybird>) -> Inside {
    let rules = app.client.node().server(&server).map(|s| s.automod.clone()).unwrap_or_default();
    let (entity, draft) = (cx.entity(), Draft::default());
    let kept = draft.clone();
    let form = cx.new(|cx| {
        let words = rules.words.join("\n");
        let words = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 8)
                .placeholder("One word or phrase on each line")
                .default_value(words)
        });
        let typing = cx.subscribe(&words, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Rules { app: entity, server, rules, words, problem: None, draft: kept, _typing: typing }
    });
    Inside::draft(form, draft)
}

impl Rules {
    /// As they are on the page.
    fn written(&self, cx: &App) -> AutoMod {
        let words = self.words.read(cx).value();
        let words = words.lines().map(str::trim).filter(|word| !word.is_empty()).map(str::to_owned).collect();
        AutoMod { words, ..self.rules.clone() }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (server, rules) = (self.server, self.written(cx));
        let result = self.app.update(cx, |app, cx| {
            let result = app.client.act(server, |node| node.set_automod(server, rules));
            app.refresh(window, cx);
            result
        });
        self.problem = result.as_ref().err().map(|error| format!("That did not work: {error:#}.").into());
        if result.is_ok() {
            self.draft.saved();
        }
        cx.notify();
    }
}

impl Render for Rules {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let kept = {
            let node = self.app.read(cx).client.node();
            node.server(&self.server).map(|state| state.automod.clone()).unwrap_or_default()
        };
        let changed = self.written(cx) != kept;
        let choices = CHOICES.map(|(label, about, pick)| {
            let on = *pick(&mut self.rules);
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::BOLD).text_color(p.bright).child(label))
                .child(note(about, cx));
            let switch = Switch::new(label).checked(on).accessibility_label(label);
            let switch = switch.on_click(cx.listener(move |this, on: &bool, _, cx| {
                *pick(&mut this.rules) = *on;
                cx.notify();
            }));
            boxed(cx).min_h(px(68.)).px(px(18.)).py_2().flex().items_center().gap_4().child(words).child(switch)
        });
        let save = self.draft.button("save-rules", "Save", changed);
        let save = save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let hint = "Whole words only. A * reaches further: rot* also refuses \"rotten\", and *fish \"swordfish\".";
        let words = part("WORDS TO REFUSE", cx).child(Textarea::new(&self.words)).child(note(hint, cx));
        div()
            .max_w(px(680.))
            .child(head("Message filter", "What it stops never reaches anyone. Admins are not filtered.", None, cx))
            .child(div().flex().flex_col().gap_2().children(choices))
            .child(words.mt(px(24.)))
            .children(warning("automod-problem", &self.problem, cx).map(|warning| div().mt_3().child(warning)))
            .child(div().mt(px(18.)).flex().child(save))
    }
}
