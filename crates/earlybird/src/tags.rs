//! Naming someone in a message with `@`: from what is typed to what is sent and back, and the list to pick from.

use std::collections::HashMap;

use earlybird_core::{Key, Node, ServerId, Tag, short, tags_in};

/// More of them than this is no help.
const MOST: usize = 8;

/// Someone who can be named in a chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taggable {
    pub tag: Tag,
    pub name: String,
    /// What to type after the `@`: the name, and the start of the key for those who share one.
    pub typed: String,
}

/// Whoever can read this chat, besides us. In a conversation of two there is no `@everyone`: all of it is for the other.
pub fn people(node: &Node, server: &ServerId) -> Vec<Taggable> {
    let Some(state) = node.server(server) else { return Vec::new() };
    let talk = node.talk(server);
    let keys: Vec<Key> = match talk {
        Some(talk) => talk.people().iter().copied().collect(),
        None => state.members.keys().copied().collect(),
    };
    let others = keys.into_iter().filter(|key| *key != node.me()).map(|key| (key, state.name_of(&key))).collect();
    told_apart(others, talk.is_none_or(|talk| !talk.is_pair()))
}

fn told_apart(mut people: Vec<(Key, String)>, with_everyone: bool) -> Vec<Taggable> {
    people.sort_by_cached_key(|(key, name)| (name.to_lowercase(), *key));
    let everyone = Taggable { tag: Tag::Everyone, name: "everyone".into(), typed: "everyone".into() };
    let mut count = HashMap::from([(everyone.typed.clone(), 1)]);
    people.iter().for_each(|(_, name)| *count.entry(name.to_lowercase()).or_default() += 1);
    let people = people.into_iter().map(|(key, name)| {
        let shared = count[&name.to_lowercase()] > 1;
        let typed = if shared { format!("{name}#{}", &short(&key)[..4]) } else { name.clone() };
        Taggable { tag: Tag::Person(key), name, typed }
    });
    with_everyone.then_some(everyone).into_iter().chain(people).collect()
}

/// Whether a message names us, or everyone.
pub fn is_for(text: &str, me: &Key) -> bool {
    tags_in(text).any(|tag| tag == Tag::Everyone || tag == Tag::Person(*me))
}

fn in_a_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// What follows `start` in `text`, if it begins with that and the word ends there. Capitals do not matter.
fn after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    for wanted in start.chars() {
        if !rest.next()?.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    let rest = rest.as_str();
    (!rest.starts_with(in_a_word)).then_some(rest)
}

/// What someone types becomes what is sent: `@name` turns into a tag. Code is left as it is.
pub fn encode(text: &str, people: &[Taggable]) -> String {
    let parts: Vec<&str> = text.split("```").collect();
    let last = parts.len() - 1;
    // A fence that is not closed has no code after it.
    let words = |(n, part): (usize, &&str)| {
        if n % 2 == 1 && n < last { (*part).to_owned() } else { encode_words(part, people) }
    };
    parts.iter().enumerate().map(words).collect::<Vec<_>>().join("```")
}

fn encode_words(text: &str, people: &[Taggable]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        let (before, name) = (&rest[..at], &rest[at + 1..]);
        out.push_str(before);
        // As in an address.
        let found = if out.ends_with(in_a_word) {
            None
        } else {
            let fits = people.iter().filter_map(|one| Some((one, after(name, &one.typed)?)));
            // "Sam B", and not "Sam", where both would do.
            fits.min_by_key(|(_, rest)| rest.len())
        };
        match found {
            Some((one, after)) => {
                out.push_str(&one.tag.to_string());
                rest = after;
            }
            None => {
                out.push('@');
                rest = name;
            }
        }
    }
    out + rest
}

/// The other way around, for changing a message. Nothing for someone who cannot be named here any more.
pub fn decode(tag: &Tag, people: &[Taggable]) -> Option<String> {
    people.iter().find(|one| one.tag == *tag).map(|one| format!("@{}", one.typed))
}

/// The `@` that is being written at the caret: where it is, and what follows it so far.
pub fn being_typed(text: &str, caret: usize) -> Option<(usize, &str)> {
    let before = text.get(..caret)?;
    let at = before.rfind('@')?;
    let (start, name) = (&before[..at], &before[at + 1..]);
    let in_code = start.matches("```").count() % 2 == 1;
    (!start.ends_with(in_a_word) && !in_code && !name.contains('\n')).then_some((at, name))
}

/// Those that may be meant by the start of a name: first who is called that, then who has it further on.
pub fn fitting(people: &[Taggable], start: &str) -> Vec<Taggable> {
    let start = start.to_lowercase();
    let is_done = |one: &Taggable| start.strip_suffix(' ') == Some(&one.typed.to_lowercase());
    if start.starts_with(char::is_whitespace) || people.iter().any(is_done) {
        return Vec::new();
    }
    let (mut first, others): (Vec<_>, Vec<_>) =
        people.iter().partition(|one| one.typed.to_lowercase().starts_with(&start));
    let further = |one: &&Taggable| one.name.to_lowercase().split(' ').any(|word| word.starts_with(&start));
    first.extend(others.into_iter().filter(further));
    first.into_iter().take(MOST).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(n: u8, name: &str) -> (Key, String) {
        ([n; 32], name.to_owned())
    }

    fn some() -> Vec<Taggable> {
        told_apart(vec![person(1, "Sam"), person(2, "Sam B"), person(3, "Zoë"), person(4, "bo")], true)
    }

    #[test]
    fn typed_names_become_tags_and_back() {
        let (people, tag) = (some(), |n| Tag::Person([n; 32]).to_string());
        let sent = |text: &str| encode(text, &people);
        assert_eq!(sent("hi @sam b, @Sam: @ZOË's"), format!("hi {}, {}: {}'s", tag(2), tag(1), tag(3)));
        assert_eq!(sent("(@bo) @Everyone!"), format!("({}) <@everyone>!", tag(4)));
        for words in ["a@sam.com", "@sammy", "@sam_b", "@", "@ sam", "5 @ 3", "", "```\n@sam\n```", "@@", "@nobody"] {
            assert_eq!(sent(words), words);
        }
        assert_eq!(sent("``` @sam"), format!("``` {}", tag(1)), "a lone fence is no code");
        assert_eq!(sent("```a```@sam"), format!("```a```{}", tag(1)));
        assert_eq!(sent(&tag(1)), tag(1), "one that is there already stays");
        assert_eq!(decode(&Tag::Person([2; 32]), &people).as_deref(), Some("@Sam B"));
        assert_eq!(decode(&Tag::Everyone, &people).as_deref(), Some("@everyone"));
        assert_eq!(decode(&Tag::Person([9; 32]), &people), None);
    }

    #[test]
    fn those_with_one_name_are_told_apart() {
        let people = told_apart(vec![person(1, "Sam"), person(2, "sam"), person(3, "Everyone")], true);
        for one in &people[1..] {
            assert!(one.typed.starts_with(&format!("{}#", one.name)), "{}", one.typed);
            assert_eq!(encode(&format!("@{}", one.typed), &people), one.tag.to_string());
        }
        assert_eq!(encode("@sam", &people), "@sam", "it could be either");
        assert_eq!(encode("@everyone", &people), "<@everyone>");
        assert_eq!(told_apart(vec![person(1, "Sam")], false).len(), 1);
    }

    #[test]
    fn a_message_is_for_whoever_it_names() {
        let me = [1; 32];
        assert!(is_for("so <@everyone>", &me) && is_for(&Tag::Person(me).to_string(), &me));
        assert!(!is_for("@everyone", &me) && !is_for(&Tag::Person([2; 32]).to_string(), &me));
    }

    #[test]
    fn the_name_at_the_caret_is_found() {
        assert_eq!(being_typed("@", 1), Some((0, "")));
        assert_eq!(being_typed("hi @sa there", 6), Some((3, "sa")));
        assert_eq!(being_typed("hi @sam b", 9), Some((3, "sam b")));
        assert_eq!(being_typed("hi @sa", 2), None, "the caret is before it");
        for none in ["me@sam", "hi", "@sam\nso", "```\n@sam", ""] {
            assert_eq!(being_typed(none, none.len()), None, "{none}");
        }
    }

    #[test]
    fn a_few_letters_find_people() {
        let people = some();
        let found = |start: &str| fitting(&people, start).into_iter().map(|one| one.typed).collect::<Vec<_>>();
        assert_eq!(found(""), ["everyone", "bo", "Sam", "Sam B", "Zoë"]);
        assert_eq!(found("b"), ["bo", "Sam B"]);
        assert_eq!(found("SAM"), ["Sam", "Sam B"]);
        assert_eq!(found("sam b"), ["Sam B"]);
        for none in ["sam ", " ", "x", "bo is"] {
            assert_eq!(found(none), [""; 0], "{none}");
        }
        let many = told_apart((0..30).map(|n| person(n, &format!("P{n}"))).collect(), true);
        assert_eq!(fitting(&many, "").len(), MOST);
    }
}
