//! What the app asks of the network, and of this computer's copy.

mod calls;
mod files;
mod screens;

pub use files::Away;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use anyhow::{Context, Result, ensure};
use earlybird_core::{Backup, Bird, EventId, Key, Node, Pictures, ServerId, SignedEvent, Ticket};

use crate::files::{Board, Download};
use crate::{AudioQueues, Command, INVITE_LIFETIME_MS, InviteCode, Mailbox, Reach, Said, Shared, Update, hub, lock};

/// A running copy of Earlybird: local data plus its connections.
pub struct Client {
    shared: Arc<Shared>,
    reach: Reach,
    mailbox: Mailbox,
    network: Network,
}

/// The connections, on a thread of their own, and the queues to and from them.
struct Network {
    commands: async_channel::Sender<Command>,
    updates: async_channel::Receiver<Update>,
    heard: async_channel::Receiver<(Key, u32, Vec<u8>)>,
    said: async_channel::Sender<Said>,
    share_heard: async_channel::Receiver<(u32, Vec<u8>)>,
    share_said: async_channel::Sender<(u32, Vec<u8>)>,
    thread: Option<JoinHandle<()>>,
}

impl Network {
    fn start(shared: Arc<Shared>, reach: Reach, mailbox: Mailbox) -> Result<Self> {
        let (commands, command_queue) = async_channel::unbounded();
        let (update_queue, updates) = async_channel::unbounded();
        // Old audio is worthless, so these are short and drop what does not fit.
        let (heard_queue, heard) = async_channel::bounded(200);
        let (said, said_queue) = async_channel::bounded(50);
        let (share_heard_queue, share_heard) = async_channel::bounded(200);
        let (share_said, share_said_queue) = async_channel::bounded(50);
        let audio = AudioQueues {
            heard: heard_queue,
            said: said_queue,
            share_heard: share_heard_queue,
            share_said: share_said_queue,
        };
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("earlybird-net".into())
            .spawn(move || hub::run(shared, reach, mailbox, command_queue, update_queue, audio, ready))?;
        started.recv().context("the network stopped while starting")??;
        Ok(Self { commands, updates, heard, said, share_heard, share_said, thread: Some(thread) })
    }

    /// Leaves what is still to be left in the mailbox, says goodbye, and waits until every connection is closed. That takes
    /// 7 seconds at most.
    fn stop(&mut self) {
        let _ = self.commands.try_send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Client {
    pub fn start(dir: &Path, reach: Reach) -> Result<Self> {
        Self::start_with(dir, reach, Mailbox::usual(reach))
    }

    /// The same, with a mailbox of one's choice.
    pub fn start_with(dir: &Path, reach: Reach, mailbox: Mailbox) -> Result<Self> {
        let node = Node::open(dir)?;
        let downloads: Vec<Download> =
            node.downloads().and_then(|stored| postcard::from_bytes(&stored).ok()).unwrap_or_default();
        let kept = node.kept_files().and_then(|stored| postcard::from_bytes(&stored).ok()).unwrap_or_default();
        let shared = Arc::new(Shared {
            node: Mutex::new(node),
            online: Mutex::default(),
            address: Mutex::default(),
            voice: Mutex::default(),
            screen: Mutex::default(),
            status: Mutex::default(),
            files: Mutex::new(Board::open(downloads, kept)),
            files_dir: dir.join("files"),
            guests: Mutex::default(),
            mail: Mutex::default(),
        });
        let network = Network::start(shared.clone(), reach, mailbox.clone())?;
        Ok(Self { shared, reach, mailbox, network })
    }

    /// Becomes the person in `backup`, on a copy that has not been used yet. The network knows us by our key, so it
    /// starts again: `updates` and the audio queues have to be asked for anew.
    pub fn restore(&mut self, backup: &Backup) -> Result<()> {
        ensure!(
            self.node().is_unused(),
            "a backup can only be restored before you add a friend, or make or join a server"
        );
        self.network.stop();
        let restored = self.node().restore(backup);
        self.network = Network::start(self.shared.clone(), self.reach, self.mailbox.clone())?;
        restored
    }

    /// This copy's data. Let go of it quickly: syncing waits for it.
    pub fn node(&self) -> MutexGuard<'_, Node> {
        lock(&self.shared.node)
    }

    /// Fires when there is something new to show.
    pub fn updates(&self) -> async_channel::Receiver<Update> {
        self.network.updates.clone()
    }

    pub fn is_online(&self, key: &Key) -> bool {
        lock(&self.shared.online).contains(key)
    }

    /// Whether what this person lacks will go to the mailbox, as far as we know.
    pub fn has_mail_for(&self, who: &Key) -> bool {
        lock(&self.shared.mail).takes_for(who)
    }

    /// Whether something we said on a server is on its way to the mailbox, for people who are away.
    pub fn is_leaving(&self, server: &ServerId) -> bool {
        lock(&self.shared.mail).unleft.contains(server)
    }

    /// Whether there is a mailbox that we may use.
    pub fn has_mailbox(&self) -> bool {
        self.mailbox != Mailbox::None && lock(&self.shared.mail).standing != hub::Standing::Shut
    }

    /// Changes whether things are left in the mailbox for people who are away.
    pub fn set_leaves_mail(&self, on: bool) -> Result<()> {
        self.node().set_leaves_mail(on)?;
        self.send(Command::Letters);
        Ok(())
    }

    /// Notes that somebody looks at a channel now, and tells those whose messages are read by that. See
    /// `Node::note_read`.
    pub fn note_read(&self, server: ServerId, channel: EventId, before: u64) -> Result<()> {
        if self.node().note_read(server, channel, before)? {
            self.send(Command::Reads);
        }
        Ok(())
    }

    /// Changes whether small files that friends share are fetched without being asked for.
    pub fn set_fetches_files(&self, on: bool) -> Result<()> {
        self.node().set_fetches_files(on)?;
        self.send(Command::Look);
        Ok(())
    }

    /// Makes a change to a server or a conversation and sends it to whoever should have it.
    pub fn act(&self, server: ServerId, change: impl FnOnce(&mut Node) -> Result<SignedEvent>) -> Result<()> {
        let mut node = self.node();
        let event = change(&mut node)?;
        let talk = node.talk(&server).is_some();
        drop(node);
        self.send(if talk { Command::Letters } else { Command::Publish { server, events: vec![event] } });
        Ok(())
    }

    /// Starts a conversation or changes who is in one, and lets them know.
    pub fn arrange<T>(&self, change: impl FnOnce(&mut Node) -> Result<T>) -> Result<T> {
        let result = change(&mut self.node())?;
        self.send(Command::Letters);
        // To reach people we only talk with.
        self.send(Command::Resync);
        Ok(result)
    }

    pub fn set_display_name(&self, name: &str) -> Result<()> {
        let changes = self.node().set_display_name(name)?;
        self.tell_all(changes);
        Ok(())
    }

    /// Changes the pictures we go by. They must have been added to `node` first.
    pub fn set_my_pictures(&self, pictures: Pictures) -> Result<()> {
        let changes = self.node().set_my_pictures(pictures)?;
        self.tell_all(changes);
        Ok(())
    }

    /// Changes the bird we go by.
    pub fn set_my_bird(&self, bird: Bird) -> Result<()> {
        let changes = self.node().set_my_bird(bird)?;
        self.tell_all(changes);
        Ok(())
    }

    /// Lets everyone know how we look now.
    fn tell_all(&self, changes: Vec<(ServerId, SignedEvent)>) {
        for (server, event) in changes {
            self.send(Command::Publish { server, events: vec![event] });
        }
        self.send(Command::Looks);
    }

    /// Our friend code, such as Earlybird/@KJEvSVbhk, made if there is none yet. The answer comes once it can be used.
    /// With `fresh`, a new one takes its place.
    pub fn friend_code(&self, fresh: bool) -> async_channel::Receiver<Result<String>> {
        self.ask(|answer| Command::FriendCode { fresh, answer })
    }

    /// Asks someone to be our friend, by their code. The answer is who that is: theirs may take until we meet.
    pub fn ask_friend(&self, code: &str, words: &str) -> async_channel::Receiver<Result<Key>> {
        self.ask(|answer| Command::AskFriend { text: code.to_owned(), words: words.to_owned(), answer })
    }

    /// Changes how things stand with someone, and lets them know.
    pub fn befriend(&self, key: Key, change: impl FnOnce(&mut Node) -> Result<()>) -> Result<()> {
        change(&mut self.node())?;
        self.send(Command::Friend(key));
        Ok(())
    }

    pub fn create_server(&self, name: &str) -> Result<ServerId> {
        Ok(self.node().create_server(name)?.0)
    }

    /// Makes a short invite, such as Earlybird/KJEvSVbhk. The answer comes once it can be used.
    pub fn short_invite(&self, server: ServerId) -> async_channel::Receiver<Result<String>> {
        self.ask(|answer| Command::LeaveInvite { server, answer })
    }

    /// Finds out what an invite says, short or long.
    pub fn read_invite(&self, text: &str) -> async_channel::Receiver<Result<InviteCode>> {
        if Ticket::is_one(text) {
            return self.ask(|answer| Command::ReadInvite { text: text.to_owned(), answer });
        }
        let (answer, result) = async_channel::bounded(1);
        let _ = answer.try_send(InviteCode::parse(text));
        result
    }

    /// An invite with everything in it, which needs no address book.
    pub fn invite_code(&self, server: ServerId) -> Result<String> {
        let invite = self.node().invite(server, INVITE_LIFETIME_MS)?;
        let address = lock(&self.shared.address).clone().context("still starting, try again in a moment")?;
        InviteCode { invite, address }.encode()
    }

    /// Asks to join, and waits while the invite is looked up.
    pub fn join(&self, text: &str) -> Result<ServerId> {
        self.accept(self.read_invite(text).recv_blocking().context("the network has stopped")??)
    }

    /// Asks to join. It completes once whoever made the invite is reachable.
    pub fn accept(&self, code: InviteCode) -> Result<ServerId> {
        self.accept_or_look(code, false)
    }

    /// Fetches a server to look at, without joining it yet.
    pub fn look(&self, code: InviteCode) -> Result<ServerId> {
        self.accept_or_look(code, true)
    }

    /// Joins a server we have looked at.
    pub fn enter(&self, server: ServerId) -> Result<()> {
        let events = self.node().enter(server)?;
        self.send(Command::Publish { server, events });
        self.send(Command::Resync);
        Ok(())
    }

    fn accept_or_look(&self, code: InviteCode, only_look: bool) -> Result<ServerId> {
        let InviteCode { invite, address } = code;
        let server = invite.server;
        ensure!(address.id.as_bytes() == &invite.issuer, "the invite has been altered");
        {
            let mut node = self.node();
            ensure!(invite.issuer != node.me(), "that is your own invite");
            node.set_peer_hint(&invite.issuer, &postcard::to_stdvec(&address)?)?;
            node.join(invite)?;
            if only_look && !node.my_servers().contains(&server) {
                node.look(server)?;
            }
        }
        self.send(Command::Resync);
        Ok(server)
    }

    /// Sends a command whose answer takes a while.
    fn ask<T>(&self, command: impl FnOnce(async_channel::Sender<T>) -> Command) -> async_channel::Receiver<T> {
        let (answer, result) = async_channel::bounded(1);
        self.send(command(answer));
        result
    }

    fn send(&self, command: Command) {
        // Only fails once the network has stopped, and then there is no one to tell.
        let _ = self.network.commands.try_send(command);
    }
}
