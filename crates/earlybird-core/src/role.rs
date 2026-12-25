//! Roles: a name and a colour that admins give people, perhaps for a while, and what its people may do.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::state::valid_name;
use crate::{EventId, Key};

pub(crate) const MAX_ROLES: usize = 50;

/// What someone may do besides writing and talking. Admins may do all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// Add, rename and remove channels.
    Channels,
    /// Delete what others wrote.
    Messages,
    /// Remove, ban and let back in those without any rank or this power.
    People,
    /// Add and remove emoji, stickers and sounds.
    Extras,
    /// Change and call off what others planned.
    Events,
    /// Add, change and give roles, as long as they allow no more than whoever does it may do.
    Roles,
    /// Change the server's name and view, what it is about, its rules and its AutoMod.
    Rules,
}

impl Power {
    pub const ALL: [Self; 7] =
        [Self::Channels, Self::Messages, Self::People, Self::Extras, Self::Events, Self::Roles, Self::Rules];

    pub(crate) fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// What a role looks like and allows. This is what travels, so new fields need a new kind of event.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleInfo {
    pub name: String,
    /// Red, green and blue, as in 0xRRGGBB. Black stands for no colour.
    pub colour: u32,
    /// The colour it fades into, if it does.
    pub second: Option<u32>,
    pub(crate) powers: u32,
    /// Whether its people are listed apart from the others.
    pub apart: bool,
}

impl RoleInfo {
    /// One that allows nothing yet.
    pub fn new(name: &str, colour: u32) -> Self {
        Self { name: name.to_owned(), colour, ..Self::default() }
    }

    pub fn allows(&self, power: Power) -> bool {
        self.powers & power.bit() != 0
    }

    pub fn allow(&mut self, power: Power, on: bool) {
        if on {
            self.powers |= power.bit();
        } else {
            self.powers &= !power.bit();
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        valid_name(&self.name)?;
        ensure!(self.colour <= 0xFF_FFFF && self.second.is_none_or(|c| c <= 0xFF_FFFF), "that is not a colour");
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub id: EventId,
    pub info: RoleInfo,
    /// Who has been given it, and until when if not for good.
    pub given: BTreeMap<Key, Option<u64>>,
}

impl Role {
    pub fn is_held_by(&self, who: &Key, at_ms: u64) -> bool {
        self.given.get(who).is_some_and(|until| until.is_none_or(|until| at_ms < until))
    }
}
