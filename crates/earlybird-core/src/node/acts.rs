//! What we do on servers and in conversations. The rules for each are in `ServerState::check`.

use anyhow::Result;

use super::Node;
use crate::{Action, AutoMod, EventId, Gathering, Key, RoleInfo, ServerId, SignedEvent};

impl Node {
    /// Plans something, or changes what `change` planned.
    pub fn schedule(&mut self, server: ServerId, change: Option<EventId>, gathering: Gathering) -> Result<SignedEvent> {
        self.append(server, Action::Schedule { change, gathering })
    }

    pub fn call_off(&mut self, server: ServerId, gathering: EventId) -> Result<SignedEvent> {
        self.append(server, Action::CallOff { gathering })
    }

    pub fn attend(&mut self, server: ServerId, gathering: EventId, going: bool) -> Result<SignedEvent> {
        self.append(server, Action::Attend { gathering, going })
    }

    pub fn set_automod(&mut self, server: ServerId, rules: AutoMod) -> Result<SignedEvent> {
        self.append(server, Action::SetAutoMod(rules))
    }

    pub fn create_channel(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::CreateChannel { name: name.to_owned() })
    }

    pub fn create_voice_channel(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::CreateVoiceChannel { name: name.to_owned() })
    }

    pub fn post(
        &mut self,
        server: ServerId,
        channel: EventId,
        text: &str,
        reply_to: Option<EventId>,
    ) -> Result<SignedEvent> {
        self.append(server, Action::Post { channel, text: text.to_owned(), reply_to })
    }

    /// Posts a message that answers any number of others.
    pub fn answer(
        &mut self,
        server: ServerId,
        channel: EventId,
        text: &str,
        replies: &[EventId],
    ) -> Result<SignedEvent> {
        match replies {
            [] => self.post(server, channel, text, None),
            [one] => self.post(server, channel, text, Some(*one)),
            many => self.append(server, Action::PostTo { channel, text: text.to_owned(), replies: many.to_vec() }),
        }
    }

    pub fn edit(&mut self, server: ServerId, target: EventId, text: &str) -> Result<SignedEvent> {
        self.append(server, Action::Edit { target, text: text.to_owned() })
    }

    pub fn delete(&mut self, server: ServerId, target: EventId) -> Result<SignedEvent> {
        self.append(server, Action::Delete { target })
    }

    /// Adds the reaction, or takes it back if it is already yours.
    pub fn toggle_reaction(&mut self, server: ServerId, target: EventId, emoji: &str) -> Result<SignedEvent> {
        let me = self.me();
        let on = !self
            .server(&server)
            .and_then(|s| s.message(&target))
            .is_some_and(|m| m.reactions.get(emoji).is_some_and(|who| who.contains(&me)));
        self.append(server, Action::React { target, emoji: emoji.to_owned(), on })
    }

    /// Keeps a message at hand for everyone in its channel, or no longer.
    pub fn pin(&mut self, server: ServerId, target: EventId, on: bool) -> Result<SignedEvent> {
        self.append(server, Action::Pin { target, on })
    }

    /// `why` is told to everyone, them included.
    pub fn remove_member(&mut self, server: ServerId, member: Key, ban: bool, why: &str) -> Result<SignedEvent> {
        let after_seq = self.servers.get(&server).map_or(0, |d| d.last_number(&member));
        let action = match why.trim() {
            "" => Action::Remove { member, after_seq, ban },
            why => Action::RemoveFor { member, after_seq, ban, why: why.to_owned() },
        };
        self.append(server, action)
    }

    pub fn set_owner(&mut self, server: ServerId, member: Key, owner: bool) -> Result<SignedEvent> {
        self.append(server, Action::SetOwner { member, owner })
    }

    /// Adds a role, or changes one.
    pub fn set_role(&mut self, server: ServerId, change: Option<EventId>, info: RoleInfo) -> Result<SignedEvent> {
        self.append(server, Action::SetRole { change, info })
    }

    pub fn remove_role(&mut self, server: ServerId, role: EventId) -> Result<SignedEvent> {
        self.append(server, Action::RemoveRole { role })
    }

    /// Gives someone a role for good, or until some time.
    pub fn give_role(
        &mut self,
        server: ServerId,
        role: EventId,
        member: Key,
        until: Option<u64>,
    ) -> Result<SignedEvent> {
        self.append(server, Action::GiveRole { role, member, on: true, until })
    }

    pub fn take_role(&mut self, server: ServerId, role: EventId, member: Key) -> Result<SignedEvent> {
        self.append(server, Action::GiveRole { role, member, on: false, until: None })
    }

    pub fn order_roles(&mut self, server: ServerId, order: Vec<EventId>) -> Result<SignedEvent> {
        self.append(server, Action::OrderRoles(order))
    }

    pub fn rename_channel(&mut self, server: ServerId, channel: EventId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::ChangeChannel { channel, name: Some(name.to_owned()) })
    }

    /// Removes a channel, and what was said in it.
    pub fn remove_channel(&mut self, server: ServerId, channel: EventId) -> Result<SignedEvent> {
        self.append(server, Action::ChangeChannel { channel, name: None })
    }

    /// Adds a channel that is open only while something planned goes on.
    pub fn open_for(&mut self, server: ServerId, gathering: EventId, name: &str, voice: bool) -> Result<SignedEvent> {
        self.append(server, Action::OpenFor { gathering, name: name.to_owned(), voice })
    }

    pub fn open_thread(&mut self, server: ServerId, message: EventId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::OpenThread { message, name: name.to_owned() })
    }

    pub fn set_about(&mut self, server: ServerId, about: &str, rules: &str) -> Result<SignedEvent> {
        self.append(server, Action::SetAbout { about: about.to_owned(), rules: rules.to_owned() })
    }

    pub fn rename_server(&mut self, server: ServerId, name: &str) -> Result<SignedEvent> {
        self.append(server, Action::RenameServer { name: name.to_owned() })
    }

    /// Chooses the view a server has. What the numbers stand for is up to the window.
    pub fn set_view(&mut self, server: ServerId, view: u8) -> Result<SignedEvent> {
        self.append(server, Action::SetView { view })
    }

    pub fn unban(&mut self, server: ServerId, member: Key) -> Result<SignedEvent> {
        self.append(server, Action::Unban { member })
    }

    pub fn set_admin(&mut self, server: ServerId, member: Key, admin: bool) -> Result<SignedEvent> {
        self.append(server, Action::SetAdmin { member, admin })
    }

    pub fn leave(&mut self, server: ServerId) -> Result<SignedEvent> {
        let event = self.append(server, Action::Leave)?;
        // An invite still kept, from joining as someone who already belonged, must not bring us back.
        self.clear_pending(server)?;
        Ok(event)
    }
}
