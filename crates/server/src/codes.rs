//! Setup codes: the owner's proof that a browser may add a passkey, before
//! there is one or after losing it. A code never signs anyone in.
//!
//! A code comes from the server's own output or from `inkubator setup-code`,
//! so only someone with access to the server can get one. Only the latest one
//! works, once. Its hash is kept in the data folder, so the command can make a
//! code for a server that is running. A code holds 60 random bits, far too many
//! to guess, so wrong ones need no lockout.

use std::fs;
use std::path::Path;

use inkubator_core::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::private_file;

const FILE: &str = "setup-code.json";
/// How long a code made on request works.
pub const LIFETIME_MS: i64 = 15 * 60 * 1000;
/// Digits and letters without the ones that look alike (I, L, O, U).
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 12;

#[derive(Serialize, Deserialize)]
struct Stored {
    hash: String,
    /// `None` for the code shown when the server starts without passkeys.
    expires_at: Option<Timestamp>,
}

fn hash(code: &str) -> String {
    Sha256::digest(code.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The code as it was made, from however it was typed.
fn normalize(typed: &str) -> String {
    typed
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

/// Makes a new code, such as `7K2M-QX9D-4HTB`, in place of any earlier one.
pub fn create(data_dir: &Path, expires_at: Option<Timestamp>) -> Result<String, String> {
    let mut bytes = [0u8; LENGTH];
    getrandom::fill(&mut bytes).map_err(|e| format!("Could not make a code: {e}"))?;
    let code: String = bytes
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(byte % 32)]))
        .collect();
    let stored = Stored {
        hash: hash(&code),
        expires_at,
    };
    private_file::write(&data_dir.join(FILE), &stored)?;
    Ok(format!("{}-{}-{}", &code[..4], &code[4..8], &code[8..]))
}

/// Whether `typed` is the current code, without using it up.
pub fn is_valid(data_dir: &Path, typed: &str, now: Timestamp) -> Result<bool, String> {
    let stored = private_file::read::<Stored>(&data_dir.join(FILE))?;
    Ok(stored.is_some_and(|code| {
        code.expires_at.is_none_or(|end| now < end) && hash(&normalize(typed)) == code.hash
    }))
}

/// Uses up the code if `typed` is right and still valid.
pub fn redeem(data_dir: &Path, typed: &str, now: Timestamp) -> Result<bool, String> {
    if !is_valid(data_dir, typed, now)? {
        return Ok(false);
    }
    let path = data_dir.join(FILE);
    // Of two requests with the same code, only the one that removes it counts.
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Could not remove {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_works_once_however_it_is_typed() {
        let dir = tempfile::tempdir().unwrap();
        let code = create(dir.path(), None).unwrap();
        assert_eq!(code.len(), 14);
        assert_eq!(redeem(dir.path(), "0000-0000-0000", 1), Ok(false));
        let typed = format!(" {} ", code.to_lowercase().replace('-', " "));
        assert_eq!(is_valid(dir.path(), &typed, 1), Ok(true), "not used up");
        assert_eq!(redeem(dir.path(), &typed, 1), Ok(true));
        assert_eq!(redeem(dir.path(), &code, 1), Ok(false), "used up");
    }

    #[test]
    fn look_alike_characters_are_forgiven() {
        assert_eq!(normalize("oil-7k"), "0117K");
    }

    #[test]
    fn codes_expire_and_replace_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let first = create(dir.path(), Some(100)).unwrap();
        assert_eq!(redeem(dir.path(), &first, 100), Ok(false), "expired");
        let second = create(dir.path(), Some(200)).unwrap();
        assert_eq!(redeem(dir.path(), &first, 50), Ok(false), "replaced");
        assert_eq!(redeem(dir.path(), &second, 199), Ok(true));
    }

    #[test]
    fn the_code_itself_is_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let code = create(dir.path(), None).unwrap();
        let file = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!file.contains(&normalize(&code)));
    }
}
