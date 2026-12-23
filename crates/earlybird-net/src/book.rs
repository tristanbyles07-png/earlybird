//! The public address book, where short invites and friend codes lead to: the one iroh finds people with, run by its
//! makers at dns.iroh.link. It sees that somebody left something locked, and from which network, but not what or for
//! whom.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use earlybird_core::SecretKey;
use iroh::address_lookup::pkarr::{N0_DNS_PKARR_RELAY_PROD, PkarrRelayClient};
use iroh::address_lookup::{EndpointInfo, UserData};
use iroh::{Endpoint, EndpointAddr, PublicKey};

const TTL: u32 = 30;

pub(crate) enum Book {
    Public(PkarrRelayClient),
    /// For testing, without the internet: a folder on this computer.
    Folder(PathBuf),
}

impl Book {
    pub fn public(endpoint: &Endpoint) -> Result<Self> {
        let resolver = endpoint.dns_resolver()?.clone();
        Ok(Self::Public(PkarrRelayClient::new(
            N0_DNS_PKARR_RELAY_PROD.parse()?,
            endpoint.tls_config().clone(),
            resolver,
        )))
    }

    pub fn folder() -> Self {
        Self::Folder(std::env::temp_dir().join("earlybird-test-invites"))
    }

    /// Leaves a note under the public half of `secret`. Only its holder can change it. `address` says where we are, which
    /// the public book knows already.
    pub async fn leave(&self, secret: &SecretKey, note: &str, address: &EndpointAddr) -> Result<()> {
        match self {
            Self::Public(client) => {
                let note = UserData::try_from(note.to_owned()).map_err(|e| anyhow!("{e}"))?;
                let info = EndpointInfo::new(secret.public()).with_user_data(Some(note));
                let packet = info.to_pkarr_signed_packet(secret, TTL).map_err(|e| anyhow!("{e}"))?;
                client.publish(&packet).await.map_err(|e| anyhow!("the address book did not take it: {e}"))
            }
            Self::Folder(folder) => {
                std::fs::create_dir_all(folder)?;
                let left = postcard::to_stdvec(&(note, address))?;
                Ok(std::fs::write(folder.join(secret.public().to_string()), left)?)
            }
        }
    }

    /// Reads the note under this name if there is one, and where its writer is if the book cannot tell us that later.
    pub async fn read(&self, name: PublicKey) -> Result<Option<(String, Option<EndpointAddr>)>> {
        match self {
            Self::Public(client) => {
                let packet = match client.resolve(name).await {
                    Ok(packet) => packet,
                    // The book answered, without a note. iroh does not hand out the number it answered with.
                    Err(error) if format!("{error:#}").contains("resolving http request") => return Ok(None),
                    Err(error) => bail!("the address book cannot be reached, are you online? ({error:#})"),
                };
                let info = EndpointInfo::from_pkarr_signed_packet(&packet).map_err(|e| anyhow!("{e}"))?;
                Ok(info.user_data().map(|note| (note.to_string(), None)))
            }
            Self::Folder(folder) => {
                let Ok(left) = std::fs::read(folder.join(name.to_string())) else { return Ok(None) };
                let (note, address): (String, EndpointAddr) = postcard::from_bytes(&left)?;
                Ok(Some((note, Some(address))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use earlybird_core::{Invite, Ticket, TicketKind};
    use iroh::endpoint::presets;

    use super::*;

    /// Shows this computer's network address to dns.iroh.link, like any page one visits. Run with `-- --ignored`.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn the_public_book_keeps_a_short_invite() {
        // One that tells nobody it is here.
        let endpoint = Endpoint::builder(presets::Minimal).bind().await.unwrap();
        let book = Book::public(&endpoint).unwrap();
        let (someone, ticket) = (SecretKey::generate(), Ticket::new(TicketKind::Invite).unwrap());
        assert!(book.read(ticket.secret().public()).await.unwrap().is_none());
        let invite = Invite::new([7; 32], &someone, u64::MAX / 2, u64::MAX).unwrap();
        let address = EndpointAddr::new(someone.public());
        book.leave(ticket.secret(), &ticket.seal(&invite).unwrap(), &address).await.unwrap();
        let typed = Ticket::parse(TicketKind::Invite, &ticket.text()).unwrap();
        let (note, _) = book.read(typed.secret().public()).await.unwrap().unwrap();
        assert_eq!(typed.open(&note).unwrap(), invite);
        // Leaving it again, as happens every hour, is fine too.
        book.leave(ticket.secret(), &note, &address).await.unwrap();
        endpoint.close().await;
    }
}
