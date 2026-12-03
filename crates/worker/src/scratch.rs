//! Local scratch space (D13): one directory per job under `{root}/jobs/{owner}`, removed on
//! success, on failure (when the [`JobDir`] is dropped) and on startup
//! ([`Scratch::sweep_on_start`], which touches only this owner's directories and reservations,
//! so two workers of one pool on one volume never sweep each other).
//!
//! Admission is a **reservation**, not only a check: a job may start only when the space left
//! for jobs covers its estimate ([`estimate`]). Pools run in separate containers on one shared
//! volume (`/scratch/video`, `/scratch/general`), so reservations are small files in a
//! directory shared by all pools (`{root}/../.reservations`), written and summed under an
//! exclusive file lock. Each holds the bytes reserved and the job's directory.
//!
//! The space left for jobs ([`headroom`]) is the smaller of `capacity − reserved by this pool`
//! and `free + written − min_free − reserved by every pool`: what running jobs already wrote is
//! part of their reservation and no longer part of the free space, so it is added back instead
//! of being counted twice (W-7). `min_free` (`SCRATCH_MIN_FREE_BYTES`) is a floor that jobs never
//! use, for whatever else lives on the disk (Postgres and its WAL when scratch shares the
//! database disk), so every pool counts against it. `capacity` (`SCRATCH_MAX_BYTES`) caps what
//! one worker's jobs use, even when the disk has more; each worker has its own.
//!
//! A job whose estimate exceeds [`Scratch::total`] (the capacity, or the whole disk less the
//! floor) can never run and fails permanently (`too_large_for_scratch`) instead of being
//! deferred forever (W-1).

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use domain::ids::JobId;
use fs2::FileExt;
use uuid::Uuid;

const JOBS_DIR: &str = "jobs";
const RESERVATIONS_DIR: &str = ".reservations";
const LOCK_FILE: &str = ".lock";

/// Scratch limits from the configuration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    /// `SCRATCH_MAX_BYTES`: jobs use at most this much.
    pub capacity: Option<u64>,
    /// `SCRATCH_MIN_FREE_BYTES`: jobs leave at least this much of the disk free.
    pub min_free: u64,
}

pub struct Scratch {
    root: PathBuf,
    jobs: PathBuf,
    limits: Limits,
    reservations: PathBuf,
    /// Prefix of this owner's reservation files (so a restart sweeps only its own).
    prefix: String,
}

fn sanitize(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(64)
        .collect();
    if s.is_empty() { "root".into() } else { s }
}

/// A reservation as read from the shared volume: `(reserved, written so far, held by this pool)`.
pub type Held = (u64, u64, bool);

/// Bytes a new job of this pool could reserve: the smaller of
/// - the pool's own room: `capacity` less what this pool's jobs reserved (each worker has its own
///   `SCRATCH_MAX_BYTES`), and
/// - the disk's room: `free + written − min_free` less what every pool reserved (the floor is the
///   disk's, so all pools count against it; what running jobs already wrote is part of their
///   reservation and no longer of the free space, so it is added back instead of counted twice).
pub fn headroom(free: u64, limits: Limits, entries: &[Held]) -> u64 {
    let (mut reserved, mut written, mut own) = (0u64, 0u64, 0u64);
    for (n, w, mine) in entries {
        reserved = reserved.saturating_add(*n);
        written = written.saturating_add((*w).min(*n));
        if *mine {
            own = own.saturating_add(*n);
        }
    }
    let disk = free
        .saturating_add(written)
        .saturating_sub(limits.min_free)
        .saturating_sub(reserved);
    limits
        .capacity
        .map_or(disk, |c| disk.min(c.saturating_sub(own)))
}

impl Scratch {
    /// Scratch under `root` (created if missing) for the owner named after `root`, with only a
    /// capacity cap. See [`Scratch::with_owner`].
    pub fn new(root: &Path, capacity: Option<u64>) -> io::Result<Scratch> {
        let owner = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "root".into());
        Scratch::with_owner(
            root,
            &owner,
            Limits {
                capacity,
                min_free: 0,
            },
        )
    }

    /// Scratch under `root` for the worker `owner` (its `WORKER_ID`).
    pub fn with_owner(root: &Path, owner: &str, limits: Limits) -> io::Result<Scratch> {
        let prefix = sanitize(owner);
        let jobs = root.join(JOBS_DIR).join(&prefix);
        std::fs::create_dir_all(&jobs)?;
        let shared = root.parent().unwrap_or(root);
        let reservations = shared.join(RESERVATIONS_DIR);
        std::fs::create_dir_all(&reservations)?;
        Ok(Scratch {
            root: root.to_path_buf(),
            jobs,
            limits,
            reservations,
            prefix,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Remove every job directory and reservation left by an earlier run of this owner (a crash
    /// or a killed container), and job directories of the layout before owners existed
    /// (`{root}/jobs/{job id}`). Returns how many entries were removed. Files beside `jobs/`
    /// and other owners' directories are kept.
    pub fn sweep_on_start(&self) -> io::Result<u64> {
        let mut removed = 0;
        for entry in std::fs::read_dir(&self.jobs)? {
            remove(&entry?.path())?;
            removed += 1;
        }
        for entry in std::fs::read_dir(self.root.join(JOBS_DIR))? {
            let entry = entry?;
            let legacy = Uuid::parse_str(&entry.file_name().to_string_lossy()).is_ok();
            if legacy {
                remove(&entry.path())?;
                removed += 1;
            }
        }
        let _lock = lock(&self.reservations)?;
        for entry in std::fs::read_dir(&self.reservations)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{}-", self.prefix)) {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(removed)
    }

    /// The most any one job can ever get: the capacity, or the disk's size less the floor.
    pub fn total(&self) -> io::Result<u64> {
        let disk = fs2::total_space(&self.root)?.saturating_sub(self.limits.min_free);
        Ok(self.limits.capacity.map_or(disk, |c| c.min(disk)))
    }

    /// Bytes a new job could reserve now.
    pub fn available(&self) -> io::Result<u64> {
        let _lock = lock(&self.reservations)?;
        self.headroom_locked(None)
    }

    fn headroom_locked(&self, except: Option<&Path>) -> io::Result<u64> {
        let entries = read_entries(&self.reservations, except, &self.root)?;
        let free = fs2::available_space(&self.root)?;
        Ok(headroom(free, self.limits, &entries))
    }

    /// Reserve `needed` bytes for `job`, or `None` when there is not enough room now. The
    /// reservation lasts until the returned guard is dropped.
    pub fn admit(&self, job: JobId, needed: u64) -> io::Result<Option<Reservation>> {
        let lock = lock(&self.reservations)?;
        if self.headroom_locked(None)? < needed {
            return Ok(None);
        }
        let path = self.reservations.join(format!("{}-{job}", self.prefix));
        let dir = self.jobs.join(job.to_string());
        write_entry(&path, needed, &dir)?;
        drop(lock);
        Ok(Some(Reservation {
            path,
            dir,
            reserved: std::sync::atomic::AtomicU64::new(needed),
            reservations: self.reservations.clone(),
            root: self.root.clone(),
            limits: self.limits,
            total: self.total()?,
        }))
    }

    /// A fresh, empty directory for `job`.
    pub fn job_dir(&self, job: JobId) -> io::Result<JobDir> {
        let path = self.jobs.join(job.to_string());
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir_all(&path)?;
        Ok(JobDir { path })
    }
}

/// A reservation file as found on the shared volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationEntry {
    /// The job it was made for (the last 36 characters of the file name).
    pub job: Uuid,
    pub path: PathBuf,
    /// The job directory it names (second line), when it has one.
    pub dir: Option<PathBuf>,
    pub age: std::time::Duration,
}

/// Every reservation under the shared `.reservations` directory next to `scratch_root`
/// (every owner's, not only this worker's).
pub fn reservation_entries(scratch_root: &Path) -> io::Result<Vec<ReservationEntry>> {
    let shared = scratch_root.parent().unwrap_or(scratch_root);
    let dir = shared.join(RESERVATIONS_DIR);
    let mut out = Vec::new();
    let read = match std::fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    for entry in read {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == LOCK_FILE || name.len() < 36 {
            continue;
        }
        let Some(job) = name
            .get(name.len() - 36..)
            .and_then(|t| Uuid::parse_str(t).ok())
        else {
            continue;
        };
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .unwrap_or_default();
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        let dir = text.lines().nth(1).map(|l| PathBuf::from(l.trim()));
        out.push(ReservationEntry {
            job,
            path: entry.path(),
            dir,
            age,
        });
    }
    Ok(out)
}

/// Remove the reservations (and the job directories they name, when inside `scratch_root` or
/// the job directory of another pool on the same volume) of
/// jobs that hold no live lease, older than `min_age`. A worker killed with a container id
/// that is never used again leaves its reservations behind, and every one shrinks the pool's
/// capacity until jobs defer for good (RACE-4); a live job's lease is the proof its owner
/// still runs it. Returns how many reservations were removed.
pub fn reclaim_orphans(
    scratch_root: &Path,
    entries: &[ReservationEntry],
    live: &std::collections::HashSet<Uuid>,
    min_age: std::time::Duration,
) -> io::Result<u64> {
    let shared = scratch_root.parent().unwrap_or(scratch_root);
    let _lock = lock(&shared.join(RESERVATIONS_DIR))?;
    let jobs_root = scratch_root.join(JOBS_DIR);
    let mut removed = 0;
    for e in entries {
        if live.contains(&e.job) || e.age < min_age {
            continue;
        }
        if let Some(dir) = &e.dir
            && ((dir.starts_with(&jobs_root) && dir != &jobs_root)
                || is_job_dir_of_a_pool(shared, dir, e.job))
        {
            let _ = std::fs::remove_dir_all(dir);
        }
        match std::fs::remove_file(&e.path) {
            Ok(()) => removed += 1,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(removed)
}

/// Whether `dir` is exactly `{shared}/{pool}/jobs/{owner}/{job}`: the job directory of some
/// pool on this volume (the pools share one reservations folder, so a worker meets the
/// reservations of every pool's dead owners). Nothing else qualifies: not a pool's `jobs`
/// folder, not an owner's folder, not any other folder of the volume.
fn is_job_dir_of_a_pool(shared: &Path, dir: &Path, job: Uuid) -> bool {
    use std::path::Component::Normal;
    let Ok(rel) = dir.strip_prefix(shared) else {
        return false;
    };
    let parts: Vec<_> = rel.components().collect();
    matches!(
        parts.as_slice(),
        [Normal(_pool), Normal(jobs), Normal(_owner), Normal(name)]
            if *jobs == JOBS_DIR && name.to_str() == Some(job.to_string().as_str())
    )
}

fn remove(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

fn lock(reservations: &Path) -> io::Result<std::fs::File> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(reservations.join(LOCK_FILE))?;
    f.lock_exclusive()?;
    Ok(f)
}

fn write_entry(path: &Path, needed: u64, dir: &Path) -> io::Result<()> {
    std::fs::write(path, format!("{needed}\n{}", dir.display()))
}

/// Every reservation (see [`Held`]), except the file `except`; `pool_root` is this pool's scratch
/// root, which tells its own job directories from another pool's.
fn read_entries(
    reservations: &Path,
    except: Option<&Path>,
    pool_root: &Path,
) -> io::Result<Vec<Held>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(reservations)? {
        let entry = entry?;
        if entry.file_name() == LOCK_FILE || except == Some(entry.path().as_path()) {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        let mut lines = text.lines();
        let needed = lines
            .next()
            .and_then(|l| l.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let dir = lines.next().map(|p| PathBuf::from(p.trim()));
        let written = dir.as_deref().map_or(0, dir_size);
        let own = dir.as_deref().is_some_and(|d| d.starts_with(pool_root));
        out.push((needed, written, own));
    }
    Ok(out)
}

/// Bytes of the files under `dir` (0 when it does not exist).
fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            match entry.metadata() {
                Ok(m) if m.is_dir() => stack.push(entry.path()),
                Ok(m) => total = total.saturating_add(m.len()),
                Err(_) => {}
            }
        }
    }
    total
}

/// Why a reservation could not grow.
#[derive(Debug, PartialEq, Eq)]
pub enum Grow {
    Grown,
    /// More than this scratch can ever hold.
    NeverFits,
    /// Not now: other jobs hold the space.
    NotNow,
}

/// Space held for a running job (a reservation file, removed when dropped).
#[derive(Debug)]
pub struct Reservation {
    path: PathBuf,
    dir: PathBuf,
    reserved: std::sync::atomic::AtomicU64,
    reservations: PathBuf,
    root: PathBuf,
    limits: Limits,
    total: u64,
}

impl Reservation {
    pub fn reserved(&self) -> u64 {
        self.reserved.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Raise the reservation to `needed` once the job knows more (the video pipeline after
    /// its probe). Shrinking never happens.
    pub fn grow_to(&self, needed: u64) -> io::Result<Grow> {
        if needed <= self.reserved() {
            return Ok(Grow::Grown);
        }
        if needed > self.total {
            return Ok(Grow::NeverFits);
        }
        let _lock = lock(&self.reservations)?;
        let entries = read_entries(&self.reservations, Some(&self.path), &self.root)?;
        let free = fs2::available_space(&self.root)?;
        // This job's own written bytes are part of the free space it already used.
        let own_written = dir_size(&self.dir).min(needed);
        let mut all = entries;
        all.push((0, own_written, true));
        if headroom(free, self.limits, &all) < needed {
            return Ok(Grow::NotNow);
        }
        write_entry(&self.path, needed, &self.dir)?;
        self.reserved
            .store(needed, std::sync::atomic::Ordering::SeqCst);
        Ok(Grow::Grown)
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.path.display(), error = %e, "could not remove scratch reservation");
        }
    }
}

/// A job's working directory; removed (with everything in it) when dropped.
#[derive(Debug)]
pub struct JobDir {
    path: PathBuf,
}

impl JobDir {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where the original is downloaded to.
    pub fn source(&self) -> PathBuf {
        self.path.join("source")
    }
}

impl Drop for JobDir {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.path)
            && e.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.path.display(), error = %e, "could not remove job directory");
        }
    }
}

/// Scratch estimates per job kind (W-1, W-2): what a job may write, original included.
pub mod estimate {
    use domain::media::{JobKind, MediaKind, SourceFormat};

    const MIB: u64 = 1024 * 1024;
    /// Headroom on top of every estimate (tool temporaries, logs).
    pub const MARGIN: u64 = 512 * MIB;
    /// Bytes per millisecond of the one proxy at its peak rate (5 Mbit/s is about 625 bytes, the
    /// 160 kbit/s audio and the container about 25 more): about 1 MB per second of video.
    const VIDEO_BYTES_PER_MS: u64 = 1_000;
    /// Sprite and poster.
    const VIDEO_STILLS: u64 = 64 * MIB;
    /// Bytes per pixel of the 16-bit RGBA intermediate TIFF of an EXR or PSD.
    const INTERMEDIATE_BYTES_PER_PIXEL: u64 = 8;
    /// A snapshot or poster job: one source copy (a video proxy, a model, a still) and one image.
    const RENDER_JOB: u64 = 2048 * MIB;

    /// The proxies, sprite and poster of a video of `duration_ms`.
    pub fn video_outputs(duration_ms: u64) -> u64 {
        duration_ms
            .saturating_mul(VIDEO_BYTES_PER_MS)
            .saturating_add(VIDEO_STILLS)
    }

    /// Scratch a job needs before it starts. `duration_ms` is known for a re-processed video;
    /// a first video run reserves the original and the margin, and its pipeline grows the
    /// reservation after the probe. Finals (and brief documents) are hashed while they stream
    /// and never stored. `max_pixels` is the EXR/PSD cap.
    pub fn needed(
        kind: JobKind,
        media: MediaKind,
        format: SourceFormat,
        size: u64,
        duration_ms: Option<u64>,
        max_pixels: u64,
    ) -> u64 {
        let image = |size: u64| match format {
            SourceFormat::Exr | SourceFormat::Psd => size
                .saturating_add(max_pixels.saturating_mul(INTERMEDIATE_BYTES_PER_PIXEL))
                .saturating_add(MARGIN),
            _ => size.saturating_add(MARGIN),
        };
        match kind {
            JobKind::ProcessFinal => MARGIN,
            JobKind::ProcessBrief if media == MediaKind::Image => image(size),
            JobKind::ProcessBrief => MARGIN,
            JobKind::ProcessImage => image(size),
            // The original, at most two stages of one variant and both results.
            JobKind::ProcessModel => size.saturating_mul(4).saturating_add(MARGIN),
            JobKind::ProcessVideo => size
                .saturating_add(duration_ms.map_or(0, video_outputs))
                .saturating_add(MARGIN),
            // One copy of the source it renders (the video's 1080p or 720p proxy, a
            // `glb_web`, an `image_review`) and its one image; the job grows the reservation for bigger ones.
            JobKind::RenderModelPoster | JobKind::CommentSnapshot => RENDER_JOB,
            JobKind::ExpireUploads | JobKind::GcObjects => MARGIN,
            // Plan 8 H3: one HTML document and its PDF.
            JobKind::DecisionExportPdf => MARGIN,
        }
    }

    /// Whether the job keeps the original in scratch (finals and brief documents are only
    /// hashed on the way).
    pub fn stores_source(kind: JobKind, media: MediaKind) -> bool {
        match kind {
            JobKind::ProcessFinal => false,
            JobKind::ProcessBrief => media == MediaKind::Image,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cap_is_per_pool_and_the_floor_counts_every_pool() {
        let shared = tempfile::tempdir().unwrap();
        let video = Scratch::new(&shared.path().join("video"), Some(1000)).unwrap();
        let general = Scratch::new(&shared.path().join("general"), Some(1000)).unwrap();
        let a = video.admit(JobId::new(), 700).unwrap().expect("fits");
        // Each worker has its own SCRATCH_MAX_BYTES: the other pool's 700 do not count against it.
        let b = general
            .admit(JobId::new(), 700)
            .unwrap()
            .expect("the general cap is its own");
        assert!(
            general.admit(JobId::new(), 400).unwrap().is_none(),
            "its own 700 and 400 are over its own 1000"
        );
        drop(a);
        assert!(general.admit(JobId::new(), 300).unwrap().is_some());
        drop(b);
        // A restart of one pool sweeps only its own reservations.
        let _c = general.admit(JobId::new(), 900).unwrap().unwrap();
        let d = Scratch::new(&shared.path().join("video"), Some(1000)).unwrap();
        d.sweep_on_start().unwrap();
        assert!(video.admit(JobId::new(), 200).unwrap().is_some());
        assert!(
            general.admit(JobId::new(), 200).unwrap().is_none(),
            "900 held, cap 1000"
        );
    }

    #[test]
    fn headroom_counts_written_bytes_once_and_keeps_the_floor() {
        let none = Limits::default();
        // Entries: (reserved, written so far, held by this pool).
        // 10 free, a job reserved 8 and already wrote 6 of them: 16 in all, 8 still held.
        assert_eq!(headroom(10, none, &[(8, 6, true)]), 8);
        // Written beyond the reservation does not count as reserved space.
        assert_eq!(headroom(10, none, &[(8, 20, true)]), 10);
        let floor = Limits {
            capacity: None,
            min_free: 4,
        };
        assert_eq!(headroom(10, floor, &[]), 6);
        assert_eq!(headroom(3, floor, &[]), 0);
        let capped = Limits {
            capacity: Some(5),
            min_free: 0,
        };
        assert_eq!(headroom(10, capped, &[(2, 2, true)]), 3);
        // The cap counts this pool's reservations only; the floor counts every pool's.
        assert_eq!(
            headroom(100, capped, &[(4, 0, false)]),
            5,
            "other pool, own cap"
        );
        assert_eq!(headroom(100, capped, &[(4, 0, false), (2, 0, true)]), 3);
        assert_eq!(
            headroom(10, floor, &[(4, 0, false)]),
            2,
            "floor 4 + other pool's 4 of 10"
        );
    }

    #[test]
    fn owners_sweep_only_their_own_directories() {
        let shared = tempfile::tempdir().unwrap();
        let root = shared.path().join("general");
        let a = Scratch::with_owner(&root, "worker-a", Limits::default()).unwrap();
        let b = Scratch::with_owner(&root, "worker-b", Limits::default()).unwrap();
        let (ja, jb) = (JobId::new(), JobId::new());
        let da = a.job_dir(ja).unwrap();
        let db = b.job_dir(jb).unwrap();
        let _ra = a.admit(ja, 10).unwrap().unwrap();
        let rb = b.admit(jb, 10).unwrap().unwrap();
        let (pa, pb) = (da.path().to_path_buf(), db.path().to_path_buf());
        std::mem::forget(da);
        std::mem::forget(db);
        std::mem::forget(rb);
        // A directory of the layout before owners: swept by whoever starts.
        let legacy = root.join("jobs").join(JobId::new().to_string());
        std::fs::create_dir_all(&legacy).unwrap();

        let b2 = Scratch::with_owner(&root, "worker-b", Limits::default()).unwrap();
        assert_eq!(b2.sweep_on_start().unwrap(), 2);
        assert!(pa.exists(), "worker-a's running job is untouched");
        assert!(!pb.exists());
        assert!(!legacy.exists());
        let left: Vec<String> = std::fs::read_dir(shared.path().join(".reservations"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != ".lock")
            .collect();
        assert_eq!(left.len(), 1);
        assert!(left[0].starts_with("worker_a-"), "{left:?}");
    }

    #[test]
    fn reservations_grow_or_say_why_not() {
        let shared = tempfile::tempdir().unwrap();
        let s = Scratch::new(&shared.path().join("video"), Some(1000)).unwrap();
        let r = s.admit(JobId::new(), 100).unwrap().unwrap();
        assert_eq!(r.grow_to(600).unwrap(), Grow::Grown);
        assert_eq!(r.reserved(), 600);
        let other = s.admit(JobId::new(), 300).unwrap().unwrap();
        assert_eq!(r.grow_to(800).unwrap(), Grow::NotNow);
        assert_eq!(r.grow_to(1001).unwrap(), Grow::NeverFits);
        drop(other);
        assert_eq!(r.grow_to(800).unwrap(), Grow::Grown);
        assert_eq!(s.total().unwrap(), 1000);
    }

    #[test]
    fn estimates_per_kind() {
        use domain::media::{JobKind as K, MediaKind as M, SourceFormat as F};
        let gib = 1024 * 1024 * 1024;
        let m = estimate::MARGIN;
        assert_eq!(
            estimate::needed(K::ProcessFinal, M::Video, F::Mov, 10 * gib, None, 0),
            m
        );
        assert_eq!(
            estimate::needed(K::ProcessBrief, M::Document, F::Pdf, gib, None, 0),
            m
        );
        assert_eq!(
            estimate::needed(K::ProcessImage, M::Image, F::Jpeg, 100, None, 0),
            100 + m
        );
        assert_eq!(
            estimate::needed(K::ProcessImage, M::Image, F::Exr, 100, None, 1000),
            100 + 8000 + m
        );
        // A one-minute video: about 60 MB of proxy (one 1080p copy) on top of the original.
        let one_minute = estimate::needed(K::ProcessVideo, M::Video, F::Mov, gib, Some(60_000), 0);
        assert_eq!(one_minute, gib + 60_000_000 + 64 * 1024 * 1024 + m);
        // Small-server I3: a 2 GiB, 60 minute film fits a worker's 12 GiB of scratch (2 GiB
        // original + 3.6 GB of proxy + stills + margin is about 6 GiB).
        let film = estimate::needed(
            K::ProcessVideo,
            M::Video,
            F::Mov,
            2 * gib,
            Some(3_600_000),
            0,
        );
        assert!(film < 12 * gib, "{film}");
        assert!(film > 5 * gib, "the estimate is not a token amount: {film}");
        assert_eq!(
            estimate::needed(K::ProcessVideo, M::Video, F::Mov, gib, None, 0),
            gib + m
        );
        assert!(!estimate::stores_source(K::ProcessFinal, M::Video));
        assert!(!estimate::stores_source(K::ProcessBrief, M::Document));
        assert!(estimate::stores_source(K::ProcessBrief, M::Image));
        assert!(estimate::stores_source(K::ProcessVideo, M::Video));
    }

    #[test]
    fn reservations_of_dead_owners_are_reclaimed_live_ones_kept() {
        // RACE-4: a killed container's reservation must not shrink the pool for ever.
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("general");
        // A fixed cap, so the numbers do not depend on the real disk's free space (which other
        // processes change between two reads).
        let limits = Limits {
            capacity: Some(10_000),
            min_free: 0,
        };
        let dead_owner = Scratch::with_owner(&root, "old-container-id", limits).unwrap();
        let live_owner = Scratch::with_owner(&root, "worker-general", limits).unwrap();
        let (dead_job, live_job) = (JobId::new(), JobId::new());
        let dead = dead_owner.admit(dead_job, 1000).unwrap().unwrap();
        let dead_dir = dead_owner.job_dir(dead_job).unwrap();
        std::fs::write(dead_dir.path().join("source"), b"x").unwrap();
        let live = live_owner.admit(live_job, 500).unwrap().unwrap();
        // The dead owner's guard is never dropped (the process was killed).
        std::mem::forget(dead);
        std::mem::forget(dead_dir);
        let before = live_owner.available().unwrap();

        let entries = reservation_entries(&root).unwrap();
        assert_eq!(entries.len(), 2);
        let alive: std::collections::HashSet<Uuid> = [live_job.as_uuid()].into();
        // Too young to judge: nothing is removed.
        assert_eq!(
            reclaim_orphans(
                &root,
                &entries,
                &alive,
                std::time::Duration::from_secs(3600)
            )
            .unwrap(),
            0
        );
        let removed = reclaim_orphans(&root, &entries, &alive, std::time::Duration::ZERO).unwrap();
        assert_eq!(removed, 1);
        // The dead owner's 1000 reserved bytes are back in the pool.
        assert_eq!(live_owner.available().unwrap(), before + 1000);
        assert!(
            !root
                .join("jobs")
                .join("old_container_id")
                .join(dead_job.to_string())
                .exists()
        );
        assert_eq!(reservation_entries(&root).unwrap().len(), 1);
        drop(live);
    }

    #[test]
    fn a_dead_owners_job_directory_in_another_pool_goes_too() {
        // RACE-4 (NEW-2): the pools share one volume and one reservations folder, so the pool
        // that reclaims also meets reservations of the other pool's dead owners; their job
        // directories go as well, nothing else does.
        let tmp = tempfile::tempdir().unwrap();
        let (general, video) = (tmp.path().join("general"), tmp.path().join("video"));
        let limits = Limits {
            capacity: Some(10_000),
            min_free: 0,
        };
        let dead_owner = Scratch::with_owner(&video, "old-video-container", limits).unwrap();
        let live_owner = Scratch::with_owner(&video, "worker-video", limits).unwrap();
        let mine = Scratch::with_owner(&general, "worker-general", limits).unwrap();
        let (dead_job, live_job, odd_job) = (JobId::new(), JobId::new(), JobId::new());
        let dead = dead_owner.admit(dead_job, 1000).unwrap().unwrap();
        let dead_dir = dead_owner.job_dir(dead_job).unwrap();
        std::fs::write(dead_dir.path().join("source"), b"x").unwrap();
        let live = live_owner.admit(live_job, 500).unwrap().unwrap();
        let live_dir = live_owner.job_dir(live_job).unwrap();
        // A reservation that names a folder which is not a job directory (the render's shared
        // folder, say) loses its reservation only.
        let other = tmp.path().join("render-shared");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("keep"), b"x").unwrap();
        let odd = dead_owner.admit(odd_job, 100).unwrap().unwrap();
        std::fs::write(
            tmp.path()
                .join(".reservations")
                .join(format!("old_video_container-{odd_job}")),
            format!(
                "100
{}",
                other.display()
            ),
        )
        .unwrap();
        std::mem::forget(dead);
        std::mem::forget(dead_dir);
        std::mem::forget(odd);

        let entries = reservation_entries(&general).unwrap();
        let alive: std::collections::HashSet<Uuid> = [live_job.as_uuid()].into();
        let removed =
            reclaim_orphans(&general, &entries, &alive, std::time::Duration::ZERO).unwrap();
        assert_eq!(removed, 2);
        assert!(
            !video
                .join("jobs")
                .join("old_video_container")
                .join(dead_job.to_string())
                .exists(),
            "the dead owner's job directory is removed"
        );
        assert!(live_dir.path().exists(), "a live owner's directory stays");
        assert!(other.join("keep").exists(), "other folders stay");
        drop((live, mine));
    }
}
