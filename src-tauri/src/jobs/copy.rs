//! Copy and move between any two file systems (local ↔ local, local ↔ FTP).
//! Transfers that involve a remote run on several connections at once and
//! read ahead in a second thread, so the round trips of one file overlap the
//! transfer of the next.

use super::vfs::{self, Meta, Vfs};
use super::{ConflictChoice, ErrorChoice, FileBrief, JobCtx, JobOp, JobStatus};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::filter::NameFilter;
use crate::location::Location;
use crate::util;
use parking_lot::{Condvar, Mutex};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

struct Item {
    src: String,
    /// Path components below the destination directory.
    rel: Vec<String>,
    meta: Meta,
}

pub fn run(ctx: &JobCtx) -> AppResult<()> {
    let req = ctx.req();
    if matches!(req.sources.first(), Some(Location::Archive { .. })) {
        return super::archive::extract(ctx);
    }
    let is_move = req.op == JobOp::Move;
    let dest_loc = req.dest.as_ref().ok_or_else(|| AppError::invalid("Missing destination"))?;
    let (src_fs, sources) = vfs::open_sources(&req.sources, ctx.ftp())?;
    let (dst_fs, dest_dir) = vfs::open_location(dest_loc, ctx.ftp())?;
    let same_fs = src_fs.id() == dst_fs.id();
    let opts = &req.options;
    let filter = match opts.filter.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => Some(NameFilter::parse(f, false)?).filter(|f| !f.is_noop()),
        None => None,
    };

    match dst_fs.stat(&dest_dir, true)? {
        Some(m) if m.is_dir => {}
        Some(_) => return Err(AppError::new(ErrorCode::NotADirectory, "Target is not a folder").with_path(&dest_dir)),
        None => ensure_dirs(&*dst_fs, &dest_dir)?,
    }

    let mut work: Vec<(String, String)> = Vec::with_capacity(sources.len());
    for s in &sources {
        let name = match (&req.new_name, sources.len()) {
            (Some(n), 1) if !n.trim().is_empty() => n.trim().to_string(),
            _ => src_fs.name(s),
        };
        if same_fs && dst_fs.is_local() && util::is_same_or_inside(Path::new(&dest_dir), Path::new(s)) {
            if let Ok(Some(m)) = src_fs.stat(s, false) {
                if m.is_dir && !m.is_link {
                    return Err(AppError::new(ErrorCode::IntoItself, "Cannot copy a folder into itself").with_path(s));
                }
            }
        }
        work.push((s.clone(), name));
    }

    // Moves inside one file system: rename whole items when nothing is in the way.
    let mut pending = Vec::new();
    // Set once a rename reports another volume: from then on items are copied and deleted.
    let mut cross_device = false;
    // Two sources may have the same name (branch view, search results).
    let claims = Claims::default();
    if is_move && same_fs && filter.is_none() {
        ctx.set_status(JobStatus::Running);
        ctx.set_totals(0, work.len() as u64);
        for (src, name) in work {
            ctx.checkpoint()?;
            ctx.set_current(&src);
            let target = dst_fs.join(&dest_dir, &name);
            if same_path(&src, &target) {
                ctx.skip(0);
                continue;
            }
            let case_rename = dst_fs.is_local() && src.to_lowercase() == target.to_lowercase();
            let moved_there = claims.is_written(&target);
            if moved_there {
                dst_fs.invalidate(&target);
            }
            if moved_there || (!case_rename && dst_fs.stat(&target, false)?.is_some()) {
                pending.push((src, name));
                continue;
            }
            match src_fs.rename(&src, &target) {
                Ok(()) => {
                    claims.set_written(&target);
                    ctx.file_done();
                }
                Err(e) if e.code == ErrorCode::CrossesDevices => {
                    cross_device = true;
                    pending.push((src, name));
                }
                Err(e) => match ctx.handle_error(e)? {
                    ErrorChoice::Retry => pending.push((src, name)),
                    ErrorChoice::Skip => ctx.skip(0),
                },
            }
        }
        if pending.is_empty() {
            return Ok(());
        }
    } else {
        pending = work;
    }

    // Scan
    ctx.set_status(JobStatus::Scanning);
    let mut items = Vec::new();
    for (src, name) in &pending {
        loop {
            match scan(ctx, &*src_fs, src, vec![name.clone()], &mut items, filter.as_ref(), true) {
                Ok(()) => break,
                Err(e) => match ctx.handle_error(e)? {
                    ErrorChoice::Retry => continue,
                    ErrorChoice::Skip => break,
                },
            }
        }
    }
    let (bytes, files) = items.iter().fold((0u64, 0u64), |(b, f), i| {
        if i.meta.is_dir && !i.meta.is_link { (b, f) } else { (b + i.meta.size, f + 1) }
    });
    if is_move && same_fs && filter.is_none() {
        ctx.add_totals(bytes, files);
    } else {
        ctx.set_totals(bytes, files);
    }
    ctx.set_status(JobStatus::Running);

    // Execute. Folders come first: they are cheap, their order matters and
    // every file needs its folder to exist. Then the files, several at a time
    // when a remote is involved.
    let follow = opts.follow_links;
    let mut skipped_dirs: Vec<String> = Vec::new();
    let mut made_dirs: HashSet<String> = HashSet::new();
    let mut src_dirs: Vec<String> = Vec::new();
    let mut files: Vec<&Item> = Vec::with_capacity(items.len());

    for item in &items {
        ctx.checkpoint()?;
        if skipped_dirs.iter().any(|d| is_under(&item.src, d)) {
            if !item.meta.is_dir {
                ctx.skip(item.meta.size);
            }
            continue;
        }
        let target = item.rel.iter().fold(dest_dir.clone(), |acc, part| dst_fs.join(&acc, part));

        if item.meta.is_dir && !(item.meta.is_link && !follow) {
            ctx.begin_file(&item.src, 0);
            loop {
                match ensure_dir_once(&*dst_fs, &target, &mut made_dirs) {
                    Ok(()) => break,
                    Err(e) => match ctx.handle_error(e)? {
                        ErrorChoice::Retry => continue,
                        ErrorChoice::Skip => {
                            skipped_dirs.push(item.src.clone());
                            break;
                        }
                    },
                }
            }
            if is_move {
                src_dirs.push(item.src.clone());
            }
            continue;
        }

        if filter.is_some() {
            if let Some(parent) = dst_fs.parent(&target) {
                let _ = ensure_dir_once(&*dst_fs, &parent, &mut made_dirs);
            }
        }
        files.push(item);
    }

    let exec = Exec {
        ctx,
        dest_dir: &dest_dir,
        is_move,
        same_fs,
        cross_device: AtomicBool::new(cross_device),
        failure: Mutex::new(None),
        claims,
    };
    let next = AtomicUsize::new(0);
    let workers = parallel_count(&*src_fs, &*dst_fs, same_fs, files.len());
    if workers > 1 {
        // One extra connection per worker; a server that refuses more just
        // gets fewer of them.
        let mut extra = Vec::new();
        for _ in 1..workers {
            match (src_fs.worker(), dst_fs.worker()) {
                (Some(s), Some(d)) => extra.push((s, d)),
                (s, d) => {
                    // Only one side could spare a connection: hang it up again.
                    for half in [s, d].into_iter().flatten() {
                        half.close();
                    }
                    break;
                }
            }
        }
        std::thread::scope(|scope| {
            for (i, (s, d)) in extra.iter().enumerate() {
                let (exec, files, next) = (&exec, &files, &next);
                scope.spawn(move || {
                    super::set_slot(i + 1);
                    run_files(exec, &**s, &**d, files, next);
                });
            }
            run_files(&exec, &*src_fs, &*dst_fs, &files, &next);
        });
        for (s, d) in extra {
            s.close();
            d.close();
        }
    } else {
        run_files(&exec, &*src_fs, &*dst_fs, &files, &next);
    }
    if let Some(e) = exec.failure.lock().take() {
        return Err(e);
    }
    ctx.checkpoint()?;

    // Moves: remove emptied source folders, deepest first.
    for d in src_dirs.iter().rev() {
        let _ = src_fs.remove_dir(d);
    }
    Ok(())
}

/// What the file loop needs to know, shared by all transfer workers.
struct Exec<'a> {
    ctx: &'a JobCtx<'a>,
    dest_dir: &'a str,
    is_move: bool,
    same_fs: bool,
    /// Set once a rename reports another volume: items are copied and deleted
    /// from then on.
    cross_device: AtomicBool,
    /// First error that stops the whole job (anything the user was not asked
    /// about); the other workers then run out of work.
    failure: Mutex<Option<AppError>>,
    claims: Claims,
}

/// Target paths taken by the transfer workers. Checking that a target is free
/// and writing it must not overlap with another worker doing the same, or two
/// sources of the same name silently overwrite each other. Names are compared
/// without case, as on Windows and macOS; elsewhere that only costs a wait.
#[derive(Default)]
struct Claims {
    /// Being checked or written right now.
    busy: Mutex<HashSet<String>>,
    freed: Condvar,
    /// Written by this job: cached listings do not know their size and time.
    written: Mutex<HashSet<String>>,
}

/// Holds one target; a worker never holds two (they could wait for each other).
struct Claim<'a> {
    claims: &'a Claims,
    key: String,
}

impl Claims {
    /// Waits until no other worker holds `target`, then takes it.
    fn take(&self, ctx: &JobCtx, target: &str) -> AppResult<Claim<'_>> {
        let key = target.to_lowercase();
        loop {
            ctx.checkpoint()?;
            let mut busy = self.busy.lock();
            if busy.insert(key.clone()) {
                return Ok(Claim { claims: self, key });
            }
            // Wakes up now and then to notice a cancel.
            self.freed.wait_for(&mut busy, Duration::from_millis(100));
        }
    }
    fn is_written(&self, target: &str) -> bool {
        self.written.lock().contains(&target.to_lowercase())
    }
    fn set_written(&self, target: &str) {
        self.written.lock().insert(target.to_lowercase());
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.claims.busy.lock().remove(&self.key);
        self.claims.freed.notify_all();
    }
}

/// What is at `target` (claimed by the caller). Asks the server again for
/// files this job wrote itself.
fn stat_target(e: &Exec, fs: &dyn Vfs, target: &str) -> AppResult<Option<Meta>> {
    if e.claims.is_written(target) {
        fs.invalidate(target);
    }
    fs.stat(target, false)
}

/// Claims `target`, or the next free name when it is taken.
fn claim_free<'a>(e: &'a Exec, fs: &dyn Vfs, target: &mut String) -> AppResult<Claim<'a>> {
    loop {
        let claim = e.claims.take(e.ctx, target)?;
        if stat_target(e, fs, target)?.is_none() {
            return Ok(claim);
        }
        drop(claim);
        *target = unique_target(fs, target);
    }
}

/// How many files to transfer at once. Only worth it when a remote is
/// involved: there the per-file round trips (FTP opens a data connection for
/// every file) dominate, while two threads on one disk only make it seek.
const MAX_PARALLEL: usize = 4;

fn parallel_count(src: &dyn Vfs, dst: &dyn Vfs, same_fs: bool, files: usize) -> usize {
    if same_fs || (src.is_local() && dst.is_local()) || files < 2 {
        return 1;
    }
    MAX_PARALLEL.min(files)
}

/// Takes files off the shared list until it runs out (or the job stops).
fn run_files(e: &Exec, src_fs: &dyn Vfs, dst_fs: &dyn Vfs, files: &[&Item], next: &AtomicUsize) {
    // Local copies read in big blocks; transfers that go through `pump` use
    // the big buffer only for small files, the rest is pipelined.
    let local = src_fs.is_local() && dst_fs.is_local();
    let mut buf = vec![0u8; if local { e.ctx.buffer_size() } else { PIPELINE_CHUNK }];
    loop {
        if e.failure.lock().is_some() {
            return;
        }
        let Some(item) = files.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
        let r = e.ctx.checkpoint().and_then(|()| one_file(e, src_fs, dst_fs, item, &mut buf));
        if let Err(err) = r {
            let mut slot = e.failure.lock();
            if slot.is_none() {
                *slot = Some(err);
            }
            return;
        }
    }
}

/// Copies or moves one file, asking the user about conflicts and errors.
/// Errors returned here end the job (cancel included).
fn one_file(e: &Exec, src_fs: &dyn Vfs, dst_fs: &dyn Vfs, item: &Item, buf: &mut [u8]) -> AppResult<()> {
    let ctx = e.ctx;
    let mut target = item.rel.iter().fold(e.dest_dir.to_string(), |acc, part| dst_fs.join(&acc, part));
    ctx.begin_file(&item.src, item.meta.size);

    // Conflict handling. The claim is held until the file is written.
    let mut claim = e.claims.take(ctx, &target)?;
    let existing = match stat_target(e, dst_fs, &target) {
        Ok(m) => m,
        Err(err) => match ctx.handle_error(err)? {
            ErrorChoice::Retry => stat_target(e, dst_fs, &target).ok().flatten(),
            ErrorChoice::Skip => {
                ctx.skip(item.meta.size);
                return Ok(());
            }
        },
    };
    let mut overwrite = false;
    if let Some(t) = existing {
        // The same file under another path (symlinked folder, /Volumes/Macintosh HD,
        // hard link, mapped drive…): overwriting it would destroy the source.
        let same_file = e.same_fs && dst_fs.is_local() && same_file::is_same_file(&item.src, &target).unwrap_or(false);
        if e.same_fs && (same_file || same_path(&item.src, &target)) {
            if e.is_move {
                ctx.skip(item.meta.size);
                return Ok(());
            }
            drop(claim);
            target = unique_target(dst_fs, &target);
            claim = claim_free(e, dst_fs, &mut target)?;
        } else {
            let source = FileBrief { path: item.src.clone(), size: item.meta.size, mtime: item.meta.mtime, is_dir: false };
            let tb = FileBrief { path: target.clone(), size: t.size, mtime: t.mtime, is_dir: t.is_dir };
            let tgt = target.clone();
            match ctx.resolve_conflict(source, tb, || dst_fs.name(&unique_target(dst_fs, &tgt)))? {
                ConflictChoice::Skip => {
                    ctx.skip(item.meta.size);
                    return Ok(());
                }
                ConflictChoice::RenameTo(name) => {
                    let parent = dst_fs.parent(&target).unwrap_or_else(|| e.dest_dir.to_string());
                    drop(claim);
                    target = dst_fs.join(&parent, &name);
                    claim = claim_free(e, dst_fs, &mut target)?;
                }
                ConflictChoice::Overwrite => {
                    if t.is_dir && !t.is_link {
                        // A file cannot replace a folder; whatever the user answers, skip it.
                        let err = AppError::new(ErrorCode::IsADirectory, "A folder with this name exists").with_path(&target);
                        ctx.handle_error(err)?;
                        ctx.skip(item.meta.size);
                        return Ok(());
                    }
                    overwrite = true;
                }
            }
        }
    }

    // Transfer (with retry)
    let mut done = false;
    loop {
        let res = if e.is_move && e.same_fs && !e.cross_device.load(Ordering::Relaxed) {
            if overwrite && !dst_fs.is_local() {
                let _ = dst_fs.remove_file(&target);
            }
            match src_fs.rename(&item.src, &target) {
                Ok(()) => {
                    ctx.add_bytes(item.meta.size);
                    Ok(true)
                }
                Err(err) if err.code == ErrorCode::CrossesDevices => {
                    e.cross_device.store(true, Ordering::Relaxed);
                    continue;
                }
                Err(err) => Err(err),
            }
        } else {
            transfer(ctx, src_fs, dst_fs, item, &target, overwrite, buf).map(|_| false)
        };
        match res {
            Ok(renamed) => {
                done = true;
                if e.is_move && !renamed {
                    if let Err(err) = remove_source(ctx, src_fs, &item.src) {
                        if err.is_cancelled() {
                            return Err(err);
                        }
                    }
                }
                break;
            }
            Err(err) if err.is_cancelled() => return Err(err),
            Err(err) => {
                ctx.sub_bytes(ctx.file_bytes());
                match ctx.handle_error(err)? {
                    ErrorChoice::Retry => continue,
                    ErrorChoice::Skip => break,
                }
            }
        }
    }
    e.claims.set_written(&target);
    drop(claim);
    if done {
        ctx.file_done();
    } else {
        ctx.skip(item.meta.size);
    }
    Ok(())
}

fn remove_source(ctx: &JobCtx, fs: &dyn Vfs, path: &str) -> AppResult<()> {
    loop {
        match fs.remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) => match ctx.handle_error(e)? {
                ErrorChoice::Retry => continue,
                ErrorChoice::Skip => return Ok(()),
            },
        }
    }
}

fn same_path(a: &str, b: &str) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn is_under(path: &str, dir: &str) -> bool {
    path.len() > dir.len() && path.starts_with(dir) && matches!(path.as_bytes()[dir.len()], b'/' | b'\\')
}

fn unique_target(fs: &dyn Vfs, target: &str) -> String {
    let parent = fs.parent(target).unwrap_or_default();
    let name = fs.name(target);
    let unique = util::unique_name(&name, |n| matches!(fs.stat(&fs.join(&parent, n), false), Ok(Some(_))));
    fs.join(&parent, &unique)
}

fn ensure_dirs(fs: &dyn Vfs, path: &str) -> AppResult<()> {
    if fs.stat(path, true)?.is_some() {
        return Ok(());
    }
    if let Some(p) = fs.parent(path) {
        if p != path {
            ensure_dirs(fs, &p)?;
        }
    }
    fs.mkdir(path)
}

fn ensure_dir_once(fs: &dyn Vfs, path: &str, made: &mut HashSet<String>) -> AppResult<()> {
    if made.contains(path) {
        return Ok(());
    }
    match fs.stat(path, true)? {
        Some(m) if m.is_dir => {}
        Some(_) => return Err(AppError::new(ErrorCode::AlreadyExists, "A file with this name exists").with_path(path)),
        None => ensure_dirs(fs, path)?,
    }
    made.insert(path.to_string());
    Ok(())
}

fn scan(
    ctx: &JobCtx,
    fs: &dyn Vfs,
    path: &str,
    rel: Vec<String>,
    out: &mut Vec<Item>,
    filter: Option<&NameFilter>,
    top: bool,
) -> AppResult<()> {
    ctx.checkpoint()?;
    let follow = ctx.req().options.follow_links;
    let meta = fs
        .stat(path, follow)?
        .ok_or_else(|| AppError::new(ErrorCode::NotFound, "Not found").with_path(path))?;
    if meta.is_dir && (!meta.is_link || follow) {
        if !top {
            if let Some(f) = filter {
                if f.excluded(&fs.name(path)) {
                    return Ok(());
                }
            }
        }
        ctx.set_current(path);
        out.push(Item { src: path.to_string(), rel: rel.clone(), meta });
        let mut children = fs.read_dir(path)?;
        children.sort_by(|a, b| b.1.is_dir.cmp(&a.1.is_dir).then_with(|| a.0.cmp(&b.0)));
        for (name, m) in children {
            let child = fs.join(path, &name);
            let mut r = rel.clone();
            r.push(name.clone());
            if m.is_dir && (!m.is_link || follow) {
                if let Err(e) = scan(ctx, fs, &child, r, out, filter, false) {
                    match ctx.handle_error(e)? {
                        ErrorChoice::Retry => scan(ctx, fs, &child, rel_with(&rel, &name), out, filter, false)?,
                        ErrorChoice::Skip => {}
                    }
                }
            } else if filter.map(|f| f.matches(&name)).unwrap_or(true) {
                let m = if m.is_link && follow { fs.stat(&child, true)?.unwrap_or(m) } else { m };
                out.push(Item { src: child, rel: r, meta: m });
            }
        }
    } else if top || filter.map(|f| f.matches(&fs.name(path))).unwrap_or(true) {
        out.push(Item { src: path.to_string(), rel, meta });
    }
    Ok(())
}

fn rel_with(rel: &[String], name: &str) -> Vec<String> {
    let mut r = rel.to_vec();
    r.push(name.to_string());
    r
}

fn transfer(
    ctx: &JobCtx,
    src_fs: &dyn Vfs,
    dst_fs: &dyn Vfs,
    item: &Item,
    target: &str,
    overwrite: bool,
    buf: &mut [u8],
) -> AppResult<()> {
    let opts = &ctx.req().options;
    if src_fs.is_local() && dst_fs.is_local() {
        let (src, dst) = (Path::new(&item.src), Path::new(target));
        if item.meta.is_link && !opts.follow_links {
            return copy_symlink(src, dst, overwrite);
        }
        let cloned = copy_local_file(ctx, src, dst, item.meta.size, overwrite, buf)?;
        if opts.verify && !cloned {
            ctx.set_current(&item.src);
            if hash_file(ctx, src)? != hash_file(ctx, dst)? {
                return Err(AppError::new(ErrorCode::VerifyFailed, "Copied file differs from the source").with_path(dst));
            }
        }
        return Ok(());
    }

    let mut reader = src_fs.reader(&item.src)?;
    let mut writer = match dst_fs.writer(target) {
        Ok(w) => w,
        Err(e) => {
            drop(reader);
            return Err(e);
        }
    };
    let res = pump(ctx, &mut *reader, &mut *writer, buf, item.meta.size, &item.src, target);
    match res {
        Ok(()) => {
            writer.finish()?;
            reader.finish()?;
            if opts.preserve_times {
                dst_fs.set_mtime(target, item.meta.mtime);
            }
            if opts.verify {
                // Ask the server, not the cached listing (the size we put
                // there when the file was created is unknown).
                dst_fs.invalidate(target);
                if let Ok(Some(m)) = dst_fs.stat(target, false) {
                    if m.size != item.meta.size {
                        return Err(AppError::new(ErrorCode::VerifyFailed, "Size mismatch after transfer").with_path(target));
                    }
                }
            }
            Ok(())
        }
        Err(e) => {
            drop(writer);
            drop(reader);
            let _ = dst_fs.remove_file(target);
            Err(e)
        }
    }
}

/// Files from this size up are read in a second thread; below it the extra
/// buffers cost more than the overlap saves.
const PIPELINE_MIN: u64 = 1 << 20;
/// Handed from the reader to the writer; also the write size and how often
/// progress moves.
const PIPELINE_CHUNK: usize = 256 * 1024;
const PIPELINE_BUFS: usize = 4;

/// Copies a stream, reading ahead in a second thread so that the network does
/// not sit idle while the disk works (and the other way round). Progress and
/// errors stay on the calling thread: it is the one writing.
fn pump<R: Read + Send>(ctx: &JobCtx, mut r: R, w: &mut dyn Write, buf: &mut [u8], size: u64, src: &str, dst: &str) -> AppResult<()> {
    if size < PIPELINE_MIN {
        return pump_plain(ctx, &mut r, w, buf, src, dst);
    }
    type Chunk = std::io::Result<(Vec<u8>, usize)>;
    let (full_tx, full_rx) = std::sync::mpsc::sync_channel::<Chunk>(1);
    let (free_tx, free_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    for _ in 0..PIPELINE_BUFS {
        let _ = free_tx.send(vec![0u8; PIPELINE_CHUNK]);
    }
    // `move`: the channel ends must be dropped when the loop below stops early
    // (cancel, write error), or the reading thread would wait for them forever.
    std::thread::scope(move |scope| {
        scope.spawn(move || {
            // Ends when the writer drops its end (error, cancel) or at EOF.
            while let Ok(mut b) = free_rx.recv() {
                match read_full(&mut r, &mut b) {
                    Ok(0) => break,
                    Ok(n) => {
                        let short = n < b.len();
                        if full_tx.send(Ok((b, n))).is_err() || short {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = full_tx.send(Err(e));
                        break;
                    }
                }
            }
        });
        loop {
            ctx.checkpoint()?;
            let Ok(chunk) = full_rx.recv() else { return Ok(()) };
            let (b, n) = chunk.map_err(|e| AppError::io(e, src))?;
            w.write_all(&b[..n]).map_err(|e| AppError::io(e, dst))?;
            ctx.add_bytes(n as u64);
            let _ = free_tx.send(b);
        }
    })
}

fn pump_plain(ctx: &JobCtx, r: &mut dyn Read, w: &mut dyn Write, buf: &mut [u8], src: &str, dst: &str) -> AppResult<()> {
    loop {
        ctx.checkpoint()?;
        let n = match r.read(buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(AppError::io(e, src)),
        };
        w.write_all(&buf[..n]).map_err(|e| AppError::io(e, dst))?;
        ctx.add_bytes(n as u64);
    }
}

/// Reads until `buf` is full or the stream ends.
fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

fn copy_symlink(src: &Path, dst: &Path, overwrite: bool) -> AppResult<()> {
    let target = fs::read_link(src).map_err(|e| AppError::io(e, src))?;
    if overwrite {
        let _ = fs::remove_file(dst);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&target, dst).map_err(|e| AppError::io(e, dst))
    }
    #[cfg(windows)]
    {
        let r = if fs::metadata(src).map(|m| m.is_dir()).unwrap_or(false) {
            std::os::windows::fs::symlink_dir(&target, dst)
        } else {
            std::os::windows::fs::symlink_file(&target, dst)
        };
        // Creating links needs developer mode or admin rights; fall back to copying content.
        r.or_else(|_| fs::copy(src, dst).map(|_| ())).map_err(|e| AppError::io(e, dst))
    }
}

/// Copies a local file with progress. Returns `true` when the file was
/// cloned (APFS copy-on-write), which makes verification pointless.
pub fn copy_local_file(ctx: &JobCtx, src: &Path, dst: &Path, size: u64, overwrite: bool, buf: &mut [u8]) -> AppResult<bool> {
    let preserve = ctx.req().options.preserve_times;

    #[cfg(target_os = "macos")]
    {
        if overwrite {
            let _ = fs::remove_file(dst);
        }
        if clonefile(src, dst) {
            ctx.add_bytes(size);
            return Ok(true);
        }
    }
    #[cfg(windows)]
    {
        if size >= 8 * 1024 * 1024 && ctx.req().options.speed_limit.is_none() {
            match win::copy_file_ex(ctx, src, dst) {
                Ok(()) => return Ok(false),
                Err(e) if e.is_cancelled() => return Err(e),
                Err(_) => {} // fall through to the portable path
            }
        }
    }
    let _ = overwrite;

    // Small files: let the OS fast path (fcopyfile / CopyFileExW / copy_file_range)
    // do it. It also copies metadata (ACLs, extended attributes), which some
    // external / network file systems refuse: then the data is copied by hand.
    let existed = fs::symlink_metadata(dst).is_ok();
    let fast = size <= 2 * 1024 * 1024
        && match fs::copy(src, dst) {
            Ok(_) => true,
            Err(e) => {
                use std::io::ErrorKind as K;
                match e.kind() {
                    K::NotFound => return Err(AppError::io(e, src)),
                    K::StorageFull | K::ReadOnlyFilesystem => return Err(AppError::io(e, dst)),
                    _ => {
                        if !existed {
                            let _ = fs::remove_file(dst);
                        }
                        false
                    }
                }
            }
        };
    if fast {
        ctx.add_bytes(size);
    } else {
        let mut r = fs::File::open(src).map_err(|e| AppError::io(e, src))?;
        let mut w = fs::File::create(dst).map_err(|e| AppError::io(e, dst))?;
        let res = (|| -> AppResult<()> {
            loop {
                ctx.checkpoint()?;
                let n = match r.read(buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(AppError::io(e, src)),
                };
                w.write_all(&buf[..n]).map_err(|e| AppError::io(e, dst))?;
                ctx.add_bytes(n as u64);
            }
            w.flush().map_err(|e| AppError::io(e, dst))
        })();
        if let Err(e) = res {
            drop(w);
            let _ = fs::remove_file(dst);
            return Err(e);
        }
        drop(w);
        if let Ok(m) = fs::metadata(src) {
            let _ = fs::set_permissions(dst, m.permissions());
        }
    }
    if preserve {
        if let Ok(m) = fs::metadata(src) {
            let mtime = filetime::FileTime::from_last_modification_time(&m);
            let atime = filetime::FileTime::from_last_access_time(&m);
            let _ = filetime::set_file_times(dst, atime, mtime);
        }
    }
    Ok(false)
}

#[cfg(target_os = "macos")]
fn clonefile(src: &Path, dst: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn clonefile(src: *const libc::c_char, dst: *const libc::c_char, flags: u32) -> libc::c_int;
    }
    const CLONE_NOFOLLOW: u32 = 0x0001;
    let (Ok(s), Ok(d)) = (CString::new(src.as_os_str().as_bytes()), CString::new(dst.as_os_str().as_bytes())) else {
        return false;
    };
    unsafe { clonefile(s.as_ptr(), d.as_ptr(), CLONE_NOFOLLOW) == 0 }
}

fn hash_file(ctx: &JobCtx, path: &Path) -> AppResult<u128> {
    let mut f = fs::File::open(path).map_err(|e| AppError::io(e, path))?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        ctx.checkpoint()?;
        let n = f.read(&mut buf).map_err(|e| AppError::io(e, path))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.digest128())
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{BOOL, PCWSTR};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        CopyFileExW, COPYFILE_FLAGS, COPYPROGRESSROUTINE_PROGRESS, LPPROGRESS_ROUTINE_CALLBACK_REASON, PROGRESS_CANCEL,
        PROGRESS_CONTINUE,
    };

    struct CbState<'a, 'b> {
        ctx: &'a JobCtx<'b>,
        last: u64,
        cancelled: bool,
    }

    unsafe extern "system" fn progress(
        _total: i64,
        transferred: i64,
        _stream_size: i64,
        _stream_transferred: i64,
        _stream: u32,
        _reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
        _src: HANDLE,
        _dst: HANDLE,
        data: *const core::ffi::c_void,
    ) -> COPYPROGRESSROUTINE_PROGRESS {
        let state = unsafe { &mut *(data as *mut CbState) };
        let t = transferred.max(0) as u64;
        if t > state.last {
            state.ctx.add_bytes(t - state.last);
            state.last = t;
        }
        if state.ctx.checkpoint().is_err() {
            state.cancelled = true;
            return PROGRESS_CANCEL;
        }
        PROGRESS_CONTINUE
    }

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn copy_file_ex(ctx: &JobCtx, src: &Path, dst: &Path) -> AppResult<()> {
        let s = wide(src);
        let d = wide(dst);
        let mut state = CbState { ctx, last: 0, cancelled: false };
        let mut cancel = BOOL(0);
        let r = unsafe {
            CopyFileExW(
                PCWSTR(s.as_ptr()),
                PCWSTR(d.as_ptr()),
                Some(progress),
                Some(&mut state as *mut CbState as *const core::ffi::c_void),
                Some(&mut cancel),
                COPYFILE_FLAGS(0),
            )
        };
        match r {
            Ok(()) => Ok(()),
            Err(_) if state.cancelled => {
                ctx.sub_bytes(state.last);
                Err(AppError::cancelled())
            }
            Err(e) => {
                ctx.sub_bytes(state.last);
                Err(AppError::io(std::io::Error::from(e), src))
            }
        }
    }
}
