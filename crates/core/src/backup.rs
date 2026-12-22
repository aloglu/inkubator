//! Backups: one zip file holding the collection and its photos.
//!
//! ```text
//! manifest.json          what the backup holds and when it was made
//! inkubator.json         the collection
//! images/<section>/...   every photo the collection references
//! replaced-photos/...    retired photos, when "keep replaced photos" is on
//! ```
//!
//! Restoring checks everything before touching the current data: archive size
//! and entry limits, safe paths, the collection's format and validity, and that
//! every referenced photo is present (except photos the manifest says were
//! already gone). A photo that can't be read was damaged before the backup was
//! made: the zip's own checksums catch later damage. It is restored as it is and
//! reported. The current state is saved as a backup first, so a restore can
//! always be undone.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::commands::referenced_images;
use crate::model::{BackupFrequency, Timestamp, SCHEMA_VERSION};
use crate::photos::{self, section_of};
use crate::storage::{
    parse_collection, revision_of, Loaded, Store, StoreError, COLLECTION_FILE, RESTORE_PREFIX,
    STAGED_INFIX,
};

pub const MAX_BACKUP_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_EXPANDED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 20_000;
const MANIFEST_FILE: &str = "manifest.json";
const MANIFEST_KIND: &str = "inkubator-backup";
const REPLACED_DIR: &str = "replaced-photos";
/// The photos from before a restore, while the new ones take their place. The
/// rest of the name is the revision of the collection being restored.
const OLD_IMAGES_PREFIX: &str = ".images-before-";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("the backup is larger than {} MB", MAX_BACKUP_BYTES / (1024 * 1024))]
    TooLarge,
    #[error("the backup holds too many files or expands too large")]
    TooManyEntries,
    #[error("this is not an Inkubator backup")]
    NotABackup,
    #[error("this backup is from Inkubator 2.x; use the 2.x import instead")]
    FromVersion2,
    #[error("the backup contains an unsafe or unexpected file: {0}")]
    UnexpectedEntry(String),
    #[error("the backup is missing photo {0}")]
    MissingPhoto(String),
    #[error("the backup file is damaged: {0}")]
    Damaged(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

type Result<T> = std::result::Result<T, BackupError>;

fn io_error<'a>(
    action: &'static str,
    path: &'a Path,
) -> impl FnOnce(io::Error) -> BackupError + 'a {
    move |source| {
        BackupError::Store(StoreError::Io {
            action,
            path: path.to_path_buf(),
            source,
        })
    }
}

fn zip_error(error: zip::result::ZipError) -> BackupError {
    BackupError::Damaged(error.to_string())
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub kind: String,
    pub schema_version: u32,
    pub app_version: String,
    pub created_at: Timestamp,
    /// Why the backup was made: "manual", "scheduled", "before-restore".
    pub reason: String,
    pub pens: usize,
    pub inks: usize,
    pub swatches: usize,
    pub photos: usize,
    /// Photos the collection names that could not be read when this was made.
    /// The rest is still worth keeping, so they do not stop a backup.
    #[serde(default)]
    pub missing_photos: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
/// A backup file found in the scheduled-backups folder.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BackupFile {
    pub file_name: String,
    pub created_at: Timestamp,
    pub bytes: u64,
}

fn frequency_ms(frequency: BackupFrequency) -> Option<i64> {
    match frequency {
        BackupFrequency::Off => None,
        BackupFrequency::Daily => Some(DAY_MS),
        BackupFrequency::Weekly => Some(7 * DAY_MS),
        BackupFrequency::Monthly => Some(30 * DAY_MS),
    }
}

/// What [`Store::restore_backup`] put in place.
#[derive(Clone, Debug, PartialEq)]
pub struct Restored {
    pub loaded: Loaded,
    /// Photos in the backup that can't be read, restored as they were.
    pub damaged_photos: Vec<String>,
}

/// Year, month and day (UTC) of a timestamp.
pub fn civil_date(at: Timestamp) -> (i64, u8, u8) {
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = at.div_euclid(DAY_MS) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month as u8, day as u8)
}

/// A timestamp as zip files store it (UTC; zip has no time zones).
fn zip_time(at: Timestamp) -> DateTime {
    let (year, month, day) = civil_date(at);
    let seconds = at.rem_euclid(DAY_MS) / 1000;
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    // Zip starts at 1980; a clock set earlier gives its first day.
    u16::try_from(year)
        .ok()
        .and_then(|year| {
            DateTime::from_date_and_time(year, month, day, hour as u8, minute as u8, second as u8)
                .ok()
        })
        .unwrap_or_default()
}

/// Scheduled backups are named `auto-<milliseconds>.zip`.
fn auto_backup_time(file_name: &str) -> Option<Timestamp> {
    file_name
        .strip_prefix("auto-")?
        .strip_suffix(".zip")?
        .parse()
        .ok()
}

impl Store {
    fn auto_backups_dir(&self) -> PathBuf {
        self.backups_dir().join("auto")
    }

    /// Writes a backup of the current collection to `destination`.
    pub fn write_backup(
        &self,
        destination: &Path,
        reason: &str,
        app_version: &str,
        now: Timestamp,
    ) -> Result<Manifest> {
        let _lock = self.lock();
        self.write_backup_unlocked(destination, reason, app_version, now)
    }

    fn write_backup_unlocked(
        &self,
        destination: &Path,
        reason: &str,
        app_version: &str,
        now: Timestamp,
    ) -> Result<Manifest> {
        let Loaded { collection, .. } = self.load_unlocked()?;
        let mut manifest = Manifest {
            kind: MANIFEST_KIND.to_string(),
            schema_version: SCHEMA_VERSION,
            app_version: app_version.to_string(),
            created_at: now,
            reason: reason.to_string(),
            pens: collection.pens.len(),
            inks: collection.inks.len(),
            swatches: collection.swatches.len(),
            photos: 0,
            missing_photos: Vec::new(),
        };

        let parent = destination.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(io_error("could not create", parent))?;
        let staged = parent.join(format!(
            ".{}{STAGED_INFIX}{}",
            destination
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("backup.zip"),
            uuid::Uuid::new_v4().simple()
        ));

        let result = (|| -> Result<()> {
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staged)
                .map_err(io_error("could not create", &staged))?;
            let mut zip = ZipWriter::new(file);
            let options = SimpleFileOptions::default().last_modified_time(zip_time(now));
            let deflated = options.compression_method(CompressionMethod::Deflated);
            // Photos are already compressed.
            let stored = options.compression_method(CompressionMethod::Stored);

            zip.start_file(COLLECTION_FILE, deflated)
                .map_err(zip_error)?;
            zip.write_all(&serde_json::to_vec_pretty(&collection).expect("collection serializes"))
                .map_err(io_error("could not write", &staged))?;

            let mut photos: Vec<_> = referenced_images(&collection).into_iter().collect();
            photos.sort();
            for photo in photos {
                let bytes = self
                    .photo_file(&photo)
                    .ok()
                    .and_then(|path| fs::read(path).ok());
                let Some(bytes) = bytes else {
                    manifest.missing_photos.push(photo);
                    continue;
                };
                manifest.photos += 1;
                zip.start_file(format!("images/{photo}"), stored)
                    .map_err(zip_error)?;
                zip.write_all(&bytes)
                    .map_err(io_error("could not write", &staged))?;
            }

            if collection.settings.backups.keep_replaced_photos {
                let replaced = self.root().join(REPLACED_DIR);
                for relative in walk_files(&replaced)? {
                    let bytes = fs::read(replaced.join(&relative))
                        .map_err(io_error("could not read", &replaced))?;
                    zip.start_file(format!("{REPLACED_DIR}/{relative}"), stored)
                        .map_err(zip_error)?;
                    zip.write_all(&bytes)
                        .map_err(io_error("could not write", &staged))?;
                }
            }

            zip.start_file(MANIFEST_FILE, deflated).map_err(zip_error)?;
            zip.write_all(&serde_json::to_vec_pretty(&manifest).expect("manifest serializes"))
                .map_err(io_error("could not write", &staged))?;

            let file = zip.finish().map_err(zip_error)?;
            file.sync_all()
                .map_err(io_error("could not sync", &staged))?;
            drop(file);
            fs::rename(&staged, destination).map_err(io_error("could not save", destination))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&staged);
        }
        result.map(|()| manifest)
    }

    /// Scheduled backups, newest first.
    pub fn auto_backups(&self) -> Result<Vec<BackupFile>> {
        let dir = self.auto_backups_dir();
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).map_err(io_error("could not list", &dir))? {
            let entry = entry.map_err(io_error("could not list", &dir))?;
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(created_at) = auto_backup_time(&name) else {
                continue;
            };
            let meta = entry
                .metadata()
                .map_err(io_error("could not inspect", &dir))?;
            if meta.is_file() {
                out.push(BackupFile {
                    file_name: name,
                    created_at,
                    bytes: meta.len(),
                });
            }
        }
        out.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        Ok(out)
    }

    /// Makes a scheduled backup if the backup frequency says one is due, then
    /// deletes the oldest beyond the number to keep. Returns the new backup.
    pub fn auto_backup_if_due(
        &self,
        app_version: &str,
        now: Timestamp,
    ) -> Result<Option<BackupFile>> {
        let _lock = self.lock();
        let settings = self.load_unlocked()?.collection.settings.backups;
        let Some(interval) = frequency_ms(settings.frequency) else {
            return Ok(None);
        };
        if !self.collection_path().exists() {
            return Ok(None);
        }
        let existing = self.auto_backups()?;
        if existing
            .first()
            .is_some_and(|latest| now - latest.created_at < interval)
        {
            return Ok(None);
        }
        let name = format!("auto-{now}.zip");
        let path = self.auto_backups_dir().join(&name);
        self.write_backup_unlocked(&path, "scheduled", app_version, now)?;
        for old in self.auto_backups()?.iter().skip(settings.keep as usize) {
            let _ = fs::remove_file(self.auto_backups_dir().join(&old.file_name));
        }
        let bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Ok(Some(BackupFile {
            file_name: name,
            created_at: now,
            bytes,
        }))
    }

    /// Replaces the current collection and photos with those in the backup at
    /// `zip_path`. The current state is first saved as a scheduled backup named
    /// with reason "before-restore".
    pub fn restore_backup(
        &self,
        zip_path: &Path,
        expected_revision: &str,
        app_version: &str,
        now: Timestamp,
    ) -> Result<Restored> {
        let stage = self
            .root()
            .join(format!("{RESTORE_PREFIX}{}", uuid::Uuid::new_v4().simple()));
        let result = self.restore_from_stage(zip_path, &stage, expected_revision, app_version, now);
        let _ = fs::remove_dir_all(&stage);
        result
    }

    fn restore_from_stage(
        &self,
        zip_path: &Path,
        stage: &Path,
        expected_revision: &str,
        app_version: &str,
        now: Timestamp,
    ) -> Result<Restored> {
        extract(zip_path, stage)?;
        let manifest: Manifest = read_json(&stage.join(MANIFEST_FILE))?;
        if manifest.kind != MANIFEST_KIND {
            return Err(BackupError::NotABackup);
        }
        let collection_bytes =
            fs::read(stage.join(COLLECTION_FILE)).map_err(|_| BackupError::NotABackup)?;
        let collection = parse_collection(&collection_bytes, &stage.join(COLLECTION_FILE))?;
        let mut damaged_photos = Vec::new();
        for photo in referenced_images(&collection) {
            if manifest.missing_photos.contains(&photo) {
                continue;
            }
            let path = stage.join("images").join(&photo);
            let bytes = fs::read(&path).map_err(|_| BackupError::MissingPhoto(photo.clone()))?;
            match photos::without_notes(&bytes) {
                Ok(None) => {}
                Ok(Some(clean)) => {
                    fs::write(&path, clean).map_err(io_error("could not write", &path))?
                }
                Err(_) => damaged_photos.push(photo),
            }
        }
        damaged_photos.sort();

        let _lock = self.lock();
        let current = self.load_unlocked()?;
        if current.revision != expected_revision {
            return Err(StoreError::Conflict {
                current: current.revision,
            }
            .into());
        }
        if self.collection_path().exists() {
            let safety = self.auto_backups_dir().join(format!("auto-{now}.zip"));
            self.write_backup_unlocked(&safety, "before-restore", app_version, now)?;
        }

        // Swap the photo folders, then write the collection. If writing fails,
        // put the old photos back; if the power fails, `finish_interrupted_restore`
        // tells from the name whether the new collection was written.
        let images = self.images_dir();
        let old_images = self.root().join(format!(
            "{OLD_IMAGES_PREFIX}{}",
            revision_of(&collection_bytes)
        ));
        fs::rename(&images, &old_images).map_err(io_error("could not move", &images))?;
        let staged_images = stage.join("images");
        fs::create_dir_all(&staged_images).map_err(io_error("could not create", &staged_images))?;
        if let Err(error) = fs::rename(&staged_images, &images) {
            let _ = fs::rename(&old_images, &images);
            return Err(io_error("could not move", &staged_images)(error));
        }
        let loaded = match self.write_collection(collection, &collection_bytes) {
            Ok(loaded) => loaded,
            Err(error) => {
                let _ = fs::remove_dir_all(&images);
                let _ = fs::rename(&old_images, &images);
                return Err(error.into());
            }
        };
        let _ = fs::remove_dir_all(&old_images);

        let staged_replaced = stage.join(REPLACED_DIR);
        if staged_replaced.is_dir() {
            let replaced = self.root().join(REPLACED_DIR);
            let _ = fs::remove_dir_all(&replaced);
            let _ = fs::rename(&staged_replaced, &replaced);
        }
        // Recreate the thumbnail folders; thumbnails are rebuilt on demand.
        self.ensure_tree()?;

        Ok(Restored {
            loaded,
            damaged_photos,
        })
    }
}

impl Store {
    /// Completes or undoes a restore that a crash or power cut interrupted while
    /// the photo folders were being swapped, so that the photos on disk are the
    /// ones the collection on disk names.
    pub(crate) fn finish_interrupted_restore(&self) -> std::result::Result<(), StoreError> {
        let failed = |source| StoreError::Io {
            action: "could not finish an interrupted restore in",
            path: self.root().to_path_buf(),
            source,
        };
        for entry in fs::read_dir(self.root()).map_err(failed)? {
            let old_images = entry.map_err(failed)?.path();
            let name = old_images.file_name().unwrap_or_default().to_string_lossy();
            let Some(new_revision) = name.strip_prefix(OLD_IMAGES_PREFIX) else {
                continue;
            };
            let images = self.images_dir();
            let written = fs::read(self.collection_path())
                .is_ok_and(|bytes| revision_of(&bytes) == new_revision);
            if images.exists() && written {
                fs::remove_dir_all(&old_images).map_err(failed)?;
                continue;
            }
            if images.exists() {
                fs::remove_dir_all(&images).map_err(failed)?;
            }
            fs::rename(&old_images, &images).map_err(failed)?;
        }
        Ok(())
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let bytes = fs::read(path).map_err(|_| BackupError::NotABackup)?;
    serde_json::from_slice(&bytes).map_err(|_| BackupError::NotABackup)
}

/// Relative paths of all regular files under `root`, using `/` separators.
fn walk_files(root: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return Ok(out);
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).map_err(io_error("could not list", &dir))? {
            let entry = entry.map_err(io_error("could not list", &dir))?;
            let kind = entry
                .file_type()
                .map_err(io_error("could not inspect", &dir))?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                let relative = entry
                    .path()
                    .strip_prefix(root)
                    .expect("inside root")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(relative);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Whether an archive entry may be restored, and if so its relative path.
fn allowed_entry(name: &str) -> bool {
    if name == MANIFEST_FILE || name == COLLECTION_FILE {
        return true;
    }
    for prefix in ["images/", "replaced-photos/"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return section_of(rest).is_some();
        }
    }
    false
}

fn extract(zip_path: &Path, destination: &Path) -> Result<()> {
    let size = fs::metadata(zip_path)
        .map_err(io_error("could not open", zip_path))?
        .len();
    if size > MAX_BACKUP_BYTES {
        return Err(BackupError::TooLarge);
    }
    let file = File::open(zip_path).map_err(io_error("could not open", zip_path))?;
    let mut archive = ZipArchive::new(file).map_err(|_| BackupError::NotABackup)?;
    if archive.len() > MAX_ENTRIES {
        return Err(BackupError::TooManyEntries);
    }
    if archive.index_for_name("data.json").is_some()
        || archive.index_for_name("preferences.json").is_some()
    {
        return Err(BackupError::FromVersion2);
    }

    fs::create_dir_all(destination).map_err(io_error("could not create", destination))?;
    let mut expanded = 0u64;
    let mut seen = HashSet::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(zip_error)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(zip_error)?.into_owned();
        let safe = entry
            .enclosed_name()
            .is_some_and(|p| p.to_string_lossy().replace('\\', "/") == name);
        if !safe || !allowed_entry(&name) || !seen.insert(name.clone()) {
            return Err(BackupError::UnexpectedEntry(name));
        }
        let remaining = MAX_EXPANDED_BYTES.saturating_sub(expanded);
        if entry.size() > remaining {
            return Err(BackupError::TooManyEntries);
        }
        let out_path = destination.join(&name);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(io_error("could not create", parent))?;
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out_path)
            .map_err(io_error("could not create", &out_path))?;
        let copied = io::copy(&mut (&mut entry).take(remaining + 1), &mut out)
            .map_err(|e| BackupError::Damaged(e.to_string()))?;
        if copied > remaining {
            return Err(BackupError::TooManyEntries);
        }
        expanded += copied;
    }
    Ok(())
}
