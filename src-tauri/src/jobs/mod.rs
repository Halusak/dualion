//! Background file operations with queues, pause/resume, conflict prompts
//! and throttled progress reporting.
//!
//! Every job runs on its own thread. Jobs without a queue start right away;
//! jobs sharing a queue id run one after another in queue order.

pub mod archive;
pub mod copy;
pub mod delete;
#[cfg(test)]
mod remote_tests;
#[cfg(test)]
mod tests;
pub mod plan;
mod rate;
pub mod undo;
pub mod vfs;

use crate::error::{AppError, AppResult, ErrorCode};
use crate::remote::Registry as RemoteRegistry;
use crate::location::Location;
use crate::util::now_ms;
use parking_lot::{Condvar, Mutex, MutexGuard};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where job events go (the Tauri app in production, a no-op in tests).
pub type EventSink = Arc<dyn Fn(&'static str, serde_json::Value) + Send + Sync>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum JobOp {
    Copy,
    Move,
    Delete,
    Pack,
    Extract,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    #[default]
    Ask,
    Overwrite,
    Skip,
    OverwriteOlder,
    Rename,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JobOptions {
    pub conflict: ConflictPolicy,
    pub verify: bool,
    pub preserve_times: bool,
    pub follow_links: bool,
    /// Wildcard mask ("*.jpg;*.png") restricting which files are copied.
    pub filter: Option<String>,
    pub to_trash: bool,
    /// Bytes per second, None = unlimited.
    pub speed_limit: Option<u64>,
    /// Compression level for packing (0–9).
    pub level: Option<u8>,
    /// Archive format for packing ("zip", "7z", "tar.gz" …); default from the name.
    pub format: Option<String>,
    /// Archive password (ZIP / 7z packing). Never sent back to the UI.
    #[serde(skip_serializing)]
    pub password: Option<String>,
    /// 7z: also encrypt file names.
    pub encrypt_names: bool,
}

impl Default for JobOptions {
    fn default() -> Self {
        Self {
            conflict: ConflictPolicy::Ask,
            verify: false,
            preserve_times: true,
            follow_links: false,
            filter: None,
            to_trash: true,
            speed_limit: None,
            level: None,
            format: None,
            password: None,
            encrypt_names: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRequest {
    pub op: JobOp,
    pub sources: Vec<Location>,
    /// Target directory (copy/move/extract) or archive file (pack).
    pub dest: Option<Location>,
    /// New name when a single item is copied/moved under a different name.
    pub new_name: Option<String>,
    #[serde(default)]
    pub options: JobOptions,
    pub queue: Option<u32>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum JobStatus {
    Queued,
    Scanning,
    Running,
    Paused,
    Waiting,
    Done,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, JobStatus::Done | JobStatus::Failed | JobStatus::Cancelled)
    }
    pub fn is_active(self) -> bool {
        !self.is_finished() && self != JobStatus::Queued
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileBrief {
    pub path: String,
    pub size: u64,
    pub mtime: i64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Prompt {
    #[serde(rename_all = "camelCase")]
    Conflict { source: FileBrief, target: FileBrief, suggested: String },
    #[serde(rename_all = "camelCase")]
    Error { error: AppError, can_retry: bool },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Answer {
    Overwrite { all: bool },
    Skip { all: bool },
    OverwriteOlder,
    Rename {
        name: Option<String>,
        #[serde(default)]
        all: bool,
    },
    Retry,
    Cancel,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshot {
    pub id: u64,
    pub op: JobOp,
    pub status: JobStatus,
    pub queue: Option<u32>,
    /// Moved into a busy queue while running: paused until the queue frees up.
    pub held: bool,
    pub first_source: String,
    pub source_count: usize,
    /// Folder the (first) source lives in.
    pub source_dir: String,
    /// Full paths of the sources (at most [`MAX_SOURCES`]).
    pub sources: Vec<String>,
    pub dest: String,
    pub to_trash: bool,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub total_files: u64,
    pub done_files: u64,
    pub current: String,
    /// Size of the file being transferred and how much of it is done.
    pub current_size: u64,
    pub current_done: u64,
    /// How many files are being transferred at once (parallel workers).
    pub parallel: usize,
    pub speed: f64,
    pub eta: Option<u64>,
    pub error: Option<AppError>,
    pub skipped: u64,
    pub errors: u64,
    pub prompt: Option<Prompt>,
    /// Counts the prompts the job has raised; lets the UI tell a new question
    /// from a snapshot that still carries the one just answered.
    pub prompt_seq: u64,
    pub created: i64,
    pub started: Option<i64>,
    pub finished: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobDone {
    pub id: u64,
    pub op: JobOp,
    pub status: JobStatus,
    /// Locations whose listings changed (source parents and destination).
    pub touched: Vec<Location>,
    /// How to reverse what the job did (empty when nothing can be undone).
    pub undo: Vec<undo::UndoAction>,
}

/// One file being transferred. Parallel copy workers each have their own
/// slot, so per-file progress stays right while several files move at once.
#[derive(Clone, Default)]
struct Active {
    path: String,
    size: u64,
    done: u64,
    /// Transfers are numbered; the oldest running one is the one shown.
    seq: u64,
    /// Still running: finished slots stay until the worker takes a new file,
    /// so the progress window keeps showing the last file instead of blinking.
    busy: bool,
}

struct Progress {
    status: JobStatus,
    /// What to go back to after a pause. Shared, because several transfer
    /// workers stop at the same pause.
    paused_from: JobStatus,
    total_bytes: u64,
    done_bytes: u64,
    total_files: u64,
    done_files: u64,
    /// Files in flight, by worker slot.
    active: Vec<Option<Active>>,
    seq: u64,
    error: Option<AppError>,
    skipped: u64,
    errors: u64,
    prompt: Option<Prompt>,
    prompt_seq: u64,
    started: Option<i64>,
    finished: Option<i64>,
    speed: f64,
    rate: rate::Rate,
}

#[derive(Default)]
struct CtlState {
    paused: bool,
    answer: Option<Answer>,
}

/// How many source paths a snapshot lists.
pub const MAX_SOURCES: usize = 200;

std::thread_local! {
    /// Progress slot of the running thread: parallel copy workers report
    /// their own file, everything else uses slot 0.
    static SLOT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Called once by a transfer worker when it starts.
pub fn set_slot(i: usize) {
    SLOT.with(|s| s.set(i));
}

fn slot() -> usize {
    SLOT.with(|s| s.get())
}

/// The file this thread was working on is done with (kept on screen until the
/// thread picks up the next one).
fn finish_slot(p: &mut Progress) {
    if let Some(Some(a)) = p.active.get_mut(slot()) {
        a.busy = false;
        a.done = a.size;
    }
}

pub struct Job {
    pub id: u64,
    pub req: JobRequest,
    created: i64,
    /// Current queue (starts as `req.queue`, the user may move the job later).
    queue: Mutex<Option<u32>>,
    held: AtomicBool,
    cancel: AtomicBool,
    paused_flag: AtomicBool,
    ctl: Mutex<CtlState>,
    cv: Condvar,
    progress: Mutex<Progress>,
    labels: vfs::Labels,
    journal: Mutex<Vec<undo::UndoAction>>,
}

impl Job {
    fn status(&self) -> JobStatus {
        self.progress.lock().status
    }

    fn queue(&self) -> Option<u32> {
        *self.queue.lock()
    }

    fn is_held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    /// Running and occupying its queue (a held job waits for the queue instead).
    fn occupies_queue(&self) -> bool {
        self.status().is_active() && !self.is_held()
    }

    fn set_hold(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
        self.paused_flag.store(held, Ordering::Relaxed);
        self.ctl.lock().paused = held;
        self.cv.notify_all();
    }

    fn snapshot(&self) -> JobSnapshot {
        let mut p = self.progress.lock();
        let now = Instant::now();
        let mut eta = None;
        if p.status == JobStatus::Running {
            let a = rate::Amounts { done_bytes: p.done_bytes, total_bytes: p.total_bytes, done_files: p.done_files, total_files: p.total_files };
            (p.speed, eta) = p.rate.update(now, a);
        } else if p.status == JobStatus::Waiting || p.status == JobStatus::Paused {
            p.rate.stop(now);
        } else {
            p.speed = 0.0;
            p.rate.reset();
        }
        // The oldest file still being transferred, or the last one there was.
        let shown = p
            .active
            .iter()
            .flatten()
            .filter(|a| a.busy)
            .min_by_key(|a| a.seq)
            .or_else(|| p.active.iter().flatten().max_by_key(|a| a.seq))
            .cloned();
        let shown = shown.as_ref();
        JobSnapshot {
            id: self.id,
            op: self.req.op,
            status: p.status,
            queue: self.queue(),
            held: self.is_held(),
            first_source: self.labels.first.clone(),
            source_count: self.labels.count,
            source_dir: self.labels.source_dir.clone(),
            sources: self.labels.sources.clone(),
            dest: self.labels.dest.clone(),
            to_trash: self.req.options.to_trash,
            total_bytes: p.total_bytes,
            done_bytes: p.done_bytes,
            total_files: p.total_files,
            done_files: p.done_files,
            current: shown.map(|a| a.path.clone()).unwrap_or_default(),
            current_size: shown.map(|a| a.size).unwrap_or(0),
            current_done: shown.map(|a| a.done.min(a.size)).unwrap_or(0),
            parallel: p.active.iter().flatten().filter(|a| a.busy).count(),
            speed: p.speed,
            eta,
            error: p.error.clone(),
            skipped: p.skipped,
            errors: p.errors,
            prompt: p.prompt.clone(),
            prompt_seq: p.prompt_seq,
            created: self.created,
            started: p.started,
            finished: p.finished,
        }
    }
}

pub enum ErrorChoice {
    Retry,
    Skip,
}

pub enum ConflictChoice {
    Overwrite,
    Skip,
    RenameTo(String),
}

/// Handle given to the operation code while a job runs.
pub struct JobCtx<'a> {
    pub job: &'a Arc<Job>,
    pub mgr: &'a Arc<JobManager>,
    skip_all_errors: AtomicBool,
    conflict: Mutex<ConflictPolicy>,
    throttle: Mutex<(Instant, u64)>,
    /// One question at a time: parallel transfer workers take turns.
    asking: Mutex<()>,
}

impl<'a> JobCtx<'a> {
    fn new(job: &'a Arc<Job>, mgr: &'a Arc<JobManager>) -> Self {
        Self {
            job,
            mgr,
            skip_all_errors: AtomicBool::new(false),
            conflict: Mutex::new(job.req.options.conflict),
            throttle: Mutex::new((Instant::now(), 0)),
            asking: Mutex::new(()),
        }
    }

    pub fn req(&self) -> &JobRequest {
        &self.job.req
    }

    /// Notes a change for undo.
    pub fn record(&self, a: undo::UndoAction) {
        self.job.journal.lock().push(a);
    }

    pub fn ftp(&self) -> &RemoteRegistry {
        &self.mgr.ftp
    }

    fn touch(&self) {
        self.mgr.dirty.store(true, Ordering::Relaxed);
    }

    /// Cancellation / pause point. Cheap when nothing is pending.
    pub fn checkpoint(&self) -> AppResult<()> {
        if self.job.cancel.load(Ordering::Relaxed) {
            return Err(AppError::cancelled());
        }
        if self.job.paused_flag.load(Ordering::Relaxed) {
            {
                let mut p = self.job.progress.lock();
                if p.status != JobStatus::Paused {
                    p.paused_from = p.status;
                    p.status = JobStatus::Paused;
                }
            }
            self.touch();
            let mut ctl = self.job.ctl.lock();
            while ctl.paused && !self.job.cancel.load(Ordering::Relaxed) {
                self.job.cv.wait(&mut ctl);
            }
            drop(ctl);
            {
                let mut p = self.job.progress.lock();
                if p.status == JobStatus::Paused {
                    p.status = p.paused_from;
                }
            }
            self.touch();
            if self.job.cancel.load(Ordering::Relaxed) {
                return Err(AppError::cancelled());
            }
        }
        Ok(())
    }

    pub fn set_status(&self, s: JobStatus) {
        self.job.progress.lock().status = s;
        self.touch();
    }

    pub fn set_totals(&self, bytes: u64, files: u64) {
        let mut p = self.job.progress.lock();
        p.total_bytes = bytes;
        p.total_files = files;
        drop(p);
        self.touch();
    }

    pub fn add_totals(&self, bytes: u64, files: u64) {
        let mut p = self.job.progress.lock();
        p.total_bytes += bytes;
        p.total_files += files;
        drop(p);
        self.touch();
    }

    pub fn add_bytes(&self, n: u64) {
        {
            let mut p = self.job.progress.lock();
            p.done_bytes += n;
            let slot = slot();
            if let Some(Some(a)) = p.active.get_mut(slot) {
                a.done += n;
            }
        }
        self.touch();
        if let Some(limit) = self.job.req.options.speed_limit.filter(|l| *l > 0) {
            self.throttle(n, limit);
        }
    }

    pub fn sub_bytes(&self, n: u64) {
        let mut p = self.job.progress.lock();
        p.done_bytes = p.done_bytes.saturating_sub(n);
        let slot = slot();
        if let Some(Some(a)) = p.active.get_mut(slot) {
            a.done = a.done.saturating_sub(n);
        }
    }

    /// Bytes counted so far for the file this thread is transferring.
    pub fn file_bytes(&self) -> u64 {
        let p = self.job.progress.lock();
        p.active.get(slot()).and_then(|a| a.as_ref()).map(|a| a.done).unwrap_or(0)
    }

    fn throttle(&self, n: u64, limit: u64) {
        let mut t = self.throttle.lock();
        t.1 += n;
        let window = Duration::from_millis(250);
        let allowed = limit / 4;
        if t.1 >= allowed {
            let elapsed = t.0.elapsed();
            if elapsed < window {
                std::thread::sleep(window - elapsed);
            }
            *t = (Instant::now(), 0);
        } else if t.0.elapsed() >= window {
            *t = (Instant::now(), 0);
        }
    }

    pub fn file_done(&self) {
        {
            let mut p = self.job.progress.lock();
            p.done_files += 1;
            finish_slot(&mut p);
        }
        self.touch();
    }

    /// A skipped file still counts towards overall progress.
    pub fn skip(&self, bytes: u64) {
        let mut p = self.job.progress.lock();
        p.done_bytes += bytes;
        p.done_files += 1;
        p.skipped += 1;
        finish_slot(&mut p);
        drop(p);
        self.touch();
    }

    pub fn set_current(&self, s: &str) {
        self.begin_file(s, 0);
    }

    /// Starts the transfer of one file (`size` bytes; 0 = no per-file progress).
    pub fn begin_file(&self, s: &str, size: u64) {
        let slot = slot();
        let mut p = self.job.progress.lock();
        p.seq += 1;
        let seq = p.seq;
        if p.active.len() <= slot {
            p.active.resize(slot + 1, None);
        }
        p.active[slot] = Some(Active { path: s.to_string(), size, done: 0, seq, busy: true });
        drop(p);
        self.touch();
    }

    /// Blocks the worker until the user answers the prompt (or cancels the job).
    /// The caller holds `asking` until it has stored an "apply to all" answer,
    /// so that workers waiting for their turn see it instead of asking again.
    fn ask(&self, _turn: &MutexGuard<()>, prompt: Prompt) -> AppResult<Answer> {
        if self.job.cancel.load(Ordering::Relaxed) {
            return Err(AppError::cancelled());
        }
        {
            let mut p = self.job.progress.lock();
            p.prompt = Some(prompt);
            p.prompt_seq += 1;
            p.status = JobStatus::Waiting;
        }
        self.touch();
        (self.mgr.emit)("job-prompt", serde_json::json!(self.job.id));
        let mut ctl = self.job.ctl.lock();
        ctl.answer = None;
        let answer = loop {
            if self.job.cancel.load(Ordering::Relaxed) {
                break Answer::Cancel;
            }
            if let Some(a) = ctl.answer.take() {
                break a;
            }
            self.job.cv.wait(&mut ctl);
        };
        drop(ctl);
        {
            let mut p = self.job.progress.lock();
            p.prompt = None;
            p.status = JobStatus::Running;
        }
        self.touch();
        if matches!(answer, Answer::Cancel) {
            self.job.cancel.store(true, Ordering::Relaxed);
            return Err(AppError::cancelled());
        }
        Ok(answer)
    }

    /// Asks what to do about a failed item: retry, skip (once / always) or cancel.
    pub fn handle_error(&self, err: AppError) -> AppResult<ErrorChoice> {
        if err.is_cancelled() {
            return Err(err);
        }
        self.job.progress.lock().errors += 1;
        if self.skip_all_errors.load(Ordering::Relaxed) {
            return Ok(ErrorChoice::Skip);
        }
        let can_retry = err.code != ErrorCode::IntoItself;
        let turn = self.asking.lock();
        // "Skip all" may have been the answer while this worker waited.
        if self.skip_all_errors.load(Ordering::Relaxed) {
            return Ok(ErrorChoice::Skip);
        }
        match self.ask(&turn, Prompt::Error { error: err, can_retry })? {
            Answer::Retry => {
                self.job.progress.lock().errors -= 1;
                Ok(ErrorChoice::Retry)
            }
            Answer::Skip { all } => {
                if all {
                    self.skip_all_errors.store(true, Ordering::Relaxed);
                }
                Ok(ErrorChoice::Skip)
            }
            _ => Err(AppError::cancelled()),
        }
    }

    /// Decides what to do when the target already exists.
    pub fn resolve_conflict(
        &self,
        source: FileBrief,
        target: FileBrief,
        suggested: impl FnOnce() -> String,
    ) -> AppResult<ConflictChoice> {
        let mut policy = *self.conflict.lock();
        // Read again once it is our turn: "apply to all" may have been the
        // answer to the question before.
        let turn = (policy == ConflictPolicy::Ask).then(|| self.asking.lock());
        if turn.is_some() {
            policy = *self.conflict.lock();
        }
        let older = |s: &FileBrief, t: &FileBrief| s.mtime > t.mtime;
        match policy {
            ConflictPolicy::Overwrite => return Ok(ConflictChoice::Overwrite),
            ConflictPolicy::Skip => return Ok(ConflictChoice::Skip),
            ConflictPolicy::OverwriteOlder => {
                return Ok(if older(&source, &target) { ConflictChoice::Overwrite } else { ConflictChoice::Skip });
            }
            ConflictPolicy::Rename => return Ok(ConflictChoice::RenameTo(suggested())),
            ConflictPolicy::Ask => {}
        }
        let turn = turn.unwrap_or_else(|| self.asking.lock());
        let suggested = suggested();
        let src_newer = older(&source, &target);
        let answer = self.ask(&turn, Prompt::Conflict { source, target, suggested: suggested.clone() })?;
        Ok(match answer {
            Answer::Overwrite { all } => {
                if all {
                    *self.conflict.lock() = ConflictPolicy::Overwrite;
                }
                ConflictChoice::Overwrite
            }
            Answer::Skip { all } => {
                if all {
                    *self.conflict.lock() = ConflictPolicy::Skip;
                }
                ConflictChoice::Skip
            }
            Answer::OverwriteOlder => {
                *self.conflict.lock() = ConflictPolicy::OverwriteOlder;
                if src_newer { ConflictChoice::Overwrite } else { ConflictChoice::Skip }
            }
            Answer::Rename { name, all } => {
                if all {
                    *self.conflict.lock() = ConflictPolicy::Rename;
                }
                ConflictChoice::RenameTo(name.filter(|n| !n.trim().is_empty()).unwrap_or(suggested))
            }
            Answer::Retry => ConflictChoice::Overwrite,
            Answer::Cancel => return Err(AppError::cancelled()),
        })
    }

    pub fn buffer_size(&self) -> usize {
        4 * 1024 * 1024
    }
}

pub struct JobManager {
    emit: EventSink,
    pub ftp: Arc<RemoteRegistry>,
    jobs: Mutex<Vec<Arc<Job>>>,
    next_id: Mutex<u64>,
    dirty: AtomicBool,
}

impl JobManager {
    pub fn new(emit: EventSink, ftp: Arc<RemoteRegistry>) -> Arc<Self> {
        let mgr = Arc::new(Self {
            emit,
            ftp,
            jobs: Mutex::new(Vec::new()),
            next_id: Mutex::new(1),
            dirty: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&mgr);
        std::thread::Builder::new()
            .name("job-reporter".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_millis(200));
                let Some(m) = weak.upgrade() else { break };
                let running = m.jobs.lock().iter().any(|j| j.status() == JobStatus::Running);
                if m.dirty.swap(false, Ordering::Relaxed) || running {
                    (m.emit)("jobs", serde_json::to_value(m.snapshot()).unwrap_or_default());
                }
            })
            .expect("spawn reporter");
        mgr
    }

    pub fn snapshot(&self) -> Vec<JobSnapshot> {
        self.jobs.lock().iter().map(|j| j.snapshot()).collect()
    }

    pub fn active_count(&self) -> usize {
        self.jobs.lock().iter().filter(|j| !j.status().is_finished()).count()
    }

    pub fn enqueue(self: &Arc<Self>, req: JobRequest) -> AppResult<u64> {
        if req.sources.is_empty() {
            return Err(AppError::invalid("Nothing to do"));
        }
        let id = {
            let mut n = self.next_id.lock();
            let id = *n;
            *n += 1;
            id
        };
        let labels = vfs::describe(&req, &self.ftp);
        let job = Arc::new(Job {
            id,
            created: now_ms(),
            queue: Mutex::new(req.queue),
            held: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            paused_flag: AtomicBool::new(false),
            ctl: Mutex::new(CtlState::default()),
            cv: Condvar::new(),
            progress: Mutex::new(Progress {
                status: JobStatus::Queued,
                paused_from: JobStatus::Running,
                total_bytes: 0,
                done_bytes: 0,
                total_files: 0,
                done_files: 0,
                active: Vec::new(),
                seq: 0,
                error: None,
                skipped: 0,
                errors: 0,
                prompt: None,
                prompt_seq: 0,
                started: None,
                finished: None,
                speed: 0.0,
                rate: Default::default(),
            }),
            labels,
            req,
            journal: Mutex::new(Vec::new()),
        });
        self.jobs.lock().push(job);
        self.dirty.store(true, Ordering::Relaxed);
        self.schedule();
        Ok(id)
    }

    /// Starts immediate jobs and the head of every idle queue. Jobs moved
    /// into a queue while running go first: they have already started.
    fn schedule(self: &Arc<Self>) {
        let to_start: Vec<Arc<Job>> = {
            let jobs = self.jobs.lock();
            let mut busy_queues: Vec<u32> = jobs.iter().filter(|j| j.occupies_queue()).filter_map(|j| j.queue()).collect();
            for j in jobs.iter().filter(|j| j.is_held()) {
                match j.queue() {
                    Some(q) if busy_queues.contains(&q) => {}
                    q => {
                        busy_queues.extend(q);
                        j.set_hold(false);
                        self.dirty.store(true, Ordering::Relaxed);
                    }
                }
            }
            let mut start = Vec::new();
            for j in jobs.iter() {
                let mut p = j.progress.lock();
                if p.status != JobStatus::Queued {
                    continue;
                }
                match j.queue() {
                    None => {}
                    Some(q) if busy_queues.contains(&q) => continue,
                    Some(q) => busy_queues.push(q),
                }
                p.status = JobStatus::Scanning;
                p.started = Some(now_ms());
                start.push(j.clone());
            }
            start
        };
        for job in to_start {
            self.spawn(job);
        }
    }

    fn spawn(self: &Arc<Self>, job: Arc<Job>) {
        let mgr = self.clone();
        std::thread::Builder::new()
            .name(format!("job-{}", job.id))
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let before = undo::before(&job.req);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let ctx = JobCtx::new(&job, &mgr);
                    match job.req.op {
                        JobOp::Copy | JobOp::Move => copy::run(&ctx),
                        JobOp::Delete => delete::run(&ctx),
                        JobOp::Pack => archive::pack(&ctx),
                        JobOp::Extract => archive::extract(&ctx),
                    }
                }));
                let result = result.unwrap_or_else(|_| Err(AppError::other("Internal error (panic)")));
                let status = {
                    let mut p = job.progress.lock();
                    p.status = match &result {
                        Ok(()) => JobStatus::Done,
                        Err(e) if e.is_cancelled() => JobStatus::Cancelled,
                        Err(_) => JobStatus::Failed,
                    };
                    if let Err(e) = &result {
                        if !e.is_cancelled() {
                            p.error = Some(e.clone());
                        }
                    }
                    p.prompt = None;
                    p.finished = Some(now_ms());
                    p.active.clear();
                    p.status
                };
                mgr.dirty.store(true, Ordering::Relaxed);
                let journal = std::mem::take(&mut *job.journal.lock());
                let undo = undo::after(&job.req, before, journal);
                let done = JobDone { id: job.id, op: job.req.op, status, touched: vfs::touched_locations(&job.req), undo };
                (mgr.emit)("job-done", serde_json::to_value(done).unwrap_or_default());
                mgr.schedule();
            })
            .expect("spawn job thread");
    }

    fn find(&self, id: u64) -> AppResult<Arc<Job>> {
        self.jobs
            .lock()
            .iter()
            .find(|j| j.id == id)
            .cloned()
            .ok_or_else(|| AppError::new(ErrorCode::NotFound, "Job not found"))
    }

    pub fn set_paused(&self, id: u64, paused: bool) -> AppResult<()> {
        let job = self.find(id)?;
        // Resuming a job that waits for its queue runs it right away.
        job.held.store(false, Ordering::Relaxed);
        job.paused_flag.store(paused, Ordering::Relaxed);
        job.ctl.lock().paused = paused;
        job.cv.notify_all();
        self.dirty.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub fn cancel(self: &Arc<Self>, id: u64) -> AppResult<()> {
        let job = self.find(id)?;
        job.cancel.store(true, Ordering::Relaxed);
        {
            let mut p = job.progress.lock();
            if p.status == JobStatus::Queued {
                p.status = JobStatus::Cancelled;
                p.finished = Some(now_ms());
            }
        }
        job.cv.notify_all();
        self.dirty.store(true, Ordering::Relaxed);
        self.schedule();
        Ok(())
    }

    pub fn answer(&self, id: u64, answer: Answer) -> AppResult<()> {
        let job = self.find(id)?;
        job.ctl.lock().answer = Some(answer);
        job.cv.notify_all();
        Ok(())
    }

    /// Takes a queued job out of its queue and starts it immediately.
    pub fn start_now(self: &Arc<Self>, id: u64) -> AppResult<()> {
        let job = self.find(id)?;
        if job.is_held() {
            job.set_hold(false);
            self.dirty.store(true, Ordering::Relaxed);
            return Ok(());
        }
        if job.status() != JobStatus::Queued {
            return Ok(());
        }
        {
            let mut p = job.progress.lock();
            p.status = JobStatus::Scanning;
            p.started = Some(now_ms());
        }
        self.dirty.store(true, Ordering::Relaxed);
        self.spawn(job);
        Ok(())
    }

    /// Puts a job into a queue (None = run on its own). A running job moved
    /// into a busy queue pauses until the jobs ahead of it are done.
    pub fn set_queue(self: &Arc<Self>, id: u64, queue: Option<u32>) -> AppResult<()> {
        let job = self.find(id)?;
        if job.status().is_finished() {
            return Ok(());
        }
        *job.queue.lock() = queue;
        if job.status().is_active() {
            let busy = queue.is_some_and(|q| {
                self.jobs.lock().iter().any(|j| j.id != id && j.queue() == Some(q) && j.occupies_queue())
            });
            if busy != job.is_held() {
                job.set_hold(busy);
            }
        }
        self.dirty.store(true, Ordering::Relaxed);
        self.schedule();
        Ok(())
    }

    /// Moves a queued job up (-1) or down (+1) within its queue.
    pub fn move_job(&self, id: u64, delta: i32) -> AppResult<()> {
        let mut jobs = self.jobs.lock();
        let Some(pos) = jobs.iter().position(|j| j.id == id) else { return Ok(()) };
        let queue = jobs[pos].queue();
        let same: Vec<usize> = (0..jobs.len())
            .filter(|&i| jobs[i].queue() == queue && jobs[i].status() == JobStatus::Queued)
            .collect();
        let Some(k) = same.iter().position(|&i| i == pos) else { return Ok(()) };
        let target = k as i32 + delta;
        if target < 0 || target as usize >= same.len() {
            return Ok(());
        }
        jobs.swap(pos, same[target as usize]);
        self.dirty.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub fn clear_finished(&self) {
        self.jobs.lock().retain(|j| !j.status().is_finished());
        self.dirty.store(true, Ordering::Relaxed);
    }

    pub fn cancel_all(&self) {
        for j in self.jobs.lock().iter() {
            j.cancel.store(true, Ordering::Relaxed);
            j.cv.notify_all();
        }
    }
}
