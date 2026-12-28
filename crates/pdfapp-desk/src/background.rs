//! Where slow work is done, away from the thread of the interface, and how what it finds comes
//! back.
//!
//! [`Background`] runs the work. An [`Outbox`] carries the answers of one desk to its inbox and
//! wakes the app, once however many they are.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

type Work = Box<dyn FnOnce() + Send>;

/// Each waits for a worker process: more of them would only wait in another place.
const THREADS: usize = 4;

/// The threads for slow work. All the windows of an app share one: a clone is the same.
///
/// A test makes one [by hand](Background::by_hand), where nothing happens until it says so.
#[derive(Clone)]
pub struct Background(Arc<Handle>);

/// When the last one goes, the threads finish what was asked and end.
struct Handle(Arc<Shared>);

struct Shared {
    queue: Mutex<Queue>,
    work_arrived: Condvar,
    timer_arrived: Condvar,
    by_hand: bool,
    start: Instant,
}

#[derive(Default)]
struct Queue {
    /// What a person is waiting for.
    urgent: VecDeque<Work>,
    /// What can be many, such as reading hundreds of files.
    patient: VecDeque<Work>,
    timers: BinaryHeap<Reverse<Timer>>,
    timers_made: u64,
    has_threads: bool,
    is_closed: bool,
    /// The time, when it goes by hand.
    now: Duration,
}

struct Timer {
    /// The second is the order in which they were made.
    at: (Duration, u64),
    work: Work,
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at
    }
}

impl Eq for Timer {}

impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.at.cmp(&other.at)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Urgency {
    Urgent,
    Patient,
}

impl Default for Background {
    fn default() -> Self {
        Self::new()
    }
}

impl Background {
    /// The threads start with the first work.
    pub fn new() -> Background {
        Self::make(false)
    }

    /// Without threads, for tests: work waits for [`run_next`](Self::run_next) and
    /// [`run_all`](Self::run_all), and time for [`advance`](Self::advance).
    pub fn by_hand() -> Background {
        Self::make(true)
    }

    fn make(by_hand: bool) -> Background {
        Background(Arc::new(Handle(Arc::new(Shared {
            queue: Mutex::default(),
            work_arrived: Condvar::new(),
            timer_arrived: Condvar::new(),
            by_hand,
            start: Instant::now(),
        }))))
    }

    /// By hand: does the next piece of work, here. False when there is none.
    pub fn run_next(&self) -> bool {
        assert!(self.0.0.by_hand, "the threads do the work");
        let work = self.0.0.lock().next();
        work.map(|work| work()).is_some()
    }

    /// By hand: does all the work, also what it asks for in turn.
    pub fn run_all(&self) {
        while self.run_next() {}
    }

    /// By hand: lets some time go by.
    pub fn advance(&self, time: Duration) {
        assert!(self.0.0.by_hand, "time goes by on its own");
        self.0.0.lock().now += time;
        loop {
            let mut queue = self.0.0.lock();
            let now = queue.now;
            let Some(timer) = queue.due(now) else { break };
            drop(queue);
            (timer.work)();
        }
    }

    pub(crate) fn run(&self, urgency: Urgency, work: impl FnOnce() + Send + 'static) {
        let shared = &self.0.0;
        let mut queue = shared.lock();
        shared.start_threads(&mut queue);
        match urgency {
            Urgency::Urgent => queue.urgent.push_back(Box::new(work)),
            Urgency::Patient => queue.patient.push_back(Box::new(work)),
        }
        drop(queue);
        shared.work_arrived.notify_one();
    }

    fn clock(&self) -> Clock {
        Clock(self.0.0.clone())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.work_arrived.notify_all();
        self.0.timer_arrived.notify_all();
    }
}

impl Queue {
    fn next(&mut self) -> Option<Work> {
        self.urgent.pop_front().or_else(|| self.patient.pop_front())
    }

    fn due(&mut self, now: Duration) -> Option<Timer> {
        let is_due = self.timers.peek().is_some_and(|timer| timer.0.at.0 <= now);
        if is_due {
            self.timers.pop().map(|timer| timer.0)
        } else {
            None
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn start_threads(self: &Arc<Self>, queue: &mut Queue) {
        if self.by_hand || queue.has_threads {
            return;
        }
        queue.has_threads = true;
        for _ in 0..THREADS {
            let shared = self.clone();
            thread::spawn(move || shared.work());
        }
        // Apart: when every other thread is waiting for something that never answers, time
        // must go by all the same.
        let shared = self.clone();
        thread::spawn(move || shared.tell_time());
    }

    fn work(&self) {
        let mut queue = self.lock();
        loop {
            if let Some(work) = queue.next() {
                drop(queue);
                work();
                queue = self.lock();
            } else if queue.is_closed {
                return;
            } else {
                queue = wait(&self.work_arrived, queue, None);
            }
        }
    }

    fn tell_time(&self) {
        let mut queue = self.lock();
        while !queue.is_closed {
            let now = self.start.elapsed();
            if let Some(timer) = queue.due(now) {
                drop(queue);
                (timer.work)();
                queue = self.lock();
            } else {
                let next = queue.timers.peek().map(|timer| timer.0.at.0 - now);
                queue = wait(&self.timer_arrived, queue, next);
            }
        }
    }
}

fn wait<'a>(
    arrived: &Condvar,
    queue: MutexGuard<'a, Queue>,
    limit: Option<Duration>,
) -> MutexGuard<'a, Queue> {
    match limit {
        Some(limit) => match arrived.wait_timeout(queue, limit) {
            Ok((queue, _)) => queue,
            Err(poisoned) => poisoned.into_inner().0,
        },
        None => arrived
            .wait(queue)
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    }
}

/// To do something later. It does not keep the threads going.
struct Clock(Arc<Shared>);

impl Clock {
    fn after(&self, time: Duration, work: impl FnOnce() + Send + 'static) {
        let mut queue = self.0.lock();
        self.0.start_threads(&mut queue);
        let now = if self.0.by_hand {
            queue.now
        } else {
            self.0.start.elapsed()
        };
        queue.timers_made += 1;
        let at = (now + time, queue.timers_made);
        queue.timers.push(Reverse(Timer {
            at,
            work: Box::new(work),
        }));
        drop(queue);
        self.0.timer_arrived.notify_one();
    }
}

/// What wakes the app: called from any thread, so it can only pass the word on, such as by
/// posting a message to the thread of the interface.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// A moment too short to be noticed, to tell many things at once.
pub(crate) const SOON: Duration = Duration::from_millis(30);

/// Takes what the background finds to one desk.
pub(crate) struct Outbox<M> {
    messages: mpsc::Sender<M>,
    clock: Clock,
    wake: Wake,
    /// The app has been woken and has not come yet.
    is_woken: AtomicBool,
    /// It will be woken in a moment.
    is_waiting: AtomicBool,
    has_messages: AtomicBool,
    is_closed: AtomicBool,
}

impl<M: Send + 'static> Outbox<M> {
    pub fn new(background: &Background, wake: Wake) -> (Arc<Outbox<M>>, mpsc::Receiver<M>) {
        let (messages, inbox) = mpsc::channel();
        let outbox = Outbox {
            messages,
            clock: background.clock(),
            wake,
            is_woken: AtomicBool::new(false),
            is_waiting: AtomicBool::new(false),
            has_messages: AtomicBool::new(false),
            is_closed: AtomicBool::new(false),
        };
        (Arc::new(outbox), inbox)
    }

    /// Sends something that a person is waiting for.
    pub fn send(&self, message: M) {
        if self.put(message) {
            self.wake();
        }
    }

    /// Sends something that may come hundreds of times in a moment: the app is woken once for
    /// many of them.
    pub fn send_soon(self: &Arc<Self>, message: M) {
        if self.put(message) && !self.is_waiting.swap(true, Ordering::SeqCst) {
            let outbox = self.clone();
            self.clock.after(SOON, move || {
                outbox.is_waiting.store(false, Ordering::SeqCst);
                if outbox.has_messages.load(Ordering::SeqCst) {
                    outbox.wake();
                }
            });
        }
    }

    pub fn send_after(self: &Arc<Self>, time: Duration, message: M) {
        let outbox = self.clone();
        self.clock.after(time, move || outbox.send(message));
    }

    fn put(&self, message: M) -> bool {
        let is_sent = !self.is_closed() && self.messages.send(message).is_ok();
        self.has_messages.store(true, Ordering::SeqCst);
        is_sent
    }

    pub fn wake(&self) {
        if !self.is_closed() && !self.is_woken.swap(true, Ordering::SeqCst) {
            (self.wake)();
        }
    }

    /// The app has come. To call before reading the messages: what is sent from now on wakes it
    /// again.
    pub fn has_come(&self) {
        self.is_woken.store(false, Ordering::SeqCst);
        self.has_messages.store(false, Ordering::SeqCst);
    }

    /// Nobody will read any more.
    pub fn close(&self) {
        self.is_closed.store(true, Ordering::SeqCst);
    }

    pub fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    fn counting() -> (Wake, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let wakes = count.clone();
        let wake = move || {
            wakes.fetch_add(1, Ordering::SeqCst);
        };
        (Arc::new(wake), count)
    }

    #[test]
    fn the_app_is_woken_once_until_it_comes() {
        let background = Background::by_hand();
        let (wake, wakes) = counting();
        let (outbox, inbox) = Outbox::new(&background, wake);
        outbox.send(1);
        outbox.send(2);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        outbox.has_come();
        assert_eq!(inbox.try_iter().collect::<Vec<_>>(), [1, 2]);
        outbox.send(3);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn what_can_wait_wakes_it_after_a_moment_and_only_if_not_read_yet() {
        let background = Background::by_hand();
        let (wake, wakes) = counting();
        let (outbox, inbox) = Outbox::new(&background, wake);
        (0..500).for_each(|n| outbox.send_soon(n));
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        background.advance(SOON);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);

        outbox.has_come();
        assert_eq!(inbox.try_iter().count(), 500);
        outbox.send_soon(1);
        outbox.has_come();
        assert_eq!(inbox.try_iter().count(), 1);
        background.advance(SOON);
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "it has been read already");

        outbox.close();
        outbox.send(1);
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "nobody is there");
    }

    #[test]
    fn what_a_person_waits_for_comes_first() {
        let background = Background::by_hand();
        let (sender, order) = mpsc::channel();
        for (name, urgency) in [("many", Urgency::Patient), ("one", Urgency::Urgent)] {
            let sender = sender.clone();
            background.run(urgency, move || sender.send(name).unwrap());
        }
        background.run_all();
        assert_eq!(order.try_iter().collect::<Vec<_>>(), ["one", "many"]);
    }

    #[test]
    fn work_asked_for_is_done_even_when_the_app_leaves() {
        let background = Background::new();
        let (sender, done) = mpsc::channel();
        for number in 0..100 {
            let sender = sender.clone();
            background.run(Urgency::Patient, move || sender.send(number).unwrap());
        }
        drop((background, sender));
        assert_eq!(done.iter().count(), 100);
    }

    #[test]
    fn time_goes_by_while_every_thread_is_busy() {
        let background = Background::new();
        let (sender, tick) = mpsc::channel();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Arc::new(Mutex::new(blocked));
        for _ in 0..THREADS {
            let blocked = blocked.clone();
            background.run(Urgency::Urgent, move || {
                let _ = blocked.lock().map(|blocked| blocked.recv());
            });
        }
        let clock = background.clock();
        clock.after(Duration::from_millis(1), move || sender.send(()).unwrap());
        tick.recv_timeout(Duration::from_secs(20)).unwrap();
        drop(release);
    }
}
