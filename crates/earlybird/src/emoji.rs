//! Emoji and stickers: how they look in messages, and picking one.

use earlybird_core::{AssetKind, Custom, EventId, Piece, ServerId, pieces};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Earlybird;
use crate::design::{corner, letters, style};
use crate::ease::Reachable;
use crate::gallery::{Clock, Spot, draw};
use crate::tagging;
use crate::tags::{self, Taggable};
use crate::theme::palette;

/// Every computer has these. The words are what they are found by.
const COMMON: [(&str, &str); 90] = [
    ("😀", "grin happy smile"),
    ("😂", "laugh joy tears lol"),
    ("🤣", "laugh floor rofl"),
    ("😊", "blush smile happy"),
    ("🙂", "smile slight"),
    ("😉", "wink"),
    ("😍", "love heart eyes"),
    ("😘", "kiss"),
    ("😎", "cool sunglasses"),
    ("🤓", "nerd glasses"),
    ("🤔", "think hmm"),
    ("😐", "neutral meh"),
    ("🙄", "eye roll"),
    ("😏", "smirk"),
    ("😬", "grimace awkward"),
    ("😴", "sleep tired"),
    ("🥱", "yawn bored"),
    ("😭", "cry sob sad"),
    ("😢", "cry sad tear"),
    ("🥺", "plead please"),
    ("😤", "huff angry"),
    ("😡", "angry mad"),
    ("🤬", "swear angry"),
    ("🤯", "mind blown"),
    ("😱", "scream shock fear"),
    ("😳", "flushed embarrassed"),
    ("🥵", "hot"),
    ("🥶", "cold freeze"),
    ("🤢", "sick"),
    ("🤮", "vomit sick"),
    ("🤡", "clown"),
    ("💀", "skull dead"),
    ("👻", "ghost"),
    ("👽", "alien"),
    ("🤖", "robot"),
    ("💩", "poop"),
    ("😈", "devil"),
    ("🥳", "party birthday"),
    ("🤠", "cowboy"),
    ("🫡", "salute"),
    ("🫠", "melt"),
    ("👍", "thumbs up yes good"),
    ("👎", "thumbs down no bad"),
    ("👏", "clap"),
    ("🙌", "hands up hooray"),
    ("🙏", "pray please thanks"),
    ("🤝", "handshake deal"),
    ("👋", "wave hello bye"),
    ("👌", "ok perfect"),
    ("✌️", "peace victory"),
    ("🤞", "fingers crossed luck"),
    ("🤙", "call me"),
    ("💪", "strong muscle"),
    ("👀", "eyes look"),
    ("🧠", "brain smart"),
    ("❤️", "heart love red"),
    ("🧡", "heart orange"),
    ("💛", "heart yellow"),
    ("💚", "heart green"),
    ("💙", "heart blue"),
    ("💜", "heart purple"),
    ("🖤", "heart black"),
    ("💔", "heart broken"),
    ("🔥", "fire hot lit"),
    ("✨", "sparkles"),
    ("⭐", "star"),
    ("🎉", "party tada"),
    ("🎂", "cake birthday"),
    ("🎁", "gift present"),
    ("🏆", "trophy win"),
    ("🎮", "game controller"),
    ("🎧", "headphones music"),
    ("🎵", "music note"),
    ("🎬", "film movie"),
    ("📷", "camera photo"),
    ("💻", "computer laptop"),
    ("📌", "pin"),
    ("✅", "check yes done"),
    ("❌", "cross no wrong"),
    ("❓", "question"),
    ("❗", "exclamation"),
    ("💯", "hundred perfect"),
    ("🍕", "pizza"),
    ("🍔", "burger"),
    ("🍺", "beer"),
    ("☕", "coffee"),
    ("🐦‍⬛", "crow bird black"),
    ("🐱", "cat"),
    ("🐶", "dog"),
    ("🌈", "rainbow"),
];

/// Words longer than this are broken, so that they cannot run off the side.
const LONG_WORD: usize = 40;

/// An emoji or a sticker at a size. A frame with its name until its picture is here.
pub fn show(app: &Earlybird, custom: &Custom, size: f32, cx: &mut Context<Earlybird>) -> Div {
    let p = palette(cx);
    let spot = if size > Spot::Emoji.width() { Spot::Sticker } else { Spot::Emoji };
    let picture = app.picture(custom.file, spot, cx).and_then(|picture| draw(&picture, true, |image| image, cx));
    let missing = picture.is_none();
    div().flex_none().size(px(size)).children(picture).when(missing, |this| this.rounded(corner(4., cx)).bg(p.surface))
}

/// One in a message: pointing at it gives its name, pressing it the choice to keep it.
fn pressable(app: &Earlybird, id: ElementId, custom: Custom, size: f32, cx: &mut Context<Earlybird>) -> AnyElement {
    let name = SharedString::from(format!(":{}:", custom.name));
    show(app, &custom, size, cx)
        .id(id)
        .aria_label(name.clone())
        .test_support()
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .on_click(cx.listener(move |_, _, window, cx| card(custom.clone(), window, cx)))
        .into_any_element()
}

/// The words of a message, with any emoji and tags among them. `ink` if they lie on a colour, as our own do in
/// Skies.
pub fn text(app: &Earlybird, text: &str, ink: Option<Hsla>, cx: &mut Context<Earlybird>) -> Div {
    let size = style(cx).said;
    let line_height = (size * 1.45).round();
    let block = div().text_size(px(size)).line_height(px(line_height));
    let found = pieces(text);
    if found.iter().all(|piece| matches!(piece, Piece::Text(_))) {
        return block.child(SharedString::from(text.to_owned()));
    }
    let customs = found.iter().filter(|piece| matches!(piece, Piece::Custom(_))).count();
    let alone = customs <= 12
        && found.iter().all(|piece| match piece {
            Piece::Text(words) => words.trim().is_empty(),
            Piece::Custom(_) | Piece::Shared(_) => true,
            Piece::Tag(_) => false,
        });
    let mut lines = vec![Vec::new()];
    for (n, piece) in found.into_iter().enumerate() {
        match piece {
            Piece::Custom(custom) => {
                let size = match custom.kind {
                    AssetKind::Sticker => Spot::Sticker.width(),
                    _ if alone => Spot::Emoji.width(),
                    _ => line_height,
                };
                let one = pressable(app, ("custom", n).into(), custom, size, cx);
                if let Some(line) = lines.last_mut() {
                    line.push(div().mr(px(2.)).child(one).into_any_element());
                }
            }
            Piece::Tag(tag) => {
                if let Some(line) = lines.last_mut() {
                    line.push(tagging::shown(app, ("tag", n).into(), tag, ink, cx));
                }
            }
            // Shown as a card below.
            Piece::Shared(_) => {}
            Piece::Text(words) => {
                for (n, line) in words.split('\n').enumerate() {
                    if n > 0 {
                        lines.push(Vec::new());
                    }
                    // Word by word, so that lines break where they would without the emoji.
                    for word in line.split_inclusive(' ') {
                        let letters: Vec<char> = word.chars().collect();
                        for part in letters.chunks(LONG_WORD) {
                            // Spaces at the end of an element take no room unless they cannot be broken at.
                            let part: String = part.iter().map(|c| if *c == ' ' { '\u{a0}' } else { *c }).collect();
                            if let Some(line) = lines.last_mut() {
                                line.push(div().child(part).into_any_element());
                            }
                        }
                    }
                }
            }
        }
    }
    let lines =
        lines.into_iter().map(|line| div().min_h(px(line_height)).flex().flex_wrap().items_center().children(line));
    block.flex().flex_col().children(lines)
}

/// What an emoji is, with the choice to keep it for use anywhere.
fn card(custom: Custom, window: &mut Window, cx: &mut Context<Earlybird>) {
    let app = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let kind = if custom.kind == AssetKind::Sticker { "sticker" } else { "emoji" };
        let (picture, equipped) = app.update(cx, |app, cx| {
            let size = if custom.kind == AssetKind::Sticker { Spot::Sticker.width() } else { 96. };
            let mine =
                app.client.node().equipped().iter().any(|one| (one.kind, one.file) == (custom.kind, custom.file));
            (show(app, &custom, size, cx), mine)
        });
        let (app, custom) = (app.clone(), custom.clone());
        let label = if equipped { "Put away" } else { "Equip" };
        dialog
            .title(format!(":{}:", custom.name))
            .w(px(360.))
            .child(div().flex().flex_col().items_center().gap_3().child(picture).child(
                div().text_center().text_color(p.secondary).child(if equipped {
                    format!("You have this {kind} equipped. You can use it on every server.")
                } else {
                    format!("Equip this {kind} to use it on every server, and keep it even if you leave this one.")
                }),
            ))
            .footer(div().flex().justify_end().child(Button::new("equip").primary().label(label).on_click(
                move |_, window, cx| {
                    app.update(cx, |app, cx| {
                        let result = app.client.node().toggle_equipped(&custom);
                        app.report(result, window, cx);
                    });
                },
            )))
    });
}

/// What the one picked is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Write,
    React(EventId),
}

struct Picker {
    app: Entity<Earlybird>,
    search: Entity<InputState>,
    server: Option<ServerId>,
    purpose: Use,
    stickers: bool,
    _typing: Subscription,
}

/// Opens the emoji to pick from: the common ones, the server's and those equipped. Stickers too, unless it is to react.
pub fn pick(app: &Earlybird, purpose: Use, stickers: bool, window: &mut Window, cx: &mut Context<Earlybird>) {
    let (entity, server) = (cx.entity(), app.server);
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find by name"));
    let focus = search.clone();
    window.defer(cx, move |window, cx| focus.update(cx, |s, cx| s.focus(window, cx)));
    let picker = cx.new(|cx| Picker {
        app: entity,
        _typing: cx.observe(&search, |_, _, cx| cx.notify()),
        search,
        server,
        purpose,
        stickers,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(if stickers { "Stickers" } else { "Emoji" }).w(px(452.)).child(picker.clone())
    });
}

impl Picker {
    fn chosen(&self, what: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        let (purpose, stickers) = (self.purpose, self.stickers);
        self.app.update(cx, |app, cx| match purpose {
            Use::React(id) => app.react(id, what, window, cx),
            Use::Write if stickers => app.send_text(what, window, cx),
            Use::Write => app.write_in(what, window, cx),
        });
    }

    fn group(&self, title: SharedString, tiles: Vec<AnyElement>, cx: &App) -> Option<Div> {
        (!tiles.is_empty()).then(|| {
            let heading = div().text_size(letters(12., cx)).font_weight(FontWeight::SEMIBOLD).child(title);
            div().flex().flex_col().gap_1().child(heading).child(div().flex().flex_wrap().gap(px(4.)).children(tiles))
        })
    }

    fn tile(id: impl Into<ElementId>, label: SharedString, size: f32, inside: Div, cx: &App) -> Stateful<Div> {
        let p = palette(cx);
        let tip = label.clone();
        div()
            .id(id)
            .aria_label(label)
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded(corner(6., cx))
            .cursor_pointer()
            .reachable(cx)
            .hover(|s| s.bg(p.hover))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(inside)
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let kind = if self.stickers { AssetKind::Sticker } else { AssetKind::Emoji };
        let (here, equipped) = self.app.read(cx).customs(self.server, kind);
        let (size, room) = if self.stickers { (120., 128.) } else { (32., 40.) };
        // Each comes with its own clock, so that only this list is drawn again as they move.
        let part = cx.entity_id();
        let mut groups = Vec::new();
        for (n, (title, customs)) in [("EQUIPPED", equipped), ("ON THIS SERVER", here)].into_iter().enumerate() {
            let mut tiles = Vec::new();
            for (i, custom) in customs.into_iter().enumerate().filter(|(_, c)| c.name.to_lowercase().contains(&query)) {
                let picture =
                    self.app.update(cx, |app, cx| Clock::drawing(part, cx, |cx| show(app, &custom, size, cx)));
                let label = SharedString::from(format!(":{}:", custom.name));
                let written = if self.stickers || self.purpose != Use::Write {
                    custom.to_string()
                } else {
                    format!(":{}: ", custom.name)
                };
                let tile = Self::tile((title, i), label, room, picture, cx);
                tiles.push(
                    tile.test_support()
                        .on_click(cx.listener(move |this, _, window, cx| this.chosen(&written, window, cx)))
                        .into_any_element(),
                );
            }
            groups.extend(self.group(title.into(), tiles, cx).map(|group| group.id(("group", n))));
        }
        if !self.stickers {
            let fits = |words: &str| words.split(' ').any(|word| word.starts_with(&query));
            let mut tiles = Vec::new();
            for (i, (emoji, _)) in COMMON.iter().enumerate().filter(|(_, (_, words))| fits(words)) {
                let picture = div().text_size(px(24.)).line_height(px(32.)).child(*emoji);
                let tile = Self::tile(("common", i), (*emoji).into(), room, picture, cx);
                tiles.push(
                    tile.test_support()
                        .on_click(cx.listener(move |this, _, window, cx| this.chosen(emoji, window, cx)))
                        .into_any_element(),
                );
            }
            groups.extend(self.group("COMMON".into(), tiles, cx).map(|group| group.id("common")));
        }
        let nothing = groups.is_empty().then(|| {
            div().text_color(p.secondary).child(if !query.is_empty() {
                "Nothing by that name."
            } else {
                "No stickers yet. Admins add them from the server menu, under \"Emoji, stickers and sounds\"."
            })
        });
        let height = px(360.).min(window.viewport_size().height - px(220.));
        div().flex().flex_col().gap_3().child(Input::new(&self.search)).child(
            div()
                .id("choices")
                .h(height)
                .overflow_y_scroll()
                .text_color(p.muted)
                .flex()
                .flex_col()
                .gap_3()
                .children(nothing)
                .children(groups),
        )
    }
}

/// The two buttons in the box you write in.
pub fn buttons(cx: &mut Context<Earlybird>) -> [Button; 2] {
    let p = palette(cx);
    [
        ("stickers", IconName::Sticker, "Send a sticker", true),
        ("emoji", IconName::FaceSlightlySmiling, "Add an emoji", false),
    ]
    .map(|(id, icon, tip, stickers)| {
        crate::sidebar::tool(id, icon, tip)
            .text_color(p.secondary)
            .on_click(cx.listener(move |app, _, window, cx| pick(app, Use::Write, stickers, window, cx)))
    })
}

/// What someone types becomes what is sent: `:name:` for an emoji they may use turns into the emoji itself.
pub fn encode(text: &str, usable: &[Custom]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(':') {
        let after = &rest[start + 1..];
        let found = after.find(':').and_then(|end| {
            let name = &after[..end];
            let exact = usable.iter().find(|custom| custom.name == name);
            Some((end, exact.or_else(|| usable.iter().find(|custom| custom.name.eq_ignore_ascii_case(name)))?))
        });
        match found {
            Some((end, custom)) => {
                out.push_str(&rest[..start]);
                out.push_str(&custom.to_string());
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[..=start]);
                rest = after;
            }
        }
    }
    out + rest
}

/// The other way around, for changing a message, with its tags too. What would not come back that way stays as it is
/// stored.
pub fn decode(text: &str, usable: &[Custom], people: &[Taggable]) -> String {
    let word = |piece: Piece| match piece {
        Piece::Text(text) => text.to_owned(),
        Piece::Custom(custom) => {
            let typed = format!(":{}:", custom.name);
            if encode(&typed, usable) == custom.to_string() { typed } else { custom.to_string() }
        }
        Piece::Shared(shared) => shared.to_string(),
        Piece::Tag(tag) => tags::decode(&tag, people).unwrap_or_else(|| tag.to_string()),
    };
    pieces(text).into_iter().map(word).collect()
}

impl Earlybird {
    /// The emoji or stickers we may use: the server's, and those we have equipped that it does not have.
    pub fn customs(&self, server: Option<ServerId>, kind: AssetKind) -> (Vec<Custom>, Vec<Custom>) {
        let node = self.client.node();
        let state = server.and_then(|id| node.server(&id));
        let here: Vec<Custom> = state.map_or_else(Vec::new, |s| s.assets_of(kind).map(Custom::from).collect());
        let mut equipped = node.equipped();
        equipped.retain(|one| one.kind == kind && here.iter().all(|other| other.file != one.file));
        (here, equipped)
    }

    /// Emoji by the names they are typed with on a server. The server's come first, if two share one.
    pub fn typed_emoji(&self, server: Option<ServerId>) -> Vec<Custom> {
        let (mut here, equipped) = self.customs(server, AssetKind::Emoji);
        here.extend(equipped);
        here
    }
}

#[cfg(test)]
mod tests {
    use super::{AssetKind, Custom, decode, encode};

    #[test]
    fn typed_names_become_emoji_and_back() {
        let one = |name: &str, n| Custom { kind: AssetKind::Emoji, name: name.into(), file: [n; 32] };
        let usable = [one("crow", 1), one("Wave", 2)];
        let sent = encode("at 10:30: hi :crow::wave: :none: :", &usable);
        assert_eq!(sent, format!("at 10:30: hi {}{} :none: :", usable[0], usable[1]));
        assert_eq!(decode(&sent, &usable, &[]), "at 10:30: hi :crow::Wave: :none: :");
        // One we can no longer type is kept whole.
        assert_eq!(decode(&sent, &usable[1..], &[]), format!("at 10:30: hi {}:Wave: :none: :", usable[0]));
        assert_eq!(encode("", &usable), "");
    }
}
