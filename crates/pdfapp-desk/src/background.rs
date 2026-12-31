//! Where slow work is done, away from the thread of the interface, and how what it finds comes
//! back.
//!
//! [`Background`] runs the work. An [`Outbox`] carries the answers of one desk to its inbox and
//! wakes the app, once however many they are.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

type Work = Box<dyn FnOnce() + Send>;

/// Each waits for a worker process: more of them would only wait in another place.
const THREADS: usize = 4;

/// Asking the system about a file takes no time, or minutes when its disk no longer answers, as
/// a network share can do. So it has threads of its own, few for each folder, and those that
/// have waited too long do not count: others take their place. The previews never wait for a dead
/// disk, and the files of another disk only for a few seconds, unless questions about it have
/// taken [`MOST_DISK_THREADS`], in dozens of its folders.
const DISK_THREADS: usize = 16;
const MOST_DISK_THREADS: usize = 128;
const PER_FOLDER: usize = 2;
const TOO_LONG: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });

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
    disk_arrived: Condvar,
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
    disk: Disk,
    timers: BinaryHeap<Reverse<Timer>>,
    timers_made: u64,
    has_threads: bool,
    is_closed: bool,
    /// The time, when it goes by hand.
    now: Duration,
}

/// What waits for the disk, by folder.
#[derive(Default)]
struct Disk {
    folders: HashMap<PathBuf, Folder>,
    /// Those with something waiting, in turn.
    turns: VecDeque<PathBuf>,
    threads: usize,
    idle: usize,
    /// Since when each piece of work is being done, by its number.
    busy: HashMap<u64, Duration>,
    works_done: u64,
    /// In a moment it will be seen whether more threads are needed.
    is_watched: bool,
}

#[derive(Default)]
struct Folder {
    waiting: VecDeque<Work>,
    running: usize,
}

impl Disk {
    fn add(&mut self, folder: PathBuf, work: Work) {
        let one = self.folders.entry(folder.clone()).or_default();
        if one.waiting.is_empty() {
            self.turns.push_back(folder);
        }
        one.waiting.push_back(work);
    }

    /// The place in `turns` of the next folder that can do something.
    fn turn(&self) -> Option<usize> {
        let is_free = |folder: &PathBuf| self.folders[folder].running < PER_FOLDER;
        self.turns.iter().position(is_free)
    }

    fn next(&mut self) -> Option<(PathBuf, Work)> {
        let folder = self.turns.remove(self.turn()?)?;
        let one = self.folders.get_mut(&folder)?;
        let work = one.waiting.pop_front()?;
        one.running += 1;
        if !one.waiting.is_empty() {
            self.turns.push_back(folder.clone());
        }
        Some((folder, work))
    }

    fn done(&mut self, folder: &Path) {
        if let Some(one) = self.folders.get_mut(folder) {
            one.running -= 1;
            if one.running == 0 && one.waiting.is_empty() {
                self.folders.remove(folder);
            }
        }
    }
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
            disk_arrived: Condvar::new(),
            timer_arrived: Condvar::new(),
            by_hand,
            start: Instant::now(),
        }))))
    }

    /// By hand: does the next piece of work, here. False when there is none.
    pub fn run_next(&self) -> bool {
        assert!(self.0.0.by_hand, "the threads do the work");
        let shared = &self.0.0;
        let mut queue = shared.lock();
        // What the disk is asked goes before what needs its answer.
        if let Some((folder, work)) = queue.disk.next() {
            drop(queue);
            work();
            shared.lock().disk.done(&folder);
            return true;
        }
        let work = queue.next();
        drop(queue);
        work.map(|work| work()).is_some()
    }

    /// By hand: how many pieces of work wait, without those for the disk.
    pub fn waiting(&self) -> usize {
        let queue = self.0.0.lock();
        queue.urgent.len() + queue.patient.len()
    }

    /// By hand: does one of those that wait, here, as when another thread is quicker. False when it is not
    /// there.
    pub fn run_at(&self, place: usize) -> bool {
        assert!(self.0.0.by_hand, "the threads do the work");
        let mut queue = self.0.0.lock();
        let work = match place.checked_sub(queue.urgent.len()) {
            None => queue.urgent.remove(place),
            Some(place) => queue.patient.remove(place),
        };
        drop(queue);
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
        self.0.0.run(urgency, Box::new(work));
    }

    /// Asks the disk about something in a folder, and does something else with the answer.
    pub(crate) fn look<T: Send + 'static>(
        &self,
        folder: PathBuf,
        look: impl FnOnce() -> T + Send + 'static,
        urgency: Urgency,
        then: impl FnOnce(T) + Send + 'static,
    ) {
        // Not the handle: it would keep the threads going.
        let shared = self.0.0.clone();
        self.run_on_disk(folder, move || {
            let found = look();
            shared.run(urgency, Box::new(move || then(found)));
        });
    }

    /// Work that waits for the disk, and mostly for what is in this folder.
    pub(crate) fn run_on_disk(&self, folder: PathBuf, work: impl FnOnce() + Send + 'static) {
        let shared = &self.0.0;
        let mut queue = shared.lock();
        queue.disk.add(folder, Box::new(work));
        shared.start_disk_thread(&mut queue);
        drop(queue);
        shared.disk_arrived.notify_one();
    }

    fn clock(&self) -> Clock {
        Clock(self.0.0.clone())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.work_arrived.notify_all();
        self.0.disk_arrived.notify_all();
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

    fn run(self: &Arc<Self>, urgency: Urgency, work: Work) {
        let mut queue = self.lock();
        self.start_threads(&mut queue);
        match urgency {
            Urgency::Urgent => queue.urgent.push_back(work),
            Urgency::Patient => queue.patient.push_back(work),
        }
        drop(queue);
        self.work_arrived.notify_one();
    }

    /// One more, when there is something to do and nobody free to do it.
    fn start_disk_thread(self: &Arc<Self>, queue: &mut Queue) {
        let disk = &mut queue.disk;
        let is_enough = disk.idle > 0 || disk.threads >= MOST_DISK_THREADS;
        if self.by_hand || is_enough || disk.turn().is_none() {
            return;
        }
        let now = self.start.elapsed();
        let is_stuck = |since: &&Duration| now.saturating_sub(**since) >= TOO_LONG;
        let stuck = disk.busy.values().filter(is_stuck).count();
        let shared = self.clone();
        if disk.threads - stuck < DISK_THREADS {
            disk.threads += 1;
            thread::spawn(move || shared.work_on_disk());
        } else if !disk.is_watched {
            disk.is_watched = true;
            self.after(queue, TOO_LONG, move || {
                let mut queue = shared.lock();
                queue.disk.is_watched = false;
                shared.start_disk_thread(&mut queue);
            });
        }
    }

    fn after(
        self: &Arc<Self>,
        queue: &mut Queue,
        time: Duration,
        work: impl FnOnce() + Send + 'static,
    ) {
        self.start_threads(queue);
        let now = if self.by_hand {
            queue.now
        } else {
            self.start.elapsed()
        };
        queue.timers_made += 1;
        queue.timers.push(Reverse(Timer {
            at: (now + time, queue.timers_made),
            work: Box::new(work),
        }));
        self.timer_arrived.notify_one();
    }

    fn work_on_disk(self: &Arc<Self>) {
        let mut queue = self.lock();
        loop {
            if let Some((folder, work)) = queue.disk.next() {
                // This one may take minutes.
                queue.disk.works_done += 1;
                let number = queue.disk.works_done;
                queue.disk.busy.insert(number, self.start.elapsed());
                self.start_disk_thread(&mut queue);
                drop(queue);
                work();
                queue = self.lock();
                queue.disk.busy.remove(&number);
                queue.disk.done(&folder);
            } else if queue.is_closed || queue.disk.threads > DISK_THREADS {
                // The disk has answered at last: there are more than needed.
                queue.disk.threads -= 1;
                return;
            } else {
                queue.disk.idle += 1;
                queue = wait(&self.disk_arrived, queue, None);
                queue.disk.idle -= 1;
            }
        }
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
        // They hold what holds them.
        let left = std::mem::take(&mut queue.timers);
        drop(queue);
        drop(left);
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
        self.0.after(&mut self.0.lock(), time, work);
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

    /// Wakes the app from another thread, also when this is the one of the interface: it could
    /// be in the middle of a command.
    pub fn wake_from_afar(self: &Arc<Self>) {
        let outbox = self.clone();
        self.clock.after(Duration::ZERO, move || outbox.wake());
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
    fn a_disk_that_does_not_answer_stops_only_what_is_on_it() {
        let background = Background::new();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Arc::new(Mutex::new(blocked));
        for _ in 0..50 {
            let blocked = blocked.clone();
            background.run_on_disk("/dead".into(), move || {
                let _ = blocked.lock().map(|blocked| blocked.recv());
            });
        }
        let (sender, done) = mpsc::channel();
        for number in 0..50 {
            let sender = sender.clone();
            background.look(
                format!("/alive {}", number % 5).into(),
                move || number,
                Urgency::Patient,
                move |found| sender.send(found).unwrap(),
            );
        }
        for _ in 0..50 {
            done.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        let threads = background.0.0.lock().disk.threads;
        assert!(threads <= DISK_THREADS, "{threads}");
        drop(release);
    }

    #[test]
    fn a_dead_disk_with_many_folders_does_not_stop_the_others() {
        let background = Background::new();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Arc::new(Mutex::new(blocked));
        for number in 0..40 {
            let blocked = blocked.clone();
            background.run_on_disk(format!("/dead/{}", number / 2).into(), move || {
                let _ = blocked.lock().map(|blocked| blocked.recv());
            });
        }
        let (sender, done) = mpsc::channel();
        background.run_on_disk("/alive".into(), move || sender.send(()).unwrap());
        done.recv_timeout(Duration::from_secs(20)).unwrap();
        let threads = || background.0.0.lock().disk.threads;
        assert!(threads() > DISK_THREADS && threads() <= MOST_DISK_THREADS);

        // Once it answers, those too many go.
        drop(release);
        let limit = Instant::now() + Duration::from_secs(20);
        while threads() > DISK_THREADS {
            assert!(Instant::now() < limit, "{}", threads());
            thread::yield_now();
        }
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
