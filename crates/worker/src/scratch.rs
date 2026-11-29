//! Local scratch space (D13): one directory per job under `{root}/jobs`, removed on success,
//! on failure (when the [`JobDir`] is dropped) and on startup ([`Scratch::sweep_on_start`]).
//!
//! Admission is a **reservation**, not only a check: a job may start only when free space minus
//! what running jobs have reserved covers `scratch_needed(size)`. Pools run in separate
//! containers on one shared volume (`/scratch/video`, `/scratch/general`), so reservations are
//! small files in a directory shared by all pools (`{root}/../.reservations`), written and
//! summed under an exclusive file lock. An optional capacity cap (`SCRATCH_MAX_BYTES`) limits
//! the space this worker uses even when the disk has more.

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};

use domain::ids::JobId;
use fs2::FileExt;

const JOBS_DIR: &str = "jobs";
const RESERVATIONS_DIR: &str = ".reservations";
const LOCK_FILE: &str = ".lock";

pub struct Scratch {
    root: PathBuf,
    capacity: Option<u64>,
    reservations: PathBuf,
    /// Prefix of this root's reservation files (so a restart sweeps only its own).
    prefix: String,
}

impl Scratch {
    /// Scratch under `root` (created if missing). `capacity`: use at most this many bytes.
    pub fn new(root: &Path, capacity: Option<u64>) -> io::Result<Scratch> {
        std::fs::create_dir_all(root.join(JOBS_DIR))?;
        let shared = root.parent().unwrap_or(root);
        let reservations = shared.join(RESERVATIONS_DIR);
        std::fs::create_dir_all(&reservations)?;
        let prefix: String = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "root".into())
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        Ok(Scratch {
            root: root.to_path_buf(),
            capacity,
            reservations,
            prefix,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Remove every job directory and reservation left by an earlier run of this root (a crash
    /// or a killed container). Returns how many job entries were removed. Files beside `jobs/`
    /// are kept.
    pub fn sweep_on_start(&self) -> io::Result<u64> {
        let jobs = self.root.join(JOBS_DIR);
        let mut removed = 0;
        for entry in std::fs::read_dir(&jobs)? {
            let path = entry?.path();
            if path.is_dir() {
                std::fs::remove_dir_all(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
            removed += 1;
        }
        let _lock = self.lock()?;
        for entry in std::fs::read_dir(&self.reservations)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{}-", self.prefix)) {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(removed)
    }

    fn lock(&self) -> io::Result<std::fs::File> {
        let f = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.reservations.join(LOCK_FILE))?;
        f.lock_exclusive()?;
        Ok(f)
    }

    fn reserved_total(&self) -> io::Result<u64> {
        let mut total = 0u64;
        for entry in std::fs::read_dir(&self.reservations)? {
            let entry = entry?;
            if entry.file_name() == LOCK_FILE {
                continue;
            }
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            total = total.saturating_add(text.trim().parse::<u64>().unwrap_or(0));
        }
        Ok(total)
    }

    fn limit(&self) -> io::Result<u64> {
        let free = fs2::available_space(&self.root)?;
        Ok(self.capacity.map_or(free, |cap| cap.min(free)))
    }

    /// Bytes a new job could reserve now.
    pub fn available(&self) -> io::Result<u64> {
        let _lock = self.lock()?;
        Ok(self.limit()?.saturating_sub(self.reserved_total()?))
    }

    /// Reserve `needed` bytes for `job`, or `None` when there is not enough room. The
    /// reservation lasts until the returned guard is dropped.
    pub fn admit(&self, job: JobId, needed: u64) -> io::Result<Option<Reservation>> {
        let lock = self.lock()?;
        let available = self.limit()?.saturating_sub(self.reserved_total()?);
        if available < needed {
            return Ok(None);
        }
        let path = self.reservations.join(format!("{}-{job}", self.prefix));
        std::fs::write(&path, needed.to_string())?;
        drop(lock);
        Ok(Some(Reservation { path }))
    }

    /// A fresh, empty directory for `job`.
    pub fn job_dir(&self, job: JobId) -> io::Result<JobDir> {
        let path = self.root.join(JOBS_DIR).join(job.to_string());
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir_all(&path)?;
        Ok(JobDir { path })
    }
}

/// Space held for a running job (a reservation file, removed when dropped).
#[derive(Debug)]
pub struct Reservation {
    path: PathBuf,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_are_shared_between_pools_and_released_on_drop() {
        let shared = tempfile::tempdir().unwrap();
        let video = Scratch::new(&shared.path().join("video"), Some(1000)).unwrap();
        let general = Scratch::new(&shared.path().join("general"), Some(1000)).unwrap();
        let a = video.admit(JobId::new(), 700).unwrap().expect("fits");
        assert!(
            general.admit(JobId::new(), 400).unwrap().is_none(),
            "the other pool's 700 count"
        );
        let b = general.admit(JobId::new(), 300).unwrap().expect("fits");
        drop(a);
        assert!(general.admit(JobId::new(), 600).unwrap().is_some());
        drop(b);
        // A restart of one pool sweeps only its own reservations.
        let _c = general.admit(JobId::new(), 900).unwrap().unwrap();
        let _d = Scratch::new(&shared.path().join("video"), Some(1000)).unwrap();
        _d.sweep_on_start().unwrap();
        assert!(video.admit(JobId::new(), 200).unwrap().is_none());
    }
}
