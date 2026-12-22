//! The owner's passkeys, kept in `passkeys.json` in the data folder.
//!
//! Browsers tie a passkey to the host name it was made at, so each one
//! remembers its site, and a sign-in only offers those of the address in use.
//! Browsers allow passkeys on https addresses with a name and on `localhost`,
//! so those are the only places to sign in.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::http::{header, HeaderMap, StatusCode};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use inkubator_core::Timestamp;
use serde::{Deserialize, Serialize};
use webauthn_rs::prelude::*;
use webauthn_rs_proto::ResidentKeyRequirement;

use crate::{private_file, ApiError};

const FILE: &str = "passkeys.json";
/// How long the browser's passkey prompt may take.
const CEREMONY_TTL: Duration = Duration::from_secs(5 * 60);
/// Anyone can start a sign-in, so the unfinished ones are limited.
const MAX_CEREMONIES: usize = 10_000;

#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    /// The credential's id, base64url.
    id: String,
    /// What the owner sees in Settings, such as "iPhone".
    name: String,
    /// The host name the passkey belongs to.
    site: String,
    created_at: Timestamp,
    last_used_at: Option<Timestamp>,
    passkey: Passkey,
}

#[derive(Clone, Serialize, Deserialize)]
struct Registry {
    /// How authenticators tell this Inkubator's owner from other accounts.
    owner: Uuid,
    passkeys: Vec<Stored>,
}

/// A passkey as Settings lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PasskeyInfo {
    pub id: String,
    pub name: String,
    pub site: String,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
}

impl From<&Stored> for PasskeyInfo {
    fn from(stored: &Stored) -> Self {
        Self {
            id: stored.id.clone(),
            name: stored.name.clone(),
            site: stored.site.clone(),
            created_at: stored.created_at,
            last_used_at: stored.last_used_at,
        }
    }
}

/// The address the browser is on, where passkeys can be used.
pub struct Site {
    host: String,
    webauthn: Webauthn,
}

impl Site {
    /// Reads the address from `Origin`, which browsers send with every POST
    /// and [`crate::auth::same_origin_only`] has already checked.
    pub fn from_headers(headers: &HeaderMap) -> Result<Self, ApiError> {
        let site = || {
            let origin = Url::parse(headers.get(header::ORIGIN)?.to_str().ok()?).ok()?;
            let host = origin.domain()?.to_string();
            let local = host == "localhost" || host.ends_with(".localhost");
            if origin.scheme() != "https" && !local {
                return None;
            }
            let webauthn = WebauthnBuilder::new(&host, &origin)
                .ok()?
                .rp_name("Inkubator")
                .build()
                .ok()?;
            Some(Self { host, webauthn })
        };
        site().ok_or_else(|| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                "passkeys_unavailable",
                "Signing in works only at an https:// address with a name, or on localhost.",
            )
        })
    }
}

/// A prompt the browser is showing, waiting for its answer.
enum Ceremony {
    Registration(PasskeyRegistration),
    SignIn(PasskeyAuthentication),
}

struct Pending {
    started: Instant,
    site: Site,
    ceremony: Ceremony,
}

/// What the browser needs to show its passkey prompt.
#[derive(Serialize)]
pub struct Prompt<T> {
    /// Sent back with the answer.
    ceremony: String,
    options: T,
}

pub struct Passkeys {
    path: PathBuf,
    registry: Mutex<Registry>,
    pending: Mutex<HashMap<String, Pending>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refused() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "passkey_refused",
        "That passkey was not accepted. Try again.",
    )
}

impl Passkeys {
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        let path = data_dir.join(FILE);
        let registry = private_file::read(&path)?.unwrap_or_else(|| Registry {
            owner: Uuid::new_v4(),
            passkeys: Vec::new(),
        });
        Ok(Self {
            path,
            registry: Mutex::new(registry),
            pending: Mutex::default(),
        })
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.registry).passkeys.is_empty()
    }

    pub fn list(&self) -> Vec<PasskeyInfo> {
        lock(&self.registry)
            .passkeys
            .iter()
            .map(PasskeyInfo::from)
            .collect()
    }

    /// Whether a passkey exists for a host name.
    pub fn has_for(&self, host: &str) -> bool {
        lock(&self.registry).passkeys.iter().any(|p| p.site == host)
    }

    /// Changes the registry, on disk first.
    fn change<T>(
        &self,
        change: impl FnOnce(&mut Registry) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let mut registry = lock(&self.registry);
        let mut next = registry.clone();
        let result = change(&mut next)?;
        private_file::write(&self.path, &next).map_err(ApiError::internal)?;
        *registry = next;
        Ok(result)
    }

    fn remember<T>(&self, site: Site, ceremony: Ceremony, options: T) -> Prompt<T> {
        let mut pending = lock(&self.pending);
        pending.retain(|_, p| p.started.elapsed() < CEREMONY_TTL);
        if pending.len() >= MAX_CEREMONIES {
            let oldest = pending
                .iter()
                .min_by_key(|(_, p)| p.started)
                .map(|(id, _)| id.clone());
            oldest.and_then(|id| pending.remove(&id));
        }
        let id = Uuid::new_v4().to_string();
        pending.insert(
            id.clone(),
            Pending {
                started: Instant::now(),
                site,
                ceremony,
            },
        );
        Prompt {
            ceremony: id,
            options,
        }
    }

    /// Takes a waiting prompt; each can be answered once.
    fn answer(&self, ceremony: &str) -> Result<Pending, ApiError> {
        lock(&self.pending)
            .remove(ceremony)
            .filter(|p| p.started.elapsed() < CEREMONY_TTL)
            .ok_or_else(|| {
                ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "passkey_expired",
                    "That took too long. Try again.",
                )
            })
    }

    pub fn start_registration(
        &self,
        site: Site,
    ) -> Result<Prompt<CreationChallengeResponse>, ApiError> {
        let (owner, existing) = {
            let registry = lock(&self.registry);
            let ids = registry
                .passkeys
                .iter()
                .filter(|p| p.site == site.host)
                .map(|p| p.passkey.cred_id().clone())
                .collect();
            (registry.owner, ids)
        };
        let (mut options, state) = site
            .webauthn
            .start_passkey_registration(owner, "Inkubator", "Inkubator", Some(existing))
            .map_err(ApiError::internal)?;
        // The library asks devices not to list the passkey, which keeps
        // Android from syncing it to the owner's other devices.
        if let Some(selection) = &mut options.public_key.authenticator_selection {
            selection.resident_key = Some(ResidentKeyRequirement::Preferred);
        }
        Ok(self.remember(site, Ceremony::Registration(state), options))
    }

    pub fn finish_registration(
        &self,
        ceremony: &str,
        credential: &RegisterPublicKeyCredential,
        name: &str,
        now: Timestamp,
    ) -> Result<PasskeyInfo, ApiError> {
        let pending = self.answer(ceremony)?;
        let Ceremony::Registration(state) = &pending.ceremony else {
            return Err(refused());
        };
        let passkey = pending
            .site
            .webauthn
            .finish_passkey_registration(credential, state)
            .map_err(|error| {
                ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "passkey_refused",
                    format!("That passkey could not be added: {error}"),
                )
            })?;
        let name: String = name.trim().chars().take(60).collect();
        let stored = Stored {
            id: URL_SAFE_NO_PAD.encode(passkey.cred_id()),
            name: if name.is_empty() {
                "Passkey".into()
            } else {
                name
            },
            site: pending.site.host,
            created_at: now,
            last_used_at: None,
            passkey,
        };
        self.change(|registry| {
            if registry.passkeys.iter().any(|p| p.id == stored.id) {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "passkey_exists",
                    "That passkey was already added.",
                ));
            }
            let info = PasskeyInfo::from(&stored);
            registry.passkeys.push(stored);
            Ok(info)
        })
    }

    pub fn start_sign_in(&self, site: Site) -> Result<Prompt<RequestChallengeResponse>, ApiError> {
        let passkeys: Vec<Passkey> = lock(&self.registry)
            .passkeys
            .iter()
            .filter(|p| p.site == site.host)
            .map(|p| p.passkey.clone())
            .collect();
        if passkeys.is_empty() {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "no_passkey",
                "There is no passkey for this address yet. Add one with a setup code.",
            ));
        }
        let (options, state) = site
            .webauthn
            .start_passkey_authentication(&passkeys)
            .map_err(ApiError::internal)?;
        Ok(self.remember(site, Ceremony::SignIn(state), options))
    }

    /// Checks the browser's answer and returns the id of the passkey used.
    pub fn finish_sign_in(
        &self,
        ceremony: &str,
        credential: &PublicKeyCredential,
        now: Timestamp,
    ) -> Result<String, ApiError> {
        let pending = self.answer(ceremony)?;
        let Ceremony::SignIn(state) = &pending.ceremony else {
            return Err(refused());
        };
        let result = pending
            .site
            .webauthn
            .finish_passkey_authentication(credential, state)
            .map_err(|_| refused())?;
        let mut registry = lock(&self.registry);
        // It may have been removed while the prompt was open.
        let stored = registry
            .passkeys
            .iter_mut()
            .find(|p| p.passkey.cred_id() == result.cred_id())
            .ok_or_else(refused)?;
        stored.passkey.update_credential(&result);
        stored.last_used_at = Some(now);
        let id = stored.id.clone();
        // A full disk must not keep the owner out.
        if let Err(error) = private_file::write(&self.path, &*registry) {
            eprintln!("Could not note the passkey's use: {error}");
        }
        Ok(id)
    }

    pub fn remove(&self, id: &str) -> Result<(), ApiError> {
        self.change(|registry| {
            let before = registry.passkeys.len();
            registry.passkeys.retain(|p| p.id != id);
            if registry.passkeys.len() == before {
                return Err(ApiError::new(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "That passkey was already removed.",
                ));
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(origin: &str) -> Option<String> {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, origin.parse().unwrap());
        Site::from_headers(&headers).ok().map(|site| site.host)
    }

    #[test]
    fn passkeys_need_a_secure_address_with_a_name() {
        assert_eq!(
            site("https://pens.example.com").as_deref(),
            Some("pens.example.com")
        );
        assert_eq!(site("http://localhost:8080").as_deref(), Some("localhost"));
        for unusable in [
            "http://tower.local:8080",
            "http://192.168.1.20:8080",
            "https://192.168.1.20",
            "http://127.0.0.1:8080",
            "null",
        ] {
            assert_eq!(site(unusable), None, "{unusable}");
        }
        assert!(Site::from_headers(&HeaderMap::new()).is_err());
    }
}
