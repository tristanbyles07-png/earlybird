//! How much a connection may have on its way at once, which decides how fast it sends.
//!
//! The usual way (CUBIC) is to send faster until packets are lost. On a line at home that is when the router's queue is
//! full, and until then everything else waits in it: the voice of a call, a game. On a poor wireless line packets are
//! lost for no reason, and it never gets up to speed. Here the time that packets take tells when they start to queue.
//! Then room is made until the queue is empty, and the odd packet that gets lost is no reason to slow down. If the queue
//! stays all the same, others are filling it, and for a while it stands up to them the usual way.

use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iroh::endpoint::{Controller, ControllerFactory, RttEstimator};

/// How long packets may queue before room is made.
const QUEUE: Duration = Duration::from_millis(20);
/// How long they still queue after room was made, for it to be the work of programs that fill it as far as they can.
/// Our own keep it shorter.
const FILLED: Duration = Duration::from_millis(40);
/// How many packets it takes to tell.
const ENOUGH: u32 = 8;
/// Room is made this often in any case, to see how long a trip takes without a queue.
const REFRESH: Duration = Duration::from_secs(10);
/// How long a queue that others fill is put up with before trying again. Twice as long each time, up to the second.
const PATIENCE: Duration = Duration::from_secs(10);
const MOST_PATIENCE: Duration = Duration::from_secs(300);
/// Bytes a second that may always be sent: a call.
const LEAST: f64 = 64_000.0;
/// Packets that may be on their way to begin with, and always.
const PACKETS: f64 = 10.0;
/// What is left of the window after too much was lost.
const LEFT: f64 = 0.7;
/// How steep the curve is that leads back up, as in CUBIC.
const STEEP: f64 = 0.4;

/// Gives each connection a pace of its own.
#[derive(Debug)]
pub(crate) struct Pacing;

impl ControllerFactory for Pacing {
    fn build(self: Arc<Self>, now: Instant, packet: u16) -> Box<dyn Controller> {
        Box::new(Pace::new(now, packet))
    }
}

#[derive(Clone, Debug)]
enum State {
    /// A queue is ours, and kept short.
    Open,
    /// Room was made when packets had queued for this long. Without that, the window would be `before`. `waited` once the
    /// queue was no shorter after a trip.
    MadeRoom { queue: Duration, before: f64, waited: bool },
    /// Others keep the queue filled.
    Crowded { until: Instant },
}

/// What the packets of about one trip tell.
#[derive(Clone, Debug)]
struct Round {
    /// Those sent before this do not count.
    since: Instant,
    /// The window then.
    window: f64,
    packets: u32,
    /// Those of them that got there while more was waiting to be sent.
    busy: u32,
    shortest: Duration,
    /// The most bytes on their way.
    used: f64,
}

impl Round {
    fn new(since: Instant, window: f64) -> Self {
        Self { since, window, packets: 0, busy: 0, shortest: Duration::MAX, used: 0.0 }
    }
}

/// The shortest trip there and back over the last while: one without a queue.
#[derive(Clone, Debug)]
struct Shortest {
    lately: Duration,
    before: Duration,
    since: Instant,
}

impl Shortest {
    /// It forgets after one to two of these, as the way there may change.
    const WHILE: Duration = Duration::from_secs(15);

    fn add(&mut self, trip: Duration, now: Instant) {
        if now.saturating_duration_since(self.since) > Self::WHILE {
            (self.before, self.lately, self.since) = (self.lately, trip, now);
        }
        self.lately = self.lately.min(trip);
    }

    fn get(&self) -> Duration {
        self.lately.min(self.before)
    }
}

/// The pace of one connection. Sizes are in bytes.
#[derive(Clone, Debug)]
pub(crate) struct Pace {
    /// The largest packet.
    packet: f64,
    /// What may be on its way.
    window: f64,
    /// The size it is on its way down to, while it is.
    goal: Option<f64>,
    /// Up to here it doubles with each trip.
    quick: f64,
    /// After that it follows a curve that is flat around this size, where it was too much, and gets there after `flat`
    /// seconds. `age` is how far along it is.
    peak: f64,
    flat: f64,
    age: f64,
    /// When it last became smaller.
    cut: Option<Instant>,
    state: State,
    patience: Duration,
    round: Round,
    shortest: Shortest,
    /// How long a trip took in the last round, and how much of that was spent queueing.
    trip: Duration,
    queue: Duration,
    answered: Instant,
    /// Packets sent and lost lately.
    sent: f64,
    lost: f64,
}

impl Pace {
    fn new(now: Instant, packet: u16) -> Self {
        let packet = f64::from(packet);
        let window = PACKETS * packet;
        Self {
            packet,
            window,
            goal: None,
            quick: f64::INFINITY,
            peak: 0.0,
            flat: 0.0,
            age: 0.0,
            cut: None,
            state: State::Open,
            patience: PATIENCE,
            round: Round::new(now, window),
            shortest: Shortest { lately: Duration::MAX, before: Duration::MAX, since: now },
            trip: Duration::ZERO,
            queue: Duration::ZERO,
            answered: now,
            sent: 0.0,
            lost: 0.0,
        }
    }

    fn least(&self) -> f64 {
        (LEAST * self.trip.as_secs_f64()).max(PACKETS * self.packet)
    }

    /// A packet got there. `idle` if nothing more was waiting to be sent.
    fn arrived(&mut self, now: Instant, sent: Instant, bytes: f64, idle: bool) {
        let trip = now.saturating_duration_since(sent);
        self.shortest.add(trip, now);
        if let Some(goal) = self.goal {
            // Half of what gets there is made up for, so that a call goes on meanwhile.
            self.window = (self.window - bytes / 2.0).max(goal).min(self.window);
            if self.window <= goal {
                self.goal = None;
                self.round = Round::new(now, self.window);
            }
            return;
        }
        if sent >= self.round.since {
            self.round.packets += 1;
            self.round.busy += u32::from(!idle);
            self.round.shortest = self.round.shortest.min(trip);
        }
        if idle || self.cut.is_some_and(|cut| sent <= cut) {
            return;
        }
        self.window += if self.window < self.quick {
            bytes.min(self.quick - self.window)
        } else {
            let past_flat = self.age + self.trip.as_secs_f64() - self.flat;
            let curve = self.peak + STEEP * past_flat.powi(3) * self.packet;
            // Each trip at most half as much again, and at least one packet more.
            (curve - self.window).min(self.window / 2.0).max(self.packet) * bytes / self.window
        };
    }

    /// Everything that got there at once is counted, and `under_way` is left.
    fn counted(&mut self, now: Instant, under_way: f64, idle: bool) {
        if !idle && self.window >= self.quick {
            self.age += now.saturating_duration_since(self.answered).min(self.trip).as_secs_f64();
        }
        self.answered = now;
        self.round.used = self.round.used.max(under_way);
        // While it doubles, waiting for a whole trip would take too long.
        let over = self.window < self.quick || now >= self.round.since + 2 * self.trip;
        if self.goal.is_none() && self.round.packets >= ENOUGH && over {
            self.judge(now);
        }
    }

    /// Whether packets queue, and what to do about it.
    fn judge(&mut self, now: Instant) {
        let round = std::mem::replace(&mut self.round, Round::new(now, self.window));
        self.trip = round.shortest;
        let measured = round.shortest.saturating_sub(self.shortest.get());
        self.queue = measured;
        let busy = round.busy * 2 > round.packets;
        match self.state {
            State::Crowded { until } => {
                if now >= until {
                    self.state = State::Open;
                }
            }
            State::MadeRoom { .. } if self.queue < QUEUE / 2 => {
                (self.state, self.patience) = (State::Open, PATIENCE);
            }
            State::MadeRoom { queue, before, .. } if self.queue < queue.mul_f64(0.75) => {
                // It got shorter, so it is ours, or part of it is.
                if busy {
                    self.make_room(now, &round, true);
                }
                self.state = State::MadeRoom { queue: measured, before, waited: false };
            }
            State::MadeRoom { queue, before, waited: false } => {
                self.state = State::MadeRoom { queue, before, waited: true };
            }
            State::MadeRoom { before, .. } => {
                // Making room only makes room for others.
                self.window = self.window.max(before);
                (self.quick, self.peak, self.flat, self.age) = (self.window, self.window, 0.0, 0.0);
                self.state = State::Open;
                if measured >= FILLED {
                    self.state = State::Crowded { until: now + self.patience };
                    self.patience = (self.patience * 2).min(MOST_PATIENCE);
                }
            }
            State::Open if !busy => {
                // Not from us, or not yet. No more than is used, so that we notice if it does come from us.
                let used = (round.used * 1.25).max(self.least());
                if self.queue >= QUEUE && used < self.window {
                    if self.quick.is_finite() {
                        self.quick = self.quick.max(self.window);
                    }
                    self.window = used;
                }
            }
            State::Open => {
                let due =
                    self.queue > QUEUE / 8 && self.cut.is_some_and(|cut| now.saturating_duration_since(cut) > REFRESH);
                if self.queue >= QUEUE || due {
                    // At the very start there is no doubt whose queue it is, and the window has shot past.
                    let start = self.quick.is_infinite();
                    let before = if start { round.window } else { self.window };
                    self.make_room(now, &round, start);
                    self.state = State::MadeRoom { queue: measured, before, waited: false };
                }
            }
        }
    }

    /// Lets the queue run empty, or shrinks to half at most unless `sure` that it is ours.
    fn make_room(&mut self, now: Instant, round: &Round, sure: bool) {
        // What the line takes in a second, and in a trip without a queue.
        let line = round.window / round.shortest.as_secs_f64();
        let full = line * self.shortest.get().as_secs_f64();
        let goal = if sure { 0.9 * full } else { (0.9 * full).max(self.window / 2.0) };
        self.shrink(now, goal, full, full + line * (QUEUE / 4).as_secs_f64());
    }

    fn shrink(&mut self, now: Instant, goal: f64, quick: f64, peak: f64) {
        self.goal = Some(goal.max(self.least()));
        (self.quick, self.peak, self.age) = (quick, peak, 0.0);
        self.flat = ((peak - quick) / self.packet / STEEP).max(0.0).cbrt();
        self.cut = Some(now);
        // What queued until now is no reason to shrink again.
        (self.sent, self.lost, self.queue) = (0.0, 0.0, Duration::ZERO);
    }

    /// Packets were lost, the last of them sent at `sent`.
    fn lost_some(&mut self, now: Instant, sent: Instant, all_of_them: bool, marked: bool) {
        let before = self.window;
        if all_of_them {
            // Nothing got there for a while. It starts anew.
            self.shrink(now, 0.0, LEFT * before, before);
            (self.window, self.goal, self.state) = (self.least().min(before), None, State::Open);
            self.round = Round::new(now, self.window);
            return;
        }
        // While room is made, nothing more is to be learned from it.
        if self.goal.is_some() || self.cut.is_some_and(|cut| sent <= cut) {
            return;
        }
        // One in fifty may get lost for no reason, give or take chance. With a queue there is a reason.
        let stray = self.sent / 50.0;
        let many = self.lost > stray + 3.0 * stray.sqrt() + 1.0;
        if many || marked || self.queue >= QUEUE {
            self.shrink(now, LEFT * before, LEFT * before, before);
        }
    }
}

impl Controller for Pace {
    fn on_packet_sent(&mut self, _: Instant, _: u16, _: u64) {
        self.sent += 1.0;
        if self.sent >= 1000.0 {
            (self.sent, self.lost) = (self.sent / 2.0, self.lost / 2.0);
        }
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, _: u64, app_limited: bool, _: &RttEstimator) {
        self.arrived(now, sent, bytes as f64, app_limited);
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, app_limited: bool, _: Option<u64>) {
        self.counted(now, in_flight as f64, app_limited);
    }

    fn on_packet_lost(&mut self, _: u16, _: u64, _: Instant) {
        self.lost += 1.0;
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, persistent: bool, ecn: bool, _: u64, _: u64) {
        self.lost_some(now, sent, persistent, ecn);
    }

    fn on_mtu_update(&mut self, packet: u16) {
        self.packet = f64::from(packet);
    }

    fn window(&self) -> u64 {
        self.window as u64
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        (PACKETS * self.packet) as u64
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    const PACKET: f64 = 1200.0;
    const STEP: Duration = Duration::from_micros(100);

    /// A line that everything goes along, as a router sends it.
    #[derive(Clone, Copy)]
    struct Line {
        /// Bytes a second.
        speed: f64,
        there_and_back: Duration,
        /// How long packets may queue. The rest are dropped.
        queue: Duration,
        /// One in this many is lost for no reason.
        stray: Option<u64>,
    }

    fn line(megabits: f64, there_and_back: u64, queue: u64) -> Line {
        let (there_and_back, queue) = (Duration::from_millis(there_and_back), Duration::from_millis(queue));
        Line { speed: megabits * 1e6 / 8.0, there_and_back, queue, stray: None }
    }

    enum Kind {
        Ours(Box<Pace>),
        /// What most other programs do: faster until something is lost, then half.
        Usual {
            window: f64,
            quick: f64,
            cut: Instant,
        },
    }

    struct Flow {
        kind: Kind,
        /// Bytes a second it has to send, or as much as gets through.
        wants: Option<f64>,
        /// Seconds after which it starts.
        from: f64,
        waiting: f64,
        /// May go out now, so that it does not send all of its window at once.
        allowed: f64,
        /// When each packet on its way was sent, and when the answer is back unless it is lost.
        under_way: VecDeque<(Instant, Option<Instant>)>,
        /// Bytes that got there and how long they queued at the router, once it has settled.
        done: f64,
        queued: Vec<f64>,
        /// The longest that something waited here for room in the window, in seconds.
        held: f64,
    }

    impl Flow {
        fn new(kind: Kind, wants: Option<f64>, from: f64) -> Self {
            let (under_way, queued) = (VecDeque::new(), Vec::new());
            Self { kind, wants, from, waiting: 0.0, allowed: 0.0, under_way, done: 0.0, queued, held: 0.0 }
        }

        fn window(&self) -> f64 {
            match &self.kind {
                Kind::Ours(pace) => pace.window,
                Kind::Usual { window, .. } => *window,
            }
        }

        /// Takes the answers that are back by now.
        fn answers(&mut self, now: Instant) {
            let mut any = false;
            let idle = self.wants.is_some() && self.waiting < PACKET;
            let last = self.under_way.iter().rposition(|(_, back)| back.is_some_and(|back| back <= now));
            let mut lost = None;
            for _ in 0..last.map_or(0, |last| last + 1) {
                let Some((sent, back)) = self.under_way.pop_front() else { break };
                match (&mut self.kind, back) {
                    (Kind::Ours(pace), Some(_)) => pace.arrived(now, sent, PACKET, idle),
                    (Kind::Ours(pace), None) => {
                        pace.lost += 1.0;
                        lost = Some(sent);
                    }
                    (Kind::Usual { window, quick, .. }, Some(_)) => {
                        *window += if window < quick { PACKET } else { PACKET * PACKET / *window };
                    }
                    (Kind::Usual { window, quick, cut }, None) if sent > *cut => {
                        (*window, *cut) = ((*window / 2.0).max(2.0 * PACKET), now);
                        *quick = *window;
                    }
                    (Kind::Usual { .. }, None) => {}
                }
                any = true;
            }
            if let (Kind::Ours(pace), true) = (&mut self.kind, any) {
                if let Some(sent) = lost {
                    pace.lost_some(now, sent, false, false);
                }
                pace.counted(now, self.under_way.len() as f64 * PACKET, idle);
            }
        }
    }

    /// Lets all of them send for some seconds, the first quarter of which does not count. The part of the line that each
    /// got, and how long packets queued at the router: for half of them, and for all but one in twenty.
    fn run(line: Line, flows: &mut [Flow], seconds: f64) -> (Vec<f64>, f64, f64) {
        let start = Instant::now();
        for flow in flows.iter_mut() {
            if let Kind::Usual { cut, .. } = &mut flow.kind {
                *cut = start;
            }
        }
        let (mut free, mut number, settled) = (start, 0u64, seconds / 4.0);
        let steps = (seconds / STEP.as_secs_f64()) as u32;
        for step in 0..steps {
            let now = start + STEP * step;
            let time = (now - start).as_secs_f64();
            for flow in flows.iter_mut().filter(|flow| time >= flow.from) {
                flow.answers(now);
                flow.waiting += flow.wants.map_or(PACKET * 100.0, |wants| wants * STEP.as_secs_f64());
                let rate = 1.25 * flow.window() / line.there_and_back.as_secs_f64();
                flow.allowed = (flow.allowed + rate * STEP.as_secs_f64()).min(10.0 * PACKET + rate * 0.001);
                while flow.waiting >= PACKET && flow.allowed >= PACKET {
                    if (flow.under_way.len() + 1) as f64 * PACKET > flow.window() {
                        break;
                    }
                    (flow.waiting, flow.allowed) = (flow.waiting - PACKET, flow.allowed - PACKET);
                    if let Kind::Ours(pace) = &mut flow.kind {
                        pace.on_packet_sent(now, 0, 0);
                    }
                    number += 1;
                    let queued = free.saturating_duration_since(now);
                    // Odd steps, so that it is not always the same one's packet.
                    let stray = line.stray.is_some_and(|one_in| number.wrapping_mul(2_654_435_761) % one_in == 0);
                    if queued > line.queue || stray {
                        flow.under_way.push_back((now, None));
                        continue;
                    }
                    free = free.max(now) + Duration::from_secs_f64(PACKET / line.speed);
                    flow.under_way.push_back((now, Some(free + line.there_and_back)));
                    if time > settled {
                        flow.done += PACKET;
                        flow.queued.push(queued.as_secs_f64());
                    }
                }
                if let Some(wants) = flow.wants
                    && time > settled
                {
                    flow.held = flow.held.max((flow.waiting - PACKET).max(0.0) / wants);
                }
            }
        }
        let parts = flows.iter().map(|flow| flow.done / (seconds - settled) / line.speed).collect();
        let mut queued: Vec<f64> = flows.iter().flat_map(|flow| flow.queued.iter().copied()).collect();
        queued.sort_by(f64::total_cmp);
        let at = |part: usize| queued.get(queued.len() * part / 100).map_or(0.0, |seconds| seconds * 1000.0);
        (parts, at(50), at(95))
    }

    fn ours(wants: Option<f64>, from: f64) -> Flow {
        Flow::new(Kind::Ours(Box::new(Pace::new(Instant::now(), PACKET as u16))), wants, from)
    }

    fn usual() -> Flow {
        Flow::new(Kind::Usual { window: 10.0 * PACKET, quick: f64::INFINITY, cut: Instant::now() }, None, 0.0)
    }

    #[test]
    fn a_file_fills_the_line_but_not_the_queue() {
        for line in [line(200.0, 16, 50), line(20.0, 30, 300), line(100.0, 140, 100), line(5.0, 40, 500)] {
            let (parts, half, most) = run(line, &mut [ours(None, 0.0)], 40.0);
            println!("{:.0} Mbit/s: {:.2} of it, queueing {half:.0} and {most:.0} ms", line.speed * 8e-6, parts[0]);
            assert!(parts[0] > 0.9, "used only {:.2} of the line", parts[0]);
            assert!(half < 15.0 && most < 35.0, "packets queue for {half:.0} and {most:.0} ms");
        }
    }

    #[test]
    fn stray_losses_do_not_slow_it_down() {
        let line = Line { stray: Some(100), ..line(50.0, 20, 100) };
        let (parts, ..) = run(line, &mut [ours(None, 0.0)], 30.0);
        assert!(parts[0] > 0.8, "used only {:.2} of the line", parts[0]);
    }

    #[test]
    fn it_holds_its_own_against_other_programs() {
        let (parts, ..) = run(line(20.0, 30, 200), &mut [ours(None, 0.0), usual()], 120.0);
        println!("{:.2} for us, {:.2} for the other", parts[0], parts[1]);
        assert!(parts[0] > 0.2, "got only {:.2} of the line", parts[0]);
        assert!(parts[1] > 0.2, "left only {:.2} of the line", parts[1]);
    }

    #[test]
    fn two_files_share_the_line() {
        let (parts, half, _) = run(line(50.0, 20, 200), &mut [ours(None, 0.0), ours(None, 5.0)], 80.0);
        println!("{:.2} and {:.2}, queueing {half:.0} ms", parts[0], parts[1]);
        assert!(parts.iter().all(|part| *part > 0.25), "{parts:?}");
        assert!(parts.iter().sum::<f64>() > 0.85, "{parts:?}");
        assert!(half < 20.0, "packets queue for {half:.0} ms");
    }

    #[test]
    fn a_file_does_not_hold_back_a_call_or_a_screen() {
        // To three friends: a file, a call, and a call with a screen of 4 Mbit/s.
        let mut flows = [ours(None, 0.0), ours(Some(40_000.0), 0.0), ours(Some(540_000.0), 0.0)];
        let (parts, _, most) = run(line(20.0, 30, 300), &mut flows, 60.0);
        assert!(flows[1].held < 0.03, "the call waited for {:.3} s", flows[1].held);
        assert!(flows[2].held < 0.1, "the screen waited for {:.3} s", flows[2].held);
        assert!(most < 40.0, "packets queue for {most:.0} ms");
        assert!(parts[0] > 0.6, "the file got only {:.2} of the line", parts[0]);
    }
}
