//! Host-only progress. The file lock is the source of liveness, even if a
//! process dies without removing its marker. Never publish prompts or output.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{fs, os::unix::fs::FileExt, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "lowercase")]
pub enum ScanPhase {
    Preparing,
    Planning,
    Analyst,
    Verifier,
    Reviewing { agent: usize, agents: usize },
    Finishing,
    Prices,
    Insights,
    Briefing,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StudyPhase {
    Preparing,
    Turn,
    Review,
    Saving,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Work {
    Collect {
        task: String,
    },
    Scan {
        #[serde(flatten)]
        phase: ScanPhase,
        mandate: Option<String>,
    },
    Study {
        phase: StudyPhase,
        agents: u32,
        rounds: u32,
        completed: u32,
    },
}

impl Work {
    fn prefix(&self) -> &'static str {
        match self {
            Self::Collect { .. } => "collect-",
            Self::Scan { .. } => "scan-",
            Self::Study { .. } => "study-",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Job {
    #[serde(flatten)]
    pub(crate) work: Work,
    #[serde(skip_serializing_if = "Option::is_none")]
    helper: Option<usize>,
}

pub struct Marker {
    file: tempfile::NamedTempFile,
    job: Job,
}

// One small, padded write in place. Renaming would leave the lock on the
// previous inode. A missing or unreadable payload still counts as active.
const SIZE: usize = 512;

impl Marker {
    pub fn start(work: Work) -> Result<Self> {
        Self::create(&crate::state().join("activity"), work)
    }

    fn create(dir: &Path, work: Work) -> Result<Self> {
        let file = tempfile::Builder::new()
            .prefix(work.prefix())
            .tempfile_in(dir)?;
        let marker = Self {
            file,
            job: Job { work, helper: None },
        };
        marker.publish();
        marker.file.as_file().lock()?;
        Ok(marker)
    }

    pub fn update(&mut self, work: Work) {
        self.job.work = work;
        self.publish();
    }

    // Only the duration of a helper model request is observable on the host.
    pub fn helper<T>(&mut self, number: usize, request: impl FnOnce() -> T) -> T {
        self.job.helper = Some(number);
        self.publish();
        let result = request();
        self.job.helper = None;
        self.publish();
        result
    }

    fn publish(&self) {
        let mut record = [b' '; SIZE];
        if serde_json::to_writer(&mut record[..], &self.job).is_err() {
            record.fill(b' ');
        }
        // Progress reporting must never interrupt a scan or study.
        let _ = self.file.as_file().write_all_at(&record, 0);
    }
}

#[derive(Default)]
pub struct Active {
    pub collectors: usize,
    pub scans: usize,
    pub study: bool,
    pub jobs: Vec<Job>,
}

pub fn snapshot(dir: &Path) -> Result<Active> {
    let mut active = Active::default();
    if !dir.try_exists()? {
        return Ok(active);
    }
    let mut entries = fs::read_dir(dir)?.flatten().collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(file) = fs::File::open(entry.path()) else {
            continue;
        };
        if !matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock)) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("collect-") {
            active.collectors += 1;
        } else if name.starts_with("study-") {
            active.study = true;
        } else if name.starts_with("scan-") {
            active.scans += 1;
        } else {
            continue;
        }
        let mut record = [0; SIZE];
        if let Ok(n) = file.read_at(&mut record, 0)
            && let Ok(job) = serde_json::from_slice::<Job>(&record[..n])
            && name.starts_with(job.work.prefix())
        {
            active.jobs.push(job);
        }
    }
    Ok(active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn progress_follows_the_lock_and_helper_lifetime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let study = |phase, completed| Work::Study {
            phase,
            agents: 3,
            rounds: 2,
            completed,
        };
        let mut active = Marker::create(path, study(StudyPhase::Preparing, 0))?;
        let jobs = || json!(snapshot(path).unwrap().jobs);
        assert_eq!(jobs()[0]["phase"], "preparing");
        active.update(study(StudyPhase::Turn, 4));
        let result: Result<()> = active.helper(2, || {
            assert_eq!(jobs(), json!([{"kind":"study","agents":3,"rounds":2,"completed":4,"phase":"turn","helper":2}]));
            anyhow::bail!("model request failed")
        });
        assert!(result.is_err());
        assert!(jobs()[0].get("helper").is_none());
        active.update(study(StudyPhase::Review, 6));
        assert_eq!(jobs()[0]["phase"], "review");
        let copy = path.join("study-orphan");
        fs::copy(active.file.path(), &copy)?;
        assert_eq!(jobs().as_array().unwrap().len(), 1);
        drop(active);
        assert!(!snapshot(path)?.study);
        assert_eq!(jobs(), json!([]));
        Ok(())
    }

    #[test]
    fn concurrent_jobs_count_old_markers_without_forwarding_unknown_fields() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let _collect = Marker::create(
            path,
            Work::Collect {
                task: "stocks".to_owned(),
            },
        )?;
        let mut scan = Marker::create(
            path,
            Work::Scan {
                phase: ScanPhase::Verifier,
                mandate: Some("default".into()),
            },
        )?;
        scan.update(Work::Scan {
            phase: ScanPhase::Reviewing {
                agent: 2,
                agents: 3,
            },
            mandate: None,
        });
        let jobs = json!(snapshot(path)?.jobs);
        assert_eq!(
            jobs[1],
            json!({"kind":"scan","phase":"reviewing","agent":2,"agents":3,"mandate":null})
        );
        let old = fs::File::create(path.join("collect-legacy"))?;
        old.lock()?;
        let extra = path.join("scan-extra");
        fs::write(
            &extra,
            r#"{"kind":"scan","phase":"analyst","mandate":null,"prompt":"private"}"#,
        )?;
        let extra = fs::File::open(extra)?;
        extra.lock()?;
        let active = snapshot(path)?;
        assert_eq!((active.collectors, active.scans), (2, 2));
        assert_eq!(active.jobs.len(), 3);
        assert!(!json!(active.jobs).to_string().contains("private"));
        // Parallel tests can briefly inherit these file descriptions at fork.
        // Release the test locks explicitly before checking inactive markers.
        extra.unlock()?;
        old.unlock()?;
        let active = snapshot(path)?;
        assert_eq!((active.collectors, active.scans), (1, 1));
        Ok(())
    }
}
