//! Small files in the data folder that only Inkubator's own user may read:
//! the passkeys and the setup code.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;

/// The file's contents, or `None` if there is no file. A damaged file is an
/// error, not "none".
pub fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{} is damaged: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read {}: {e}", path.display())),
    }
}

/// Replaces the file in one step, readable only by its owner where the system
/// allows.
pub fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    let problem = |e: std::io::Error| format!("Could not write {}: {e}", path.display());
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let bytes = serde_json::to_vec_pretty(value).expect("the file serializes");
    let mut file = options.open(&temporary).map_err(problem)?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| give_to_folder_owner(&temporary))
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(problem)
}

/// `docker exec` runs commands as root, while the server runs as the user who
/// owns the data folder and must be able to read what the command wrote.
#[cfg(unix)]
fn give_to_folder_owner(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let folder = fs::metadata(path.parent().unwrap_or(Path::new(".")))?;
    if fs::metadata(path)?.uid() == 0 && folder.uid() != 0 {
        std::os::unix::fs::chown(path, Some(folder.uid()), Some(folder.gid()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn give_to_folder_owner(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_round_trip_and_stay_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.json");
        assert_eq!(read::<Vec<u8>>(&path), Ok(None));
        write(&path, &vec![1, 2, 3]).unwrap();
        assert_eq!(read(&path), Ok(Some(vec![1, 2, 3])));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fs::write(&path, b"not json").unwrap();
        assert!(read::<Vec<u8>>(&path).is_err());
    }
}
