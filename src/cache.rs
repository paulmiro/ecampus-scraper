use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path};
use std::time::UNIX_EPOCH;

use crate::utils::date::revision_timestamp;

/// Name of the cache file in the directory of a course.
pub(crate) const CACHE_FILE: &str = ".cache.toml";

/// What is known about the files downloaded into a course's directory.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Cache {
    /// By path relative to the course's directory, with `/` as separator
    #[serde(default)]
    files: BTreeMap<String, FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileEntry {
    /// Date of the file's last change on eCampus when it was downloaded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changed: Option<String>,
    /// Modification time of the downloaded file, in seconds since the Unix epoch
    modified: i64,
    size: u64,
}

/// What to do with a file that exists locally.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FileState {
    UpToDate,
    /// A newer version is on eCampus, and the local file is as it was downloaded
    Outdated,
    /// A newer version is on eCampus, but the local file may have been changed since its download
    OutdatedAndChanged,
}

impl Cache {
    /// The cache of the course directory `dir`, empty if there is none or it cannot be read.
    pub(crate) fn load(dir: &Path) -> Cache {
        let file = dir.join(CACHE_FILE);
        let Ok(text) = std::fs::read_to_string(&file) else {
            return Cache::default();
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("Ignoring unreadable {}: {}", file.display(), e);
            Cache::default()
        })
    }

    /// Saves the cache into the course directory `dir`, without entries of files that are gone.
    pub(crate) fn save(&mut self, dir: &Path) -> Result<()> {
        self.files.retain(|key, _| dir.join(key).is_file());

        let file = dir.join(CACHE_FILE);
        let text = toml::to_string(self).context("Could not serialize the cache")?;
        std::fs::write(&file, text).with_context(|| format!("Could not write {}", file.display()))
    }

    /// Remembers that `file` in the course directory `dir` was downloaded at the revision `changed`.
    pub(crate) fn record(&mut self, dir: &Path, file: &Path, changed: Option<String>) {
        if let (Some(key), Some((modified, size))) = (key(dir, file), stamp(file)) {
            self.files.insert(
                key,
                FileEntry {
                    changed,
                    modified,
                    size,
                },
            );
        }
    }

    /// Compares `file` in the course directory `dir` with its version on eCampus, `revision`.
    pub(crate) fn state(&self, dir: &Path, file: &Path, revision: &str) -> FileState {
        let entry = key(dir, file).and_then(|key| self.files.get(&key));
        let current = stamp(file);

        let outdated = match entry {
            Some(FileEntry {
                changed: Some(changed),
                ..
            }) => revision > changed.as_str(),
            // without the date it was downloaded at, the time of the download has to do
            _ => {
                let downloaded = entry
                    .map(|entry| entry.modified)
                    .or(current.map(|(modified, _)| modified));
                match (revision_timestamp(revision), downloaded) {
                    (Some(revision), Some(downloaded)) => revision > downloaded,
                    _ => false,
                }
            }
        };

        if !outdated {
            FileState::UpToDate
        } else if entry.is_some_and(|entry| Some((entry.modified, entry.size)) == current) {
            FileState::Outdated
        } else {
            FileState::OutdatedAndChanged
        }
    }
}

/// The key of `file` in the cache of the course directory `dir`.
fn key(dir: &Path, file: &Path) -> Option<String> {
    let parts = file
        .strip_prefix(dir)
        .ok()?
        .components()
        .map(|component| match component {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(parts.join("/"))
}

/// Modification time and size of `file`.
fn stamp(file: &Path) -> Option<(i64, u64)> {
    let metadata = std::fs::metadata(file).ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((i64::try_from(modified.as_secs()).ok()?, metadata.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn set_modified(file: &Path, secs: u64) {
        std::fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(
                SystemTime::UNIX_EPOCH
                    .checked_add(Duration::from_secs(secs))
                    .unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn detects_newer_versions_and_local_changes() {
        let dir = std::env::temp_dir().join(format!("ecampus-cache-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Slides")).unwrap();
        let file = dir.join("Slides").join("Lecture 1.pdf");
        std::fs::write(&file, "v1").unwrap();

        let mut cache = Cache::default();
        cache.record(&dir, &file, Some("2026-10-14 10:00".to_string()));
        cache.save(&dir).unwrap();
        let cache = Cache::load(&dir);

        assert_eq!(
            cache.state(&dir, &file, "2026-10-14 10:00"),
            FileState::UpToDate
        );
        assert_eq!(
            cache.state(&dir, &file, "2026-11-02 13:54"),
            FileState::Outdated
        );

        std::fs::write(&file, "v1 with notes").unwrap();
        assert_eq!(
            cache.state(&dir, &file, "2026-10-14 10:00"),
            FileState::UpToDate
        );
        assert_eq!(
            cache.state(&dir, &file, "2026-11-02 13:54"),
            FileState::OutdatedAndChanged
        );

        // files downloaded before there was a cache: their modification time is the download's
        let other = dir.join("Old.pdf");
        std::fs::write(&other, "old").unwrap();
        let downloaded = revision_timestamp("2026-10-20 12:00").unwrap();
        set_modified(&other, u64::try_from(downloaded).unwrap());
        assert_eq!(
            cache.state(&dir, &other, "2026-10-14 10:00"),
            FileState::UpToDate
        );
        assert_eq!(
            cache.state(&dir, &other, "2026-11-02 13:54"),
            FileState::OutdatedAndChanged
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
