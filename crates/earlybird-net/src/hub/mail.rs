//! Leaving things in the mailbox for people who are away, and collecting what was left for us.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use earlybird_core::{CheckedLoad, FileLoad, Key, Load, ParcelId, ParcelKey, ServerId, ShareId, Taken, now_ms};
use earlybird_mailbox::{Answer, Ask, MAX_IDS, MAX_PEOPLE, Waiting};
use tokio::sync::Notify;
use tokio::time::Instant;

use super::Hub;
use super::file_mail::LeftFile;
use crate::lock;
use crate::mail::Mail;

/// What is said within this time goes in one parcel.
pub(super) const TOGETHER: Duration = Duration::from_secs(3);
const COLLECT_EVERY: Duration = Duration::from_secs(5 * 60);
/// For those who may not leave anything: hardly anyone leaves something for them.
const COLLECT_SELDOM: Duration = Duration::from_secs(60 * 60);
/// Unless they have just met someone, who may be letting them in: then they look after so long, and so long after that.
const LET_IN: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(60), COLLECT_EVERY];
/// How often to look whether we met someone. That asks nobody.
const NEWS_EVERY: Duration = Duration::from_secs(5);
pub(super) const TRY_AGAIN: Duration = Duration::from_secs(5);
/// How long quitting waits for the mailbox.
const LAST: Duration = Duration::from_secs(5);
/// How long something from a person we do not know may wait for news of who they are.
const STRANGERS_MS: u64 = 3 * 24 * 60 * 60 * 1000;
/// So many parcels are listed at once.
const LISTED: usize = 500;

/// How things stand with the mailbox.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Standing {
    /// There is none, or we may not leave things there.
    #[default]
    Shut,
    /// We have not heard from it yet.
    Unheard,
    Open,
    /// It has no room.
    Full,
}

/// What the window wants to know of the mailbox.
#[derive(Default)]
pub(crate) struct MailBoard {
    pub standing: Standing,
    /// Who looks there, as far as we asked.
    pub looks: BTreeSet<Key>,
    /// Who does not, as far as we asked.
    pub never: BTreeSet<Key>,
    /// Servers where people who are away lack something of ours that is not in the mailbox yet.
    pub unleft: BTreeSet<ServerId>,
    /// How much of a share of ours has been left, while it is.
    pub leaving: BTreeMap<ShareId, f32>,
    /// Shares of ours that are not what they were, so that nobody can have all of it.
    pub unfit: BTreeSet<ShareId>,
    pub no_room_for_files: bool,
}

impl MailBoard {
    pub fn is_open(&self) -> bool {
        matches!(self.standing, Standing::Open | Standing::Full)
    }

    /// Whether a share of ours will go there for someone.
    pub fn takes_file_for(&self, id: &ShareId, who: &Key) -> bool {
        self.is_open() && !self.no_room_for_files && !self.unfit.contains(id) && self.looks.contains(who)
    }

    /// Whether what someone lacks can go there.
    pub fn takes_for(&self, who: &Key) -> bool {
        matches!(self.standing, Standing::Open | Standing::Unheard) && !self.never.contains(who)
    }
}

/// What the network keeps for it.
pub(super) struct Post {
    pub mail: Option<Mail>,
    /// There may be something to leave.
    wake: Notify,
    pub wake_files: Notify,
    /// Files that wait for us.
    pub files: Mutex<BTreeMap<ParcelId, LeftFile>>,
    /// Parcels with files that are damaged.
    pub spoiled: Mutex<BTreeSet<ParcelId>>,
    /// Held while it is asked things.
    round: tokio::sync::Mutex<Round>,
    stopping: AtomicBool,
}

#[derive(Default)]
struct Round {
    failures: u32,
    /// Parcels to leave alone, as we cannot make sense of them.
    odd: BTreeSet<ParcelId>,
    /// Who we have vouched for.
    vouched: BTreeSet<Key>,
    /// The last parcel of ours that we asked about.
    asked: ParcelId,
}

impl Post {
    pub fn new(mail: Option<Mail>) -> Self {
        Self {
            mail,
            wake: Notify::new(),
            wake_files: Notify::new(),
            files: Mutex::default(),
            spoiled: Mutex::default(),
            round: Default::default(),
            stopping: AtomicBool::new(false),
        }
    }
}

impl Hub {
    /// There may be something to leave, or someone to leave it for.
    pub(super) fn mind_mail(&self) {
        if self.post.mail.is_some() {
            self.post.wake.notify_one();
        }
    }

    /// Notes on which servers something of ours is still to be left.
    pub(super) fn count_unleft(&self) {
        if self.post.mail.is_none() {
            return;
        }
        let lacking = lock(&self.shared.node).lacking(now_ms());
        let online = lock(&self.shared.online).clone();
        let mut board = lock(&self.shared.mail);
        let away = lacking.iter().filter(|(who, _)| !online.contains(*who) && board.takes_for(who));
        let unleft = away.flat_map(|(_, lacks)| lacks.servers()).copied().collect();
        board.unleft = unleft;
    }

    pub(super) async fn mail_loop(self: Arc<Self>) {
        let Some(mail) = &self.post.mail else { return };
        lock(&self.shared.mail).standing = Standing::Unheard;
        let mut collect_at = Instant::now();
        let (mut known, mut looked) = (BTreeSet::new(), LET_IN.len());
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(collect_at) => {}
                () = self.post.wake.notified() => tokio::time::sleep(TOGETHER).await,
                () = self.meet_someone(&known) => {}
            }
            let mut round = self.post.round.lock().await;
            if self.post.stopping.load(Ordering::Relaxed) {
                return;
            }
            let due = Instant::now() >= collect_at || round.failures > 0;
            let result = async {
                if due {
                    self.collect(mail, &mut round).await?;
                }
                self.leave_mail(mail, &mut round, false).await
            };
            match result.await {
                Ok(()) => {
                    self.count_unleft();
                    self.wake_files();
                    round.failures = 0;
                    let people = lock(&self.shared.node).people();
                    let met = !people.is_subset(&known);
                    known = people;
                    if lock(&self.shared.mail).standing != Standing::Shut {
                        if due {
                            collect_at = Instant::now() + COLLECT_EVERY;
                        }
                    } else if due || met {
                        looked = if met { 0 } else { looked + 1 };
                        collect_at = Instant::now() + LET_IN.get(looked).copied().unwrap_or(COLLECT_SELDOM);
                    }
                }
                Err(error) => {
                    tracing::debug!("the mailbox: {error:#}");
                    collect_at = Instant::now() + (TRY_AGAIN * (1 << round.failures.min(6))).min(COLLECT_EVERY);
                    round.failures += 1;
                }
            }
            self.changed();
        }
    }

    /// Waits until we know someone who is not among `known`.
    async fn meet_someone(&self, known: &BTreeSet<Key>) {
        loop {
            tokio::time::sleep(NEWS_EVERY).await;
            if !lock(&self.shared.node).people().is_subset(known) {
                return;
            }
        }
    }

    /// Leaves what has not been left yet, before we go. Not only for those who are away: whoever is here may not have
    /// had the time to say that they have it.
    pub(super) async fn last_mail(&self) {
        let Some(mail) = &self.post.mail else { return };
        self.post.stopping.store(true, Ordering::Relaxed);
        let last = async {
            let mut round = self.post.round.lock().await;
            self.leave_mail(mail, &mut round, true).await
        };
        match tokio::time::timeout(LAST, last).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!("could not leave everything in the mailbox: {error:#}"),
            Err(_) => tracing::warn!("the mailbox took too long"),
        }
    }

    async fn collect(&self, mail: &Mail, round: &mut Round) -> Result<()> {
        loop {
            let Answer::Waiting { parcels, let_in } = mail.ask(&Ask::Waiting).await? else { bail!("an odd answer") };
            {
                let mut board = lock(&self.shared.mail);
                board.standing = if let_in { Standing::Open } else { Standing::Shut };
                // They may have the new version by now.
                board.never.clear();
            }
            let (listed, mut done, mut later, mut files) = (parcels.len(), Vec::new(), Vec::new(), Vec::new());
            for one in parcels {
                // On a full disk there is no room for it: it can wait there.
                if self.post.stopping.load(Ordering::Relaxed) || lock(&self.shared.node).is_full() {
                    break;
                }
                if round.odd.contains(&one.id) || lock(&self.post.spoiled).contains(&one.id) {
                    continue;
                }
                let known = lock(&self.post.files).get(&one.id).cloned();
                if let Some(file) = known {
                    files.push((one.id, file));
                    continue;
                }
                match self.open(mail, &one).await? {
                    Opened::File(key, load) if one.pieces as usize == load.pieces.len() => {
                        files.push((one.id, LeftFile { from: one.from, key, load, left_ms: one.left_ms }));
                    }
                    Opened::File(..) => done.push(one.id),
                    Opened::Load(load) if self.take_in(one.from, &load)? => done.push(one.id),
                    Opened::Load(load) => later.push((one, load)),
                    Opened::Gone => {}
                    Opened::Odd => {
                        round.odd.insert(one.id);
                    }
                    Opened::Rubbish => done.push(one.id),
                }
            }
            // Now that we may have heard who they are.
            let mut before = usize::MAX;
            while later.len() < before {
                before = later.len();
                let mut still = Vec::new();
                for (one, load) in later {
                    if self.take_in(one.from, &load)? {
                        done.push(one.id);
                    } else {
                        still.push((one, load));
                    }
                }
                later = still;
            }
            let old = |one: &Waiting| one.left_ms.saturating_add(STRANGERS_MS) < mail.now();
            done.extend(later.iter().filter(|(one, _)| old(one)).map(|(one, _)| one.id));
            // Their messages have been taken in by now.
            done.extend(self.sort_files(files, mail.now()));
            if !done.is_empty() {
                lock(&self.shared.node).settle_mail()?;
            }
            for ids in done.chunks(MAX_IDS) {
                mail.ask(&Ask::Collected { ids: ids.to_vec() }).await?;
            }
            if listed < LISTED || done.is_empty() {
                break;
            }
        }
        self.ask_after(mail, round).await
    }

    async fn open(&self, mail: &Mail, one: &Waiting) -> Result<Opened> {
        // Damaged, by whoever keeps it or on the way: it stays, so that whoever left it does not think that we have it.
        // From someone we do not know, it is not worth the room.
        let spoiled = || {
            let known = lock(&self.shared.node).contacts().contains(&one.from);
            if known { Opened::Odd } else { Opened::Rubbish }
        };
        let Ok(key) = ParcelKey::open(mail.secret(), &one.from, one.id, &one.key) else { return Ok(spoiled()) };
        let Answer::Contents(contents) = mail.ask(&Ask::Open { id: one.id }).await? else { return Ok(Opened::Gone) };
        Ok(match key.unlock(&contents) {
            Ok(Some(Load::File(load))) => Opened::File(key, load),
            Ok(Some(load)) => Opened::Load(load),
            // From a newer version. We may have that one before it lapses.
            Ok(None) => Opened::Odd,
            Err(_) => spoiled(),
        })
    }

    /// Takes in what someone left for us, and passes it on. Returns whether we are done with it: if not, we may yet hear
    /// who that is.
    fn take_in(&self, from: Key, load: &Load) -> Result<bool> {
        // The slow part, without holding on to the node.
        let load = CheckedLoad::new(load.clone(), self.me);
        let taken = lock(&self.shared.node).take_load(from, load)?;
        match taken {
            Taken::Unknown => return Ok(false),
            Taken::Known | Taken::Unwanted => return Ok(true),
            Taken::Letters => self.deliver(),
            Taken::Events(server, result) => {
                self.publish(server, &result.new, None);
                if !result.ours.is_empty() {
                    self.publish(server, &result.ours, None);
                }
                self.tend();
            }
        }
        self.changed();
        Ok(true)
    }

    /// Finds out who has collected what we left. Some of it at a time.
    async fn ask_after(&self, mail: &Mail, round: &mut Round) -> Result<()> {
        let ours = {
            let mut node = lock(&self.shared.node);
            node.tidy_mail(now_ms())?;
            node.waiting_parcels()
        };
        let (before, after): (Vec<_>, Vec<_>) = ours.into_iter().partition(|id| *id <= round.asked);
        let ids: Vec<ParcelId> = after.into_iter().chain(before).take(MAX_IDS).collect();
        self.ask_after_files(mail).await?;
        let Some(last) = ids.last().copied() else { return Ok(()) };
        let Answer::StillThere(left) = mail.ask(&Ask::StillThere { ids: ids.clone() }).await? else { return Ok(()) };
        round.asked = last;
        let mut node = lock(&self.shared.node);
        for id in &ids {
            let waiting = left.iter().find(|left| left.id == *id).map_or(&[][..], |left| &left.waiting);
            node.still_waits_for(id, waiting)?;
        }
        Ok(())
    }

    async fn ask_after_files(&self, mail: &Mail) -> Result<()> {
        let mut parcels = lock(&self.shared.node).file_parcels();
        parcels.retain(|(_, parcel)| parcel.whole);
        for some in parcels.chunks(MAX_IDS) {
            let ids = some.iter().map(|(_, parcel)| parcel.key.id).collect();
            let Answer::StillThere(left) = mail.ask(&Ask::StillThere { ids }).await? else { return Ok(()) };
            let mut node = lock(&self.shared.node);
            for (id, parcel) in some {
                let waiting = left.iter().find(|left| left.id == parcel.key.id).map_or(&[][..], |left| &left.waiting);
                node.file_still_waits_for(id, waiting)?;
            }
        }
        Ok(())
    }

    /// Leaves what people who are away lack. With `everyone`, also what those who are here may lack.
    async fn leave_mail(&self, mail: &Mail, round: &mut Round, everyone: bool) -> Result<()> {
        let mut lacking = {
            let mut node = lock(&self.shared.node);
            let now = now_ms();
            node.tidy_mail(now)?;
            node.lacking(now)
        };
        if !everyone {
            let online = lock(&self.shared.online);
            lacking.retain(|who, _| !online.contains(who));
        }
        if lock(&self.shared.mail).standing != Standing::Shut {
            self.vouch(mail, round).await?;
        }
        if !self.find_lookers(mail, lacking.keys()).await? {
            return Ok(());
        }
        {
            let board = lock(&self.shared.mail);
            lacking.retain(|who, _| board.looks.contains(who));
        }
        let leaving = lock(&self.shared.node).pack(lacking);
        for one in leaving {
            let (key, contents) = ParcelKey::lock(&one.load)?;
            // A key that is none cannot be locked for.
            let to = one.to.iter().filter_map(|who| Some((*who, key.for_one(mail.secret(), who).ok()?)));
            let to: Vec<_> = to.collect();
            if to.is_empty() {
                continue;
            }
            let standing = match mail.ask(&Ask::Leave { id: key.id, to, contents }).await? {
                Answer::Done => {
                    lock(&self.shared.node).was_left(key.id, one, now_ms())?;
                    Standing::Open
                }
                Answer::Full => Standing::Full,
                Answer::NotLetIn => Standing::Shut,
                other => bail!("the mailbox does not take it: {other:?}"),
            };
            lock(&self.shared.mail).standing = standing;
            if standing != Standing::Open {
                break;
            }
        }
        Ok(())
    }

    /// Finds out which of these people look in the mailbox. Returns whether we may leave things there.
    pub(super) async fn find_lookers(&self, mail: &Mail, people: impl IntoIterator<Item = &Key>) -> Result<bool> {
        let unsure: Vec<Key> = {
            let board = lock(&self.shared.mail);
            let known = |who: &&Key| board.looks.contains(*who) || board.never.contains(*who);
            people.into_iter().filter(|who| !known(who)).copied().collect()
        };
        for people in unsure.chunks(MAX_PEOPLE) {
            let answer = mail.ask(&Ask::Known { people: people.to_vec() }).await?;
            let mut board = lock(&self.shared.mail);
            match answer {
                Answer::Known(looks) => {
                    board.never.extend(people.iter().filter(|who| !looks.contains(who)));
                    board.looks.extend(looks);
                }
                Answer::NotLetIn => {
                    board.standing = Standing::Shut;
                    return Ok(false);
                }
                other => bail!("an odd answer: {other:?}"),
            }
        }
        Ok(true)
    }

    /// Lets the mailbox know who else may leave things: our friends, and those on our servers.
    async fn vouch(&self, mail: &Mail, round: &mut Round) -> Result<()> {
        let people = lock(&self.shared.node).people();
        let new: Vec<Key> = people.difference(&round.vouched).take(MAX_PEOPLE).copied().collect();
        if new.is_empty() {
            return Ok(());
        }
        if mail.ask(&Ask::Vouch { people: new.clone() }).await? == Answer::NotLetIn {
            lock(&self.shared.mail).standing = Standing::Shut;
            return Ok(());
        }
        round.vouched.extend(new);
        Ok(())
    }
}

enum Opened {
    Load(Load),
    File(ParcelKey, FileLoad),
    /// Someone else of ours took it, or it lapsed.
    Gone,
    /// To be left where it is.
    Odd,
    /// To be thrown away.
    Rubbish,
}
