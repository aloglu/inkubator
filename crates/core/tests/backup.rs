mod common;

use std::io::{Cursor, Write};
use std::path::Path;

use common::*;
use inkubator_core::backup::BackupError;
use inkubator_core::images::ImageSection;
use inkubator_core::storage::EMPTY_REVISION;
use inkubator_core::*;
use zip::write::SimpleFileOptions;

const VERSION: &str = "3.0.0-test";
const NOW: Timestamp = T0 + 30 * DAY;

fn png() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(40, 30, image::Rgb([30, 107, 110]));
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A store holding the sample collection with one pen photo.
fn filled_store() -> (tempfile::TempDir, Store, String) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let path = store
        .add_photo(ImageSection::Pens, &png(), "Pilot Custom 74")
        .unwrap();
    let mut c = sample();
    let mut image = Image::new("img_1", path);
    image.primary = true;
    c.pens[0].images.push(image);
    let revision = store.save(&c, EMPTY_REVISION).unwrap();
    (dir, store, revision)
}

fn zip_with(entries: &[(&str, &[u8])]) -> tempfile::NamedTempFile {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
    for (name, bytes) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    file
}

#[test]
fn a_backup_restores_the_collection_and_photos() {
    let (dir, store, _) = filled_store();
    let backup = dir.path().join("my-backup.zip");
    let manifest = store.write_backup(&backup, "manual", VERSION, NOW).unwrap();
    assert_eq!((manifest.pens, manifest.inks, manifest.photos), (1, 2, 1));
    let original = store.load().unwrap().collection;

    // Change everything: delete the pen (its photo goes unused) and retire the photo.
    let current = store.load().unwrap().revision;
    let (state, outcome) = store
        .apply(Command::DeletePen { id: "pen_1".into() }, &current, NOW)
        .unwrap();
    store.retire_photos(&outcome.unused_images, false).unwrap();
    assert!(store.photo_file("pens/pilot-custom-74.webp").is_err());

    let restored = store
        .restore_backup(&backup, &state.revision, VERSION, NOW + 1)
        .unwrap();
    assert!(restored.damaged_photos.is_empty());
    assert_eq!(restored.loaded.collection, original);
    assert_eq!(store.load().unwrap(), restored.loaded);
    assert!(store.photo_file("pens/pilot-custom-74.webp").is_ok());
    assert!(
        store.thumbnail_file("pens/pilot-custom-74.webp").is_ok(),
        "thumbnails rebuild"
    );
}

#[test]
fn restoring_first_saves_the_current_state() {
    let (dir, store, revision) = filled_store();
    let backup = dir.path().join("b.zip");
    store.write_backup(&backup, "manual", VERSION, NOW).unwrap();
    let (state, _) = store
        .apply(Command::DeletePen { id: "pen_1".into() }, &revision, NOW)
        .unwrap();

    store
        .restore_backup(&backup, &state.revision, VERSION, NOW + 5)
        .unwrap();
    let safety = store.auto_backups().unwrap();
    assert_eq!(safety.len(), 1);
    assert_eq!(safety[0].created_at, NOW + 5);

    // The safety backup holds the state from just before the restore.
    let other = tempfile::tempdir().unwrap();
    let other_store = Store::open(other.path()).unwrap();
    let path = store.backups_dir().join("auto").join(&safety[0].file_name);
    let undone = other_store
        .restore_backup(&path, EMPTY_REVISION, VERSION, NOW + 6)
        .unwrap();
    assert!(undone.loaded.collection.pens.is_empty());
}

#[test]
fn a_stale_window_cannot_restore() {
    let (dir, store, revision) = filled_store();
    let backup = dir.path().join("b.zip");
    store.write_backup(&backup, "manual", VERSION, NOW).unwrap();
    store
        .apply(Command::DeletePen { id: "pen_1".into() }, &revision, NOW)
        .unwrap();
    assert!(matches!(
        store.restore_backup(&backup, &revision, VERSION, NOW),
        Err(BackupError::Store(StoreError::Conflict { .. }))
    ));
}

#[test]
fn a_damaged_photo_is_restored_as_it_was_and_reported() {
    let (dir, store, revision) = filled_store();
    let photo = "pens/pilot-custom-74.webp";
    std::fs::write(store.images_dir().join(photo), b"half a photo").unwrap();
    let backup = dir.path().join("b.zip");
    store.write_backup(&backup, "manual", VERSION, NOW).unwrap();

    let restored = store
        .restore_backup(&backup, &revision, VERSION, NOW)
        .unwrap();
    assert_eq!(restored.damaged_photos, [photo]);
    assert_eq!(
        std::fs::read(store.photo_file(photo).unwrap()).unwrap(),
        b"half a photo"
    );
}

#[test]
fn restored_photos_carry_no_camera_notes() {
    let (dir, store, revision) = filled_store();
    let photo = "pens/pilot-custom-74.webp";
    std::fs::write(store.images_dir().join(photo), phone_jpeg(64, 32)).unwrap();
    let backup = dir.path().join("b.zip");
    store.write_backup(&backup, "manual", VERSION, NOW).unwrap();

    let restored = store
        .restore_backup(&backup, &revision, VERSION, NOW)
        .unwrap();
    assert!(restored.damaged_photos.is_empty());
    let bytes = std::fs::read(store.photo_file(photo).unwrap()).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"Exif"));
}

#[test]
fn files_in_a_backup_carry_its_time() {
    let (dir, store, _) = filled_store();
    let backup = dir.path().join("b.zip");
    // 2025-10-07 13:20:30 UTC
    let at = 1_759_843_230_000;
    store.write_backup(&backup, "manual", VERSION, at).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&backup).unwrap()).unwrap();
    for index in 0..zip.len() {
        let time = zip.by_index(index).unwrap().last_modified().unwrap();
        assert_eq!(time.to_string(), "2025-10-07 13:20:30");
    }
    // Earlier than zip can say.
    assert!(store.write_backup(&backup, "manual", VERSION, 0).is_ok());
}

#[test]
fn unsafe_or_foreign_archives_are_refused_without_changing_anything() {
    let (_dir, store, revision) = filled_store();
    let before = store.load().unwrap();
    let collection = serde_json::to_vec(&before.collection).unwrap();
    let manifest = br#"{"kind":"inkubator-backup","schema_version":3,"app_version":"x","created_at":1,"reason":"manual","pens":1,"inks":2,"swatches":0,"photos":1}"#;

    let cases: Vec<(&str, tempfile::NamedTempFile)> = vec![
        (
            "2.x backup",
            zip_with(&[("data.json", b"{}"), ("preferences.json", b"{}")]),
        ),
        ("escaping path", zip_with(&[("../evil.webp", b"x")])),
        (
            "unexpected file",
            zip_with(&[("manifest.json", manifest), ("notes.txt", b"x")]),
        ),
        (
            "missing photo",
            zip_with(&[("manifest.json", manifest), ("inkubator.json", &collection)]),
        ),
        ("not a zip", {
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(file.path(), b"hello").unwrap();
            file
        }),
    ];
    for (label, archive) in cases {
        let result = store.restore_backup(archive.path(), &revision, VERSION, NOW);
        let expected = match label {
            "2.x backup" => matches!(result, Err(BackupError::FromVersion2)),
            "escaping path" | "unexpected file" => {
                matches!(result, Err(BackupError::UnexpectedEntry(_)))
            }
            "missing photo" => matches!(result, Err(BackupError::MissingPhoto(_))),
            _ => matches!(result, Err(BackupError::NotABackup)),
        };
        assert!(expected, "{label}: {result:?}");
        assert_eq!(store.load().unwrap(), before, "{label} changed the data");
    }
    assert!(store.photo_file("pens/pilot-custom-74.webp").is_ok());
}

#[test]
fn scheduled_backups_follow_the_frequency_and_keep_limit() {
    let (_dir, store, revision) = filled_store();
    let mut settings = store.load().unwrap().collection.settings;
    settings.backups.keep = 2;
    store
        .apply(Command::UpdateSettings { settings }, &revision, NOW)
        .unwrap();

    let first = store.auto_backup_if_due(VERSION, NOW).unwrap();
    assert!(first.is_some());
    assert!(
        store
            .auto_backup_if_due(VERSION, NOW + DAY / 2)
            .unwrap()
            .is_none(),
        "not due yet"
    );
    store
        .auto_backup_if_due(VERSION, NOW + DAY)
        .unwrap()
        .unwrap();
    store
        .auto_backup_if_due(VERSION, NOW + 2 * DAY)
        .unwrap()
        .unwrap();

    let kept: Vec<Timestamp> = store
        .auto_backups()
        .unwrap()
        .iter()
        .map(|b| b.created_at)
        .collect();
    assert_eq!(
        kept,
        vec![NOW + 2 * DAY, NOW + DAY],
        "oldest pruned, newest first"
    );
}

#[test]
fn scheduled_backups_can_be_turned_off() {
    let (_dir, store, revision) = filled_store();
    let mut settings = store.load().unwrap().collection.settings;
    settings.backups.frequency = BackupFrequency::Off;
    store
        .apply(Command::UpdateSettings { settings }, &revision, NOW)
        .unwrap();
    assert!(store.auto_backup_if_due(VERSION, NOW).unwrap().is_none());
}

#[test]
fn an_empty_store_makes_no_scheduled_backup() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    assert!(store.auto_backup_if_due(VERSION, NOW).unwrap().is_none());
    assert!(!Path::new(&store.backups_dir().join("auto"))
        .read_dir()
        .unwrap()
        .any(|_| true));
}

#[test]
fn a_missing_photo_does_not_stop_backups_or_restoring() {
    let (dir, store, _) = filled_store();
    let gone = "pens/pilot-custom-74.webp".to_string();
    assert!(store.missing_photos().unwrap().is_empty());
    std::fs::remove_file(store.images_dir().join(&gone)).unwrap();
    assert_eq!(store.missing_photos().unwrap(), [gone.as_str()]);

    let backup = dir.path().join("b.zip");
    let manifest = store.write_backup(&backup, "manual", VERSION, NOW).unwrap();
    assert_eq!(manifest.photos, 0);
    assert_eq!(manifest.missing_photos, [gone]);
    assert!(store.auto_backup_if_due(VERSION, NOW).unwrap().is_some());

    let before = store.load().unwrap();
    let restored = store
        .restore_backup(&backup, &before.revision, VERSION, NOW + DAY)
        .unwrap();
    assert_eq!(restored.loaded.collection, before.collection);
}

/// The names in a folder.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = dir
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

/// What `restore_backup` calls the old photos while it swaps them.
fn old_images(revision: &str) -> String {
    format!(".images-before-{revision}")
}

#[test]
fn a_restore_cut_short_is_undone_or_completed_at_the_next_start() {
    const PHOTO: &str = "pens/pilot-custom-74.webp";
    // How far the restore got: were the new photos in place, and was the
    // collection written? Then: which photos must be there afterwards.
    for (new_photos, written) in [(false, false), (true, false), (true, true)] {
        let label = format!("new photos: {new_photos}, written: {written}");
        let (dir, store, revision) = filled_store();
        let root = dir.path().to_path_buf();
        drop(store);
        let named = if written {
            revision.as_str()
        } else {
            "r3-other"
        };
        std::fs::rename(root.join("images"), root.join(old_images(named))).unwrap();
        if new_photos {
            std::fs::create_dir_all(root.join("images/pens")).unwrap();
            std::fs::write(root.join("images/pens/new.webp"), b"new").unwrap();
        }

        let store = Store::open(&root).unwrap();
        assert_eq!(store.photo_file(PHOTO).is_ok(), !written, "{label}");
        assert_eq!(
            store.photo_file("pens/new.webp").is_ok(),
            written,
            "{label}"
        );
        assert!(
            !names(&root).iter().any(|n| n.starts_with(".images")),
            "{label}"
        );
        assert_eq!(store.load().unwrap().revision, revision, "{label}");
    }
}

#[test]
fn opening_clears_what_a_crash_left_behind() {
    let (dir, store, _) = filled_store();
    let before = (names(dir.path()), names(&store.backups_dir()));
    let photos = store.images_dir().join("pens");
    let kept = names(&photos);
    std::fs::create_dir_all(dir.path().join(".restore-1/images")).unwrap();
    std::fs::write(dir.path().join(".inkubator.json.tmp-1"), b"x").unwrap();
    std::fs::write(store.backups_dir().join(".upload-1.zip"), b"x").unwrap();
    std::fs::write(store.backups_dir().join(".export-1.zip"), b"x").unwrap();
    std::fs::write(photos.join(".a.webp.tmp-1"), b"x").unwrap();
    drop(store);

    let store = Store::open(dir.path()).unwrap();
    assert_eq!((names(dir.path()), names(&store.backups_dir())), before);
    assert_eq!(names(&photos), kept);
}

#[test]
fn a_restore_leaves_nothing_behind() {
    let (dir, store, revision) = filled_store();
    let elsewhere = tempfile::tempdir().unwrap();
    let backup = elsewhere.path().join("b.zip");
    store.write_backup(&backup, "manual", VERSION, NOW).unwrap();
    let before = names(dir.path());
    store
        .restore_backup(&backup, &revision, VERSION, NOW)
        .unwrap();
    assert_eq!(names(dir.path()), before);
}
