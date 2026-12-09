//! In-memory list of uploads and downloads.

use chrono::{DateTime, Local};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
    time::Instant,
};

/// Entry shown while comparing the folder with Drive.
pub const SCAN: &str = "Dosya İnceleme";
const HISTORY_LIMIT: usize = 5000;

#[derive(Clone)]
pub struct Transfer {
    pub file: String,
    pub download: bool,
    pub sent: u64,
    pub total: u64,
    pub bps: u64,
    pub error: Option<String>,
    pub time: DateTime<Local>,
    started: Option<Instant>,
}

impl Transfer {
    fn new(file: &str, download: bool) -> Self {
        Self {
            file: file.to_owned(),
            download,
            sent: 0,
            total: 0,
            bps: 0,
            error: None,
            time: Local::now(),
            started: None,
        }
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.
        } else {
            (self.sent as f32 / self.total as f32).clamp(0., 1.)
        }
    }
}

#[derive(Default)]
pub struct State {
    pub active: Vec<Transfer>,
    pub queued: Vec<Transfer>,
    /// Newest first.
    pub history: Vec<Transfer>,
    pub done: usize,
    pub errors: usize,
}

impl State {
    pub fn waiting(&self) -> usize {
        self.active.len() + self.queued.len()
    }

    /// Returns `false` if the file is already listed.
    fn queue(&mut self, file: &str, download: bool) -> bool {
        if self
            .active
            .iter()
            .chain(&self.queued)
            .any(|t| t.file == file)
        {
            return false;
        }
        self.queued.push(Transfer::new(file, download));
        true
    }

    fn start(&mut self, file: &str) -> bool {
        let Some(index) = self.queued.iter().position(|t| t.file == file) else {
            return false;
        };
        let mut transfer = self.queued.remove(index);
        transfer.started = Some(Instant::now());
        self.active.push(transfer);
        true
    }

    fn progress(&mut self, file: &str, sent: u64, total: u64) {
        if let Some(transfer) = self.active.iter_mut().find(|t| t.file == file) {
            let seconds = transfer
                .started
                .map_or(0., |started| started.elapsed().as_secs_f64());
            transfer.sent = sent;
            transfer.total = total;
            // Too early to measure speed.
            transfer.bps = if seconds > 0.2 {
                (sent as f64 / seconds) as u64
            } else {
                0
            };
        }
    }

    fn finish(&mut self, file: &str, error: Option<String>) {
        let Some(index) = self.active.iter().position(|t| t.file == file) else {
            return;
        };
        let mut transfer = self.active.remove(index);
        transfer.time = Local::now();
        match error {
            Some(_) => self.errors += 1,
            None => self.done += 1,
        }
        transfer.error = error;
        self.history.retain(|t| t.file != file);
        self.history.insert(0, transfer);
        self.history.truncate(HISTORY_LIMIT);
    }

    /// Removes an entry without counting it.
    fn remove(&mut self, file: &str) {
        self.active.retain(|t| t.file != file);
        self.queued.retain(|t| t.file != file);
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    active: Vec::new(),
    queued: Vec::new(),
    history: Vec::new(),
    done: 0,
    errors: 0,
});
static VERSION: AtomicU64 = AtomicU64::new(0);
static SIGNAL: std::sync::LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    std::sync::LazyLock::new(|| async_channel::bounded(1));

pub fn state() -> MutexGuard<'static, State> {
    STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Revision counter for redraws.
pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

pub fn changed() {
    VERSION.fetch_add(1, Ordering::Relaxed);
    let _ = SIGNAL.0.try_send(());
}

/// Change signal for the gallery; bursts collapse into one.
pub fn signals() -> async_channel::Receiver<()> {
    SIGNAL.1.clone()
}

fn edit<T>(change: impl FnOnce(&mut State) -> T) -> T {
    let result = change(&mut state());
    changed();
    result
}

pub fn queue(file: &str, download: bool) -> bool {
    edit(|state| state.queue(file, download))
}

pub fn start(file: &str) -> bool {
    edit(|state| state.start(file))
}

pub fn progress(file: &str, sent: u64, total: u64) {
    edit(|state| state.progress(file, sent, total));
}

pub fn finish(file: &str, error: Option<String>) {
    edit(|state| state.finish(file, error));
}

pub fn remove(file: &str) {
    edit(|state| state.remove(file));
}

pub fn is_queued(file: &str) -> bool {
    state().queued.iter().any(|t| t.file == file)
}

/// Drops pending transfers.
pub fn clear_queue() {
    edit(|state| state.queued.clear());
    crate::engine::save_pending();
}

pub fn clear_history() {
    edit(|state| state.history.clear());
}

pub fn paused() -> bool {
    crate::read_settings().is_some_and(|settings| settings["sync_paused"] == true)
}

pub fn toggle_pause() -> Result<(), String> {
    let result = crate::write_setting("sync_paused", (!paused()).into());
    changed();
    result
}

pub fn speed(bps: u64) -> String {
    match bps {
        0 => String::new(),
        _ if bps >= 1024 * 1024 => format!("{:.1} MB/s", bps as f64 / 1024. / 1024.),
        _ if bps >= 1024 => format!("{:.0} KB/s", bps as f64 / 1024.),
        _ => format!("{bps} B/s"),
    }
}

#[cfg(test)]
mod tests {
    use super::State;

    #[test]
    fn transfers_move_from_the_queue_to_the_history() {
        let mut state = State::default();
        assert!(state.queue("a.png", false));
        assert!(!state.queue("a.png", false), "one entry per file");
        assert!(state.queue("b.png", false));
        assert!(state.start("a.png"));
        assert_eq!((state.active.len(), state.waiting()), (1, 2));
        state.progress("a.png", 50, 100);
        assert_eq!(state.active[0].fraction(), 0.5);
        state.finish("a.png", None);
        state.start("b.png");
        state.finish("b.png", Some("offline".into()));
        assert_eq!((state.done, state.errors, state.waiting()), (1, 1, 0));
        assert_eq!(state.history[0].file, "b.png");
        assert!(state.queue("a.png", false), "a finished file can run again");
        state.remove("a.png");
        assert!(!state.start("a.png"));
    }
}
