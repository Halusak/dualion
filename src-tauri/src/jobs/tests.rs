//! End-to-end tests of the job engine on the local file system.

use super::*;
use crate::util::path_str;
use std::fs;
use std::path::{Path, PathBuf};

fn manager() -> Arc<JobManager> {
    JobManager::new(Arc::new(|_, _| {}), Arc::new(RemoteRegistry::default()))
}

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("dualion-jobs-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&d).unwrap();
    d
}

fn loc(p: &Path) -> Location {
    Location::local(path_str(p))
}

fn run(mgr: &Arc<JobManager>, req: JobRequest) -> JobSnapshot {
    let id = mgr.enqueue(req).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let snap = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
        if snap.status.is_finished() {
            return snap;
        }
        assert!(Instant::now() < deadline, "job did not finish: {snap:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn req(op: JobOp, sources: Vec<Location>, dest: Option<Location>, conflict: ConflictPolicy) -> JobRequest {
    JobRequest {
        op,
        sources,
        dest,
        new_name: None,
        options: JobOptions { conflict, to_trash: false, ..Default::default() },
        queue: None,
    }
}

#[test]
fn copies_tree_with_progress_and_times() {
    let mgr = manager();
    let root = tmp();
    let src = root.join("src");
    fs::create_dir_all(src.join("sub/deep")).unwrap();
    fs::write(src.join("a.txt"), "alpha").unwrap();
    fs::write(src.join("sub/deep/b.bin"), vec![7u8; 3 * 1024 * 1024]).unwrap();
    let old = filetime::FileTime::from_unix_time(1_600_000_000, 0);
    filetime::set_file_mtime(src.join("a.txt"), old).unwrap();
    let dst = root.join("dst");
    fs::create_dir_all(&dst).unwrap();

    let snap = run(&mgr, req(JobOp::Copy, vec![loc(&src)], Some(loc(&dst)), ConflictPolicy::Ask));
    assert_eq!(snap.status, JobStatus::Done, "{:?}", snap.error);
    assert_eq!(fs::read_to_string(dst.join("src/a.txt")).unwrap(), "alpha");
    assert_eq!(fs::metadata(dst.join("src/sub/deep/b.bin")).unwrap().len(), 3 * 1024 * 1024);
    assert_eq!(snap.total_files, 2);
    assert_eq!(snap.done_bytes, snap.total_bytes);
    let m = fs::metadata(dst.join("src/a.txt")).unwrap();
    assert_eq!(filetime::FileTime::from_last_modification_time(&m).unix_seconds(), 1_600_000_000);
    assert!(src.join("a.txt").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn conflict_policies() {
    let mgr = manager();
    let root = tmp();
    fs::write(root.join("f.txt"), "new").unwrap();
    let dst = root.join("dst");
    fs::create_dir_all(&dst).unwrap();
    fs::write(dst.join("f.txt"), "old").unwrap();

    let s = run(&mgr, req(JobOp::Copy, vec![loc(&root.join("f.txt"))], Some(loc(&dst)), ConflictPolicy::Skip));
    assert_eq!((s.status, s.skipped), (JobStatus::Done, 1));
    assert_eq!(fs::read_to_string(dst.join("f.txt")).unwrap(), "old");

    run(&mgr, req(JobOp::Copy, vec![loc(&root.join("f.txt"))], Some(loc(&dst)), ConflictPolicy::Rename));
    assert_eq!(fs::read_to_string(dst.join("f (2).txt")).unwrap(), "new");

    run(&mgr, req(JobOp::Copy, vec![loc(&root.join("f.txt"))], Some(loc(&dst)), ConflictPolicy::Overwrite));
    assert_eq!(fs::read_to_string(dst.join("f.txt")).unwrap(), "new");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn copy_into_same_folder_duplicates() {
    let mgr = manager();
    let root = tmp();
    fs::write(root.join("doc.md"), "x").unwrap();
    let s = run(&mgr, req(JobOp::Copy, vec![loc(&root.join("doc.md"))], Some(loc(&root)), ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Done);
    assert!(root.join("doc (2).md").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn refuses_copy_into_itself() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("a/b")).unwrap();
    let s = run(&mgr, req(JobOp::Copy, vec![loc(&root.join("a"))], Some(loc(&root.join("a/b"))), ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Failed);
    assert_eq!(s.error.unwrap().code, ErrorCode::IntoItself);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn moves_and_merges_folders() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("src/photos")).unwrap();
    fs::write(root.join("src/photos/1.jpg"), "one").unwrap();
    fs::create_dir_all(root.join("dst/photos")).unwrap();
    fs::write(root.join("dst/photos/2.jpg"), "two").unwrap();

    let s = run(&mgr, req(JobOp::Move, vec![loc(&root.join("src/photos"))], Some(loc(&root.join("dst"))), ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Done, "{:?}", s.error);
    assert_eq!(fs::read_to_string(root.join("dst/photos/1.jpg")).unwrap(), "one");
    assert!(root.join("dst/photos/2.jpg").exists());
    assert!(!root.join("src/photos").exists(), "emptied source folder is removed");
    fs::remove_dir_all(&root).unwrap();
}

/// Moves to another volume fall back to copy + delete, also for items that
/// are merged into existing folders there.
/// DUALION_OTHER_VOLUME=/Volumes/Test cargo test move_across_volumes -- --ignored
#[test]
#[ignore]
fn move_across_volumes() {
    let other = PathBuf::from(std::env::var("DUALION_OTHER_VOLUME").expect("DUALION_OTHER_VOLUME"));
    let mgr = manager();
    let root = tmp();
    let dst = other.join(format!("dualion-move-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(root.join("photos/sub")).unwrap();
    fs::write(root.join("photos/1.jpg"), "one").unwrap();
    fs::write(root.join("photos/sub/2.jpg"), "two").unwrap();
    fs::write(root.join("123.pqm700"), "file").unwrap();
    fs::create_dir_all(dst.join("photos")).unwrap();
    fs::write(dst.join("photos/old.jpg"), "old").unwrap();

    let sources = vec![loc(&root.join("123.pqm700")), loc(&root.join("photos"))];
    let s = run(&mgr, req(JobOp::Move, sources, Some(loc(&dst)), ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Done, "{:?}", s.error);
    assert_eq!(fs::read_to_string(dst.join("123.pqm700")).unwrap(), "file");
    assert_eq!(fs::read_to_string(dst.join("photos/sub/2.jpg")).unwrap(), "two");
    assert!(dst.join("photos/old.jpg").exists());
    assert!(!root.join("123.pqm700").exists() && !root.join("photos").exists(), "sources are removed");
    fs::remove_dir_all(&root).unwrap();
    fs::remove_dir_all(&dst).unwrap();
}

/// Copying / moving a file onto itself through another path (a symlinked
/// folder) with "overwrite" must never destroy it.
#[cfg(unix)]
#[test]
fn never_overwrites_the_source_through_an_alias() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("real")).unwrap();
    let big = vec![9u8; 3 * 1024 * 1024];
    fs::write(root.join("real/small.txt"), "keep me").unwrap();
    fs::write(root.join("real/big.bin"), &big).unwrap();
    std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();
    let sources = vec![loc(&root.join("real/small.txt")), loc(&root.join("real/big.bin"))];
    for op in [JobOp::Copy, JobOp::Move] {
        let s = run(&mgr, req(op, sources.clone(), Some(loc(&root.join("alias"))), ConflictPolicy::Overwrite));
        assert_eq!(s.status, JobStatus::Done, "{op:?}: {:?}", s.error);
        assert_eq!(fs::read_to_string(root.join("real/small.txt")).unwrap(), "keep me", "{op:?}");
        assert_eq!(fs::read(root.join("real/big.bin")).unwrap(), big, "{op:?}");
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn move_with_new_name_is_rename() {
    let mgr = manager();
    let root = tmp();
    fs::write(root.join("a.txt"), "x").unwrap();
    let mut r = req(JobOp::Move, vec![loc(&root.join("a.txt"))], Some(loc(&root)), ConflictPolicy::Ask);
    r.new_name = Some("b.txt".into());
    assert_eq!(run(&mgr, r).status, JobStatus::Done);
    assert!(!root.join("a.txt").exists() && root.join("b.txt").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn filtered_copy_only_matching_files() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("src/x")).unwrap();
    fs::write(root.join("src/a.jpg"), "1").unwrap();
    fs::write(root.join("src/b.txt"), "2").unwrap();
    fs::write(root.join("src/x/c.JPG"), "3").unwrap();
    let dst = root.join("dst");
    fs::create_dir_all(&dst).unwrap();
    let mut r = req(JobOp::Copy, vec![loc(&root.join("src"))], Some(loc(&dst)), ConflictPolicy::Ask);
    r.options.filter = Some("*.jpg".into());
    assert_eq!(run(&mgr, r).status, JobStatus::Done);
    assert!(dst.join("src/a.jpg").exists());
    assert!(dst.join("src/x/c.JPG").exists());
    assert!(!dst.join("src/b.txt").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn deletes_permanently() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("d/e")).unwrap();
    fs::write(root.join("d/e/f"), "x").unwrap();
    fs::write(root.join("g"), "y").unwrap();
    let s = run(&mgr, req(JobOp::Delete, vec![loc(&root.join("d")), loc(&root.join("g"))], None, ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Done);
    assert!(!root.join("d").exists() && !root.join("g").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn pack_and_extract_roundtrip() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("data/inner")).unwrap();
    fs::write(root.join("data/readme.txt"), "hello zip").unwrap();
    fs::write(root.join("data/inner/n.bin"), vec![1u8; 100_000]).unwrap();
    let zip = root.join("out.zip");
    let s = run(&mgr, req(JobOp::Pack, vec![loc(&root.join("data"))], Some(loc(&zip)), ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Done, "{:?}", s.error);
    assert!(zip.exists());

    let out = root.join("unpacked");
    fs::create_dir_all(&out).unwrap();
    let arch = Location::Archive { archive: path_str(&zip), inner: "data/inner".into() };
    let s = run(&mgr, req(JobOp::Extract, vec![arch], Some(loc(&out)), ConflictPolicy::Ask));
    assert_eq!(s.status, JobStatus::Done, "{:?}", s.error);
    assert_eq!(fs::metadata(out.join("inner/n.bin")).unwrap().len(), 100_000);

    let whole = Location::Archive { archive: path_str(&zip), inner: String::new() };
    run(&mgr, req(JobOp::Extract, vec![whole], Some(loc(&out)), ConflictPolicy::Ask));
    assert_eq!(fs::read_to_string(out.join("data/readme.txt")).unwrap(), "hello zip");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn queue_runs_jobs_in_order() {
    let mgr = manager();
    let root = tmp();
    fs::write(root.join("big.bin"), vec![0u8; 8 * 1024 * 1024]).unwrap();
    let (d1, d2) = (root.join("d1"), root.join("d2"));
    fs::create_dir_all(&d1).unwrap();
    fs::create_dir_all(&d2).unwrap();
    let mut a = req(JobOp::Copy, vec![loc(&root.join("big.bin"))], Some(loc(&d1)), ConflictPolicy::Ask);
    a.queue = Some(1);
    let mut b = req(JobOp::Copy, vec![loc(&root.join("big.bin"))], Some(loc(&d2)), ConflictPolicy::Ask);
    b.queue = Some(1);
    let ida = mgr.enqueue(a).unwrap();
    let idb = mgr.enqueue(b).unwrap();
    let snap = |id| mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
    // While the first one runs the second waits in the queue.
    if !snap(ida).status.is_finished() {
        assert_eq!(snap(idb).status, JobStatus::Queued);
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while !(snap(ida).status.is_finished() && snap(idb).status.is_finished()) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(snap(idb).started.unwrap() >= snap(ida).finished.unwrap());
    assert!(d1.join("big.bin").exists() && d2.join("big.bin").exists());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn pause_and_cancel() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("src")).unwrap();
    for i in 0..40 {
        fs::write(root.join(format!("src/{i}.bin")), vec![0u8; 512 * 1024]).unwrap();
    }
    let dst = root.join("dst");
    fs::create_dir_all(&dst).unwrap();
    let mut r = req(JobOp::Copy, vec![loc(&root.join("src"))], Some(loc(&dst)), ConflictPolicy::Ask);
    r.options.speed_limit = Some(4 * 1024 * 1024);
    let id = mgr.enqueue(r).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    mgr.set_paused(id, true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let a = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
    assert_eq!(a.status, JobStatus::Paused);
    std::thread::sleep(Duration::from_millis(300));
    let b = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
    assert_eq!(a.done_bytes, b.done_bytes, "no progress while paused");
    mgr.cancel(id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let s = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
        if s.status.is_finished() {
            assert_eq!(s.status, JobStatus::Cancelled);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn running_job_moved_into_busy_queue_waits() {
    let mgr = manager();
    let root = tmp();
    fs::create_dir_all(root.join("src")).unwrap();
    for i in 0..8 {
        fs::write(root.join(format!("src/{i}.bin")), vec![0u8; 256 * 1024]).unwrap();
    }
    let (d1, d2) = (root.join("d1"), root.join("d2"));
    fs::create_dir_all(&d1).unwrap();
    fs::create_dir_all(&d2).unwrap();
    let mut a = req(JobOp::Copy, vec![loc(&root.join("src"))], Some(loc(&d1)), ConflictPolicy::Ask);
    a.queue = Some(1);
    a.options.speed_limit = Some(4 * 1024 * 1024);
    let mut b = req(JobOp::Copy, vec![loc(&root.join("src"))], Some(loc(&d2)), ConflictPolicy::Ask);
    b.options.speed_limit = Some(4 * 1024 * 1024);
    let ida = mgr.enqueue(a).unwrap();
    let idb = mgr.enqueue(b).unwrap();
    let snap = |id| mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    mgr.set_queue(idb, Some(1)).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let held = snap(idb);
    assert!(held.held && held.queue == Some(1), "{held:?}");
    assert_eq!(held.status, JobStatus::Paused);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !(snap(ida).status.is_finished() && snap(idb).status.is_finished()) {
        assert!(Instant::now() < deadline);
        if !snap(ida).status.is_finished() {
            assert_eq!(snap(idb).done_bytes, held.done_bytes, "held job must not progress");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(snap(idb).status, JobStatus::Done);
    assert!(!snap(idb).held);
    assert_eq!(fs::read_dir(d2.join("src")).unwrap().count(), 8);
    fs::remove_dir_all(&root).unwrap();
}

// ---------------------------------------------------------------------------
// Parallel transfers against a fake remote (in memory, with some latency)
// ---------------------------------------------------------------------------

use crate::jobs::vfs::{ReadStream, WriteStream};
use crate::location::{flags, Entry};
use crate::remote::{PlainReader, RemoteFs};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Shared state of the fake file system: its contents, how many files were
/// being written at once and how many connections were opened.
#[derive(Default)]
struct Store {
    files: Mutex<HashMap<String, Vec<u8>>>,
    dirs: Mutex<HashSet<String>>,
    busy: AtomicUsize,
    peak: AtomicUsize,
    conns: AtomicUsize,
    lists: AtomicUsize,
}

struct FakeFs(Arc<Store>);

/// Every request waits a little, like a network would.
fn lag(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

impl RemoteFs for FakeFs {
    fn list(&self, path: &str) -> AppResult<Vec<Entry>> {
        lag(10);
        self.0.lists.fetch_add(1, Ordering::SeqCst);
        let mut out = Vec::new();
        let under = |p: &str| crate::remote::parent(p).as_deref() == Some(path);
        for (p, data) in self.0.files.lock().iter() {
            if under(p) {
                out.push(Entry { name: crate::remote::file_name(p).into(), flags: 0, size: data.len() as u64, mtime: 0, attrs: 0 });
            }
        }
        for p in self.0.dirs.lock().iter() {
            if under(p) {
                out.push(Entry { name: crate::remote::file_name(p).into(), flags: flags::DIR, size: 0, mtime: 0, attrs: 0 });
            }
        }
        Ok(out)
    }
    fn mkdir(&self, path: &str) -> AppResult<()> {
        lag(5);
        self.0.dirs.lock().insert(path.to_string());
        Ok(())
    }
    fn remove_file(&self, path: &str) -> AppResult<()> {
        self.0.files.lock().remove(path);
        Ok(())
    }
    fn remove_dir(&self, path: &str) -> AppResult<()> {
        self.0.dirs.lock().remove(path);
        Ok(())
    }
    fn rename(&self, from: &str, to: &str) -> AppResult<()> {
        let mut files = self.0.files.lock();
        if let Some(data) = files.remove(from) {
            files.insert(to.to_string(), data);
        }
        Ok(())
    }
    fn reader(&self, path: &str) -> AppResult<Box<dyn ReadStream + '_>> {
        lag(5);
        let data = self.0.files.lock().get(path).cloned().unwrap_or_default();
        Ok(Box::new(PlainReader(std::io::Cursor::new(data))))
    }
    fn writer(&self, path: &str) -> AppResult<Box<dyn WriteStream + '_>> {
        lag(5);
        let busy = self.0.busy.fetch_add(1, Ordering::SeqCst) + 1;
        self.0.peak.fetch_max(busy, Ordering::SeqCst);
        Ok(Box::new(FakeWriter { store: self.0.clone(), path: path.to_string(), data: Vec::new() }))
    }
    fn parallel(&self) -> Option<Arc<dyn RemoteFs>> {
        self.0.conns.fetch_add(1, Ordering::SeqCst);
        Some(Arc::new(FakeFs(self.0.clone())))
    }
}

struct FakeWriter {
    store: Arc<Store>,
    path: String,
    data: Vec<u8>,
}

impl std::io::Write for FakeWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        lag(if self.path.contains("slow") { 20 } else { 2 });
        if self.path.contains("broken") && self.data.len() >= 512 * 1024 {
            return Err(std::io::Error::other("server gone"));
        }
        self.data.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl WriteStream for FakeWriter {
    fn finish(self: Box<Self>) -> AppResult<()> {
        lag(5);
        self.store.files.lock().insert(self.path.clone(), self.data.clone());
        Ok(())
    }
}

impl Drop for FakeWriter {
    fn drop(&mut self) {
        self.store.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

#[test]
fn uploads_several_files_at_once() {
    let store = Arc::new(Store::default());
    store.dirs.lock().insert("/up".into());
    let reg = Arc::new(RemoteRegistry::default());
    let session = reg.insert(Arc::new(FakeFs(store.clone())));
    let mgr = JobManager::new(Arc::new(|_, _| {}), reg);

    let root = tmp();
    let src = root.join("tree");
    fs::create_dir_all(&src).unwrap();
    for i in 0..8 {
        fs::write(src.join(format!("f{i}.bin")), vec![i as u8; 64 * 1024]).unwrap();
    }
    let sources: Vec<Location> = (0..8).map(|i| loc(&src.join(format!("f{i}.bin")))).collect();
    let dest = Location::Remote { session, path: "/up".into() };

    let snap = run(&mgr, req(JobOp::Copy, sources, Some(dest), ConflictPolicy::Ask));
    assert_eq!(snap.status, JobStatus::Done, "{:?}", snap.error);
    assert_eq!(snap.done_files, 8);
    let files = store.files.lock();
    assert_eq!(files.len(), 8);
    assert_eq!(files.get("/up/f3.bin").map(|d| d.len()), Some(64 * 1024));
    assert!(store.peak.load(Ordering::SeqCst) > 1, "files were uploaded one by one");
    assert!(store.conns.load(Ordering::SeqCst) <= 3, "too many connections: {}", store.conns.load(Ordering::SeqCst));
}

/// One listing for the whole upload, not one per file (what makes FTP slow).
#[test]
fn uploads_without_relisting_the_destination() {
    let store = Arc::new(Store::default());
    store.dirs.lock().insert("/up".into());
    let reg = Arc::new(RemoteRegistry::default());
    let session = reg.insert(Arc::new(FakeFs(store.clone())));
    let mgr = JobManager::new(Arc::new(|_, _| {}), reg);
    let root = tmp();
    let src = root.join("one");
    fs::create_dir_all(&src).unwrap();
    for i in 0..6 {
        fs::write(src.join(format!("f{i}.txt")), "x").unwrap();
    }
    let dest = Location::Remote { session, path: "/up".into() };
    let snap = run(&mgr, req(JobOp::Copy, vec![loc(&src)], Some(dest), ConflictPolicy::Ask));
    assert_eq!(snap.status, JobStatus::Done, "{:?}", snap.error);
    assert_eq!(store.files.lock().len(), 6);
    // "/up" and the new "/up/one" (which is known to be empty), nothing per file.
    let lists = store.lists.load(Ordering::SeqCst);
    assert!(lists <= 2, "{lists} listings for 6 files");
}

/// Each conflict is asked once, even with several files in flight (one
/// question at a time, no answer lost).
#[test]
fn asks_about_every_conflict_while_copying_in_parallel() {
    let store = Arc::new(Store::default());
    store.dirs.lock().insert("/up".into());
    for i in 0..4 {
        store.files.lock().insert(format!("/up/f{i}.bin"), b"old".to_vec());
    }
    let reg = Arc::new(RemoteRegistry::default());
    let session = reg.insert(Arc::new(FakeFs(store.clone())));
    let mgr = JobManager::new(Arc::new(|_, _| {}), reg);

    let root = tmp();
    fs::create_dir_all(&root).unwrap();
    let mut sources = Vec::new();
    for i in 0..4 {
        let p = root.join(format!("f{i}.bin"));
        fs::write(&p, vec![i as u8; 1024]).unwrap();
        sources.push(loc(&p));
    }
    let dest = Location::Remote { session, path: "/up".into() };
    let id = mgr.enqueue(req(JobOp::Copy, sources, Some(dest), ConflictPolicy::Ask)).unwrap();

    // Answer every question with "skip this one" exactly once.
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut answered = 0;
    let snap = loop {
        let snap = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
        if snap.status.is_finished() {
            break snap;
        }
        if snap.prompt.is_some() && snap.prompt_seq > answered {
            answered = snap.prompt_seq;
            mgr.answer(id, Answer::Skip { all: false }).unwrap();
        }
        assert!(Instant::now() < deadline, "job did not finish: {snap:?}");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(snap.status, JobStatus::Done, "{:?}", snap.error);
    assert_eq!(snap.prompt_seq, 4, "one question per conflict");
    assert_eq!(snap.skipped, 4);
    assert_eq!(store.files.lock().get("/up/f2.bin").map(|d| d.as_slice()), Some(b"old".as_slice()));
}

/// Cancelling stops all the workers, not just the one that noticed.
#[test]
fn cancels_a_parallel_transfer() {
    let store = Arc::new(Store::default());
    store.dirs.lock().insert("/up".into());
    let reg = Arc::new(RemoteRegistry::default());
    let session = reg.insert(Arc::new(FakeFs(store.clone())));
    let mgr = JobManager::new(Arc::new(|_, _| {}), reg);

    let root = tmp();
    let mut sources = Vec::new();
    for i in 0..40 {
        let p = root.join(format!("f{i}.bin"));
        fs::write(&p, vec![0u8; 32 * 1024]).unwrap();
        sources.push(loc(&p));
    }
    let dest = Location::Remote { session, path: "/up".into() };
    let id = mgr.enqueue(req(JobOp::Copy, sources, Some(dest), ConflictPolicy::Ask)).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    mgr.cancel(id).unwrap();

    let deadline = Instant::now() + Duration::from_secs(20);
    let snap = loop {
        let snap = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
        if snap.status.is_finished() {
            break snap;
        }
        assert!(Instant::now() < deadline, "cancel did not take: {snap:?}");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(snap.status, JobStatus::Cancelled);
    assert!(store.files.lock().len() < 40, "everything was copied anyway");
}

/// Fake server with an empty "/up", a manager and a local folder for sources.
fn fake_remote() -> (Arc<Store>, Arc<JobManager>, Location, PathBuf) {
    let store = Arc::new(Store::default());
    store.dirs.lock().insert("/up".into());
    let reg = Arc::new(RemoteRegistry::default());
    let session = reg.insert(Arc::new(FakeFs(store.clone())));
    (store, JobManager::new(Arc::new(|_, _| {}), reg), Location::Remote { session, path: "/up".into() }, tmp())
}

/// Polls the job until `ready`; fails when it hangs.
fn wait_until(mgr: &Arc<JobManager>, id: u64, mut ready: impl FnMut(&JobSnapshot) -> bool) -> JobSnapshot {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let snap = mgr.snapshot().into_iter().find(|j| j.id == id).unwrap();
        if ready(&snap) {
            return snap;
        }
        assert!(Instant::now() < deadline, "job is stuck: {snap:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Gives the same answer to every question; returns the final state and the questions.
fn answer_all(mgr: &Arc<JobManager>, id: u64, answer: Answer) -> (JobSnapshot, Vec<Prompt>) {
    let mut asked = Vec::new();
    let snap = wait_until(mgr, id, |s| {
        if let Some(p) = s.prompt.as_ref().filter(|_| s.prompt_seq > asked.len() as u64) {
            asked.push(p.clone());
            mgr.answer(id, answer.clone()).unwrap();
        }
        s.status.is_finished()
    });
    (snap, asked)
}

/// `n` files called "same.txt" in different folders, each with other content.
fn same_named(root: &Path, n: usize) -> Vec<Location> {
    let make = |i: usize| {
        let dir = root.join(format!("d{i}"));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("same.txt");
        fs::write(&p, format!("content {i}")).unwrap();
        loc(&p)
    };
    (0..n).map(make).collect()
}

/// Files over 1 MiB are read in a second thread, which must end as well.
#[test]
fn cancels_inside_a_big_file() {
    let (_store, mgr, dest, root) = fake_remote();
    let big = root.join("slow.bin");
    fs::write(&big, vec![1u8; 8 << 20]).unwrap();
    let id = mgr.enqueue(req(JobOp::Copy, vec![loc(&big)], Some(dest), ConflictPolicy::Ask)).unwrap();
    wait_until(&mgr, id, |s| s.done_bytes > 0);
    mgr.cancel(id).unwrap();
    let snap = wait_until(&mgr, id, |s| s.status.is_finished());
    assert_eq!(snap.status, JobStatus::Cancelled);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn reports_a_write_error_inside_a_big_file() {
    let (_store, mgr, dest, root) = fake_remote();
    let big = root.join("broken.bin");
    fs::write(&big, vec![1u8; 4 << 20]).unwrap();
    let id = mgr.enqueue(req(JobOp::Copy, vec![loc(&big)], Some(dest), ConflictPolicy::Ask)).unwrap();
    let (snap, asked) = answer_all(&mgr, id, Answer::Skip { all: false });
    assert!(matches!(asked[..], [Prompt::Error { .. }]), "{asked:?}");
    assert_eq!(snap.skipped, 1);
    fs::remove_dir_all(&root).unwrap();
}

/// All workers stop at the pause; the job must not stay "paused" afterwards.
#[test]
fn resumes_a_parallel_transfer() {
    let (_store, mgr, dest, root) = fake_remote();
    let mut sources = Vec::new();
    for i in 0..150 {
        let p = root.join(format!("f{i}.txt"));
        fs::write(&p, "x").unwrap();
        sources.push(loc(&p));
    }
    let id = mgr.enqueue(req(JobOp::Copy, sources, Some(dest), ConflictPolicy::Ask)).unwrap();
    wait_until(&mgr, id, |s| s.done_files > 4);
    mgr.set_paused(id, true).unwrap();
    wait_until(&mgr, id, |s| s.status == JobStatus::Paused);
    std::thread::sleep(Duration::from_millis(200));
    let paused = wait_until(&mgr, id, |_| true);
    mgr.set_paused(id, false).unwrap();
    let snap = wait_until(&mgr, id, |s| s.done_files > paused.done_files + 12);
    assert_eq!(snap.status, JobStatus::Running);
    let snap = wait_until(&mgr, id, |s| s.status.is_finished());
    assert_eq!((snap.status, snap.done_files), (JobStatus::Done, 150));
    fs::remove_dir_all(&root).unwrap();
}

/// Workers already waiting with their own question must see the answer.
#[test]
fn apply_to_all_asks_once_in_parallel() {
    let (store, mgr, dest, root) = fake_remote();
    let mut sources = Vec::new();
    for i in 0..12 {
        store.files.lock().insert(format!("/up/f{i}.txt"), b"old".to_vec());
        let p = root.join(format!("f{i}.txt"));
        fs::write(&p, "new").unwrap();
        sources.push(loc(&p));
    }
    let id = mgr.enqueue(req(JobOp::Copy, sources, Some(dest.clone()), ConflictPolicy::Ask)).unwrap();
    let (snap, asked) = answer_all(&mgr, id, Answer::Skip { all: true });
    assert_eq!((asked.len(), snap.skipped), (1, 12));

    // The same for errors.
    let mut sources = Vec::new();
    for i in 0..6 {
        let p = root.join(format!("broken{i}.bin"));
        fs::write(&p, vec![1u8; 1 << 20]).unwrap();
        sources.push(loc(&p));
    }
    let id = mgr.enqueue(req(JobOp::Copy, sources, Some(dest), ConflictPolicy::Ask)).unwrap();
    let (snap, asked) = answer_all(&mgr, id, Answer::Skip { all: true });
    assert_eq!((asked.len(), snap.skipped), (1, 6));
    fs::remove_dir_all(&root).unwrap();
}

/// Sources of the same name (branch view) must not overwrite each other.
#[test]
fn same_names_conflict_in_parallel() {
    let (store, mgr, dest, root) = fake_remote();
    let id = mgr.enqueue(req(JobOp::Copy, same_named(&root, 4), Some(dest.clone()), ConflictPolicy::Ask)).unwrap();
    let (snap, asked) = answer_all(&mgr, id, Answer::Skip { all: false });
    assert_eq!((asked.len(), snap.skipped), (3, 3));
    // The question shows the real size of the file just uploaded.
    assert!(asked.iter().all(|p| matches!(p, Prompt::Conflict { target, .. } if target.size == 9)), "{asked:?}");

    // Renaming finds a free name for each of them.
    store.files.lock().clear();
    let snap = run(&mgr, req(JobOp::Move, same_named(&root, 4), Some(dest), ConflictPolicy::Rename));
    assert_eq!(snap.status, JobStatus::Done, "{:?}", snap.error);
    let mut contents: Vec<_> = store.files.lock().values().map(|d| String::from_utf8(d.clone()).unwrap()).collect();
    contents.sort();
    assert_eq!(contents, ["content 0", "content 1", "content 2", "content 3"]);
    fs::remove_dir_all(&root).unwrap();
}

/// The same when the server only renames the files.
#[test]
fn same_names_conflict_when_moving_on_a_server() {
    let (store, mgr, dest, root) = fake_remote();
    let Location::Remote { session, .. } = &dest else { unreachable!() };
    let mut sources = Vec::new();
    for i in 0..3 {
        store.dirs.lock().insert(format!("/d{i}"));
        store.files.lock().insert(format!("/d{i}/same.txt"), vec![i as u8; 9]);
        sources.push(Location::Remote { session: session.clone(), path: format!("/d{i}/same.txt") });
    }
    let snap = run(&mgr, req(JobOp::Move, sources, Some(dest.clone()), ConflictPolicy::Rename));
    assert_eq!(snap.status, JobStatus::Done, "{:?}", snap.error);
    let files = store.files.lock();
    assert_eq!(files.len(), 3, "a file was overwritten: {:?}", files.keys());
    assert!(files.keys().all(|k| k.starts_with("/up/")));
    drop(files);
    fs::remove_dir_all(&root).unwrap();
}
