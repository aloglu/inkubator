//! The self-hosted Inkubator server: the admin API, the public showcase and
//! scheduled backups, all on top of `inkubator-core`.

pub mod auth;
pub mod codes;
pub mod config;
pub mod passkeys;
mod private_file;
mod web;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{middleware, Json, Router};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use inkubator_core::backup::BackupError;
use inkubator_core::images::ImageSection;
use inkubator_core::photos::{PhotoError, MAX_UPLOAD_BYTES};
use inkubator_core::public::{project, shows_photo};
use inkubator_core::remote::{self, RemoteError};
use inkubator_core::storage::{EXPORT_PREFIX, UPLOAD_PREFIX};
use inkubator_core::updates::{self, Release, UpdateStatus};
use inkubator_core::{now, Command, CommandError, Loaded, Store, StoreError, Timestamp};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_util::io::ReaderStream;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

pub use config::Config;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How often to check whether a scheduled backup is due.
pub const HOUSEKEEPING_INTERVAL: Duration = Duration::from_secs(60 * 60);
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
/// How long a successful update check is reused.
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);
/// How long to wait after a failed update check before trying again.
const UPDATE_RETRY_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The page may only load what this server sends. Two exceptions: styles set on
/// single elements (colors, crops), and WebAssembly for reading HEIC photos.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; \
    script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob:; object-src 'none'; base-uri 'none'; \
    form-action 'self'; frame-ancestors 'none'";

#[derive(Clone)]
pub struct AppState {
    pub store: Store,
    pub config: Arc<Config>,
    pub sessions: Arc<auth::Sessions>,
    pub passkeys: Arc<passkeys::Passkeys>,
    updates: Arc<UpdateCheck>,
    /// Why the last scheduled backup failed, until one succeeds.
    backup_problem: Arc<Mutex<Option<String>>>,
}

impl AppState {
    pub fn new(config: Config) -> Result<Self, String> {
        let store = Store::open(&config.data_dir).map_err(|e| e.to_string())?;
        let passkeys = passkeys::Passkeys::open(&config.data_dir)?;
        Ok(Self {
            store,
            passkeys: Arc::new(passkeys),
            config: Arc::new(config),
            sessions: Arc::default(),
            updates: Arc::default(),
            backup_problem: Arc::default(),
        })
    }
}

/// The latest release, asked of GitHub only when Settings wants it and at
/// most twice a day.
#[derive(Default)]
struct UpdateCheck {
    /// Held while asking, so requests that arrive meanwhile wait for that
    /// answer instead of asking again.
    last: tokio::sync::Mutex<Option<Asked>>,
}

/// When GitHub was last asked, and the release the last successful check
/// found, with that check's time.
struct Asked {
    at: std::time::Instant,
    found: Option<(Release, Timestamp)>,
}

impl UpdateCheck {
    async fn latest(&self) -> Option<(Release, Timestamp)> {
        let mut last = self.last.lock().await;
        if let Some(asked) = last.as_ref() {
            let wait = if asked.found.is_some() {
                UPDATE_CHECK_INTERVAL
            } else {
                UPDATE_RETRY_INTERVAL
            };
            if asked.at.elapsed() < wait {
                return asked.found.clone();
            }
        }
        let found = match updates::latest_release(VERSION).await {
            Ok(release) => Some((release, now())),
            Err(error) => {
                eprintln!("Could not check for updates: {error}");
                // Keep showing what an earlier check found.
                last.take().and_then(|asked| asked.found)
            }
        };
        *last = Some(Asked {
            at: std::time::Instant::now(),
            found: found.clone(),
        });
        found
    }
}

/// An error answer: `{ "code": ..., "message": ..., ...extra }`.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    extra: Option<Value>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: None,
        }
    }

    fn with(mut self, extra: Value) -> Self {
        self.extra = Some(extra);
        self
    }

    fn internal(error: impl std::fmt::Display) -> Self {
        eprintln!("internal error: {error}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            error.to_string(),
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = json!({ "code": self.code, "message": self.message });
        if let (Some(Value::Object(extra)), Value::Object(map)) = (self.extra, &mut body) {
            map.extend(extra);
        }
        (self.status, Json(body)).into_response()
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict { current } => Self::new(
                StatusCode::CONFLICT,
                "conflict",
                "The collection changed in another window. Reload before saving again.",
            )
            .with(json!({ "revision": current })),
            StoreError::Command(error) => Self::from(error),
            StoreError::Invalid(invalid) => {
                let problems: Vec<String> = invalid.0.iter().map(ToString::to_string).collect();
                Self::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid",
                    invalid.to_string(),
                )
                .with(json!({ "problems": problems }))
            }
            StoreError::NoSuchPhoto(_) => Self::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "no_such_photo",
                error.to_string(),
            ),
            other => Self::internal(other),
        }
    }
}

impl From<CommandError> for ApiError {
    fn from(error: CommandError) -> Self {
        let code = match error {
            CommandError::NotFound { .. } => "not_found",
            CommandError::AlreadyInked => "already_inked",
            CommandError::NotInked => "not_inked",
            CommandError::InkInUse => "ink_in_use",
            CommandError::TooEarly => "too_early",
            CommandError::NothingToUndo => "nothing_to_undo",
        };
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, error.to_string())
    }
}

impl From<PhotoError> for ApiError {
    fn from(error: PhotoError) -> Self {
        match error {
            PhotoError::TooLarge => Self::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "too_large",
                error.to_string(),
            ),
            PhotoError::Unreadable(_) => Self::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "not_a_photo",
                error.to_string(),
            ),
            PhotoError::InvalidPath(_) | PhotoError::NotFound(_) | PhotoError::NotARealFile(_) => {
                Self::new(StatusCode::NOT_FOUND, "not_found", "Photo not found.")
            }
            PhotoError::Store(error) => error.into(),
        }
    }
}

impl From<RemoteError> for ApiError {
    fn from(error: RemoteError) -> Self {
        let code = match error {
            RemoteError::NoSwatch => "no_swatch",
            RemoteError::TooLarge => "too_large",
            _ => "download_failed",
        };
        Self::new(StatusCode::BAD_REQUEST, code, error.to_string())
    }
}

impl From<BackupError> for ApiError {
    fn from(error: BackupError) -> Self {
        match error {
            BackupError::Store(error) => error.into(),
            other => Self::new(StatusCode::BAD_REQUEST, "bad_backup", other.to_string()),
        }
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// Runs blocking storage work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ApiError::internal)?
}

fn state_json(loaded: &Loaded) -> Value {
    json!({ "collection": loaded.collection, "revision": loaded.revision })
}

pub fn router(state: AppState) -> Router {
    let admin = Router::new()
        .route("/api/collection", get(get_collection))
        .route("/api/commands", post(run_command))
        .route(
            "/api/uploads/{section}",
            post(upload_photo).layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES + 1024)),
        )
        .route("/api/uploads/{section}/from-url", post(photo_from_url))
        .route("/api/inkswatch", get(find_inkswatch))
        .route("/api/photos/{*path}", get(admin_photo))
        .route("/api/thumbs/{*path}", get(admin_thumb))
        .route("/api/backups", get(list_backups))
        .route("/api/backups/export", get(export_backup))
        .route("/api/update", get(update_status))
        .route("/api/passkeys", get(auth::list_passkeys))
        .route("/api/passkeys/start", post(auth::start_adding_passkey))
        .route("/api/passkeys/finish", post(auth::finish_adding_passkey))
        .route("/api/passkeys/{id}", delete(auth::remove_passkey))
        .route(
            "/api/backups/restore",
            post(restore_backup).layer(DefaultBodyLimit::disable()),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_admin,
        ));

    let web_dir = state.config.web_dir.clone();
    let app = Router::new()
        .route("/api/health", get(|| async { Json(json!({ "ok": true })) }))
        .route(
            "/api/app-info",
            get(|| async { Json(json!({ "version": VERSION })) }),
        )
        .route("/api/public", get(public_collection))
        .route("/public/photos/{*path}", get(public_photo))
        .route("/public/thumbs/{*path}", get(public_thumb))
        .route("/auth/passkey/start", post(auth::start_passkey_sign_in))
        .route("/auth/passkey/finish", post(auth::finish_passkey_sign_in))
        .route("/auth/setup/start", post(auth::start_setup))
        .route("/auth/setup/finish", post(auth::finish_setup))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/session", get(auth::session))
        .merge(admin)
        .route(
            "/api/{*rest}",
            any(|| async {
                ApiError::new(StatusCode::NOT_FOUND, "not_found", "No such endpoint.")
            }),
        );
    // The interface built into the program, or a folder given for development.
    let app = match web_dir {
        Some(dir) => app
            .fallback_service(ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html")))),
        None => app.fallback(web::serve),
    };
    app.layer(DefaultBodyLimit::max(MAX_JSON_BYTES))
        .layer(middleware::from_fn(auth::same_origin_only))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        ))
        .with_state(state)
}

/// Every hour: makes a scheduled backup if one is due, then retires photos that
/// nothing uses.
pub async fn run_housekeeping(state: AppState) {
    let mut ticker = tokio::time::interval(HOUSEKEEPING_INTERVAL);
    loop {
        ticker.tick().await;
        let store = state.store.clone();
        let result =
            tokio::task::spawn_blocking(move || store.auto_backup_if_due(VERSION, now())).await;
        let problem = match result {
            Ok(Ok(backup)) => {
                if let Some(backup) = backup {
                    println!("Scheduled backup written: {}", backup.file_name);
                }
                None
            }
            Ok(Err(error)) => Some(error.to_string()),
            Err(error) => Some(error.to_string()),
        };
        if let Some(problem) = &problem {
            eprintln!("Scheduled backup failed: {problem}");
        }
        *state.backup_problem.lock().unwrap() = problem;

        let store = state.store.clone();
        match tokio::task::spawn_blocking(move || store.retire_unused_photos(now())).await {
            Ok(Ok(retired)) if !retired.is_empty() => {
                println!("Cleared photos that nothing used: {}", retired.join(", "));
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => eprintln!("Could not clear unused photos: {error}"),
            Err(error) => eprintln!("Could not clear unused photos: {error}"),
        }
    }
}

// ---------- collection ----------

async fn get_collection(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let store = state.store.clone();
    let loaded = blocking(move || Ok(store.load()?)).await?;
    Ok(Json(state_json(&loaded)))
}

#[derive(Deserialize)]
struct CommandRequest {
    command: Command,
    revision: String,
}

async fn run_command(
    State(state): State<AppState>,
    Json(request): Json<CommandRequest>,
) -> ApiResult<Json<Value>> {
    let store = state.store.clone();
    let (loaded, retired) = blocking(move || {
        let (loaded, outcome) = store.apply(request.command, &request.revision, now())?;
        let keep = loaded.collection.settings.backups.keep_replaced_photos;
        // The change is saved; failing to tidy photos must not report failure.
        let retired = store
            .retire_photos(&outcome.unused_images, keep)
            .unwrap_or_else(|error| {
                eprintln!("Could not retire unused photos: {error}");
                Vec::new()
            });
        Ok((loaded, retired))
    })
    .await?;
    let mut body = state_json(&loaded);
    body["retired_photos"] = json!(retired);
    Ok(Json(body))
}

// ---------- updates ----------

async fn update_status(State(state): State<AppState>) -> ApiResult<Json<UpdateStatus>> {
    let store = state.store.clone();
    let checking =
        blocking(move || Ok(store.load()?.collection.settings.check_for_updates)).await?;
    let found = if checking {
        state.updates.latest().await
    } else {
        None
    };
    let available = found
        .as_ref()
        .is_some_and(|(release, _)| updates::is_newer(&release.version, VERSION));
    let (latest, checked_at) = found.unzip();
    Ok(Json(UpdateStatus {
        current: VERSION.to_string(),
        checking,
        latest,
        checked_at,
        available,
    }))
}

// ---------- photos ----------

fn section(raw: &str) -> ApiResult<ImageSection> {
    ImageSection::ALL
        .into_iter()
        .find(|s| s.dir() == raw)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "not_found", "Unknown photo section."))
}

#[derive(Deserialize)]
struct NameQuery {
    #[serde(default)]
    name: String,
}

async fn upload_photo(
    State(state): State<AppState>,
    Path(raw_section): Path<String>,
    Query(query): Query<NameQuery>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let section = section(&raw_section)?;
    let store = state.store.clone();
    let path = blocking(move || Ok(store.add_photo(section, &body, &query.name)?)).await?;
    Ok(Json(json!({ "path": path })))
}

#[derive(Deserialize)]
struct FromUrl {
    url: String,
    #[serde(default)]
    name: String,
}

async fn photo_from_url(
    State(state): State<AppState>,
    Path(raw_section): Path<String>,
    Json(request): Json<FromUrl>,
) -> ApiResult<Json<Value>> {
    let section = section(&raw_section)?;
    let downloaded = remote::download_image(&request.url).await?;
    let store = state.store.clone();
    let path =
        blocking(move || Ok(store.add_photo(section, &downloaded.bytes, &request.name)?)).await?;
    Ok(Json(json!({ "path": path })))
}

#[derive(Deserialize)]
struct SwatchQuery {
    query: String,
}

async fn find_inkswatch(Query(q): Query<SwatchQuery>) -> ApiResult<Json<Value>> {
    let found = remote::find_inkswatch(&q.query).await?;
    Ok(Json(
        json!({ "image_url": found.image_url, "ink_name": found.ink_name }),
    ))
}

async fn send_file(path: PathBuf, cache: &'static str) -> ApiResult<Response> {
    let bytes = tokio::fs::read(&path).await.map_err(ApiError::internal)?;
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("avif") => "image/avif",
        _ => "image/webp",
    };
    Ok((
        [(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)],
        bytes,
    )
        .into_response())
}

async fn admin_photo(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> ApiResult<Response> {
    let store = state.store.clone();
    let file = blocking(move || Ok(store.photo_file(&path)?)).await?;
    send_file(file, "private, max-age=3600").await
}

async fn admin_thumb(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> ApiResult<Response> {
    let store = state.store.clone();
    let file = blocking(move || Ok(store.thumbnail_file(&path)?)).await?;
    send_file(file, "private, max-age=3600").await
}

// ---------- showcase ----------

async fn public_collection(State(state): State<AppState>) -> ApiResult<Response> {
    let store = state.store.clone();
    let loaded = blocking(move || Ok(store.load()?)).await?;
    let public = project(&loaded.collection).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "showcase_off",
            "This collection is private.",
        )
    })?;
    Ok(([(header::CACHE_CONTROL, "no-cache")], Json(public)).into_response())
}

/// Serves a photo only if a visitor can see the item it belongs to.
async fn visible_photo(state: AppState, path: String, thumb: bool) -> ApiResult<Response> {
    let store = state.store.clone();
    let file = blocking(move || {
        if !store.with_collection(|collection| shows_photo(collection, &path))? {
            return Err(PhotoError::NotFound(path).into());
        }
        Ok(if thumb {
            store.thumbnail_file(&path)?
        } else {
            store.photo_file(&path)?
        })
    })
    .await?;
    send_file(file, "public, max-age=300").await
}

async fn public_photo(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> ApiResult<Response> {
    visible_photo(state, path, false).await
}

async fn public_thumb(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> ApiResult<Response> {
    visible_photo(state, path, true).await
}

// ---------- backups ----------

async fn list_backups(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let store = state.store.clone();
    let (backups, missing) =
        blocking(move || Ok((store.auto_backups()?, store.missing_photos()?))).await?;
    let problem = state.backup_problem.lock().unwrap().clone();
    Ok(Json(json!({
        "scheduled": backups,
        "problem": problem,
        "missing_photos": missing,
    })))
}

/// `YYYY-MM-DD` (UTC) for a millisecond timestamp.
fn date_of(ms: i64) -> String {
    let (year, month, day) = inkubator_core::backup::civil_date(ms);
    format!("{year:04}-{month:02}-{day:02}")
}

async fn export_backup(State(state): State<AppState>) -> ApiResult<Response> {
    let store = state.store.clone();
    let at = now();
    let zip = blocking(move || {
        let zip = tempfile::Builder::new()
            .prefix(EXPORT_PREFIX)
            .suffix(".zip")
            .tempfile_in(store.backups_dir())
            .map_err(ApiError::internal)?
            .into_temp_path();
        store.write_backup(&zip, "manual", VERSION, at)?;
        Ok(zip)
    })
    .await?;
    let file = tokio::fs::File::open(&zip)
        .await
        .map_err(ApiError::internal)?;
    let length = file.metadata().await.map_err(ApiError::internal)?.len();
    // Sent piece by piece: a backup can be larger than a small server's memory.
    // The temporary file is deleted along with the stream, sent or not.
    let pieces = ReaderStream::with_capacity(file, 64 * 1024).map(move |piece| {
        let _keep = &zip;
        piece
    });
    let disposition = format!(
        "attachment; filename=\"inkubator-backup-{}.zip\"",
        date_of(at)
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_string()),
            (header::CONTENT_LENGTH, length.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        Body::from_stream(pieces),
    )
        .into_response())
}

#[derive(Deserialize)]
struct RevisionQuery {
    revision: String,
}

async fn restore_backup(
    State(state): State<AppState>,
    Query(query): Query<RevisionQuery>,
    request: Request,
) -> ApiResult<Json<Value>> {
    use std::io::Write;

    let store = state.store.clone();
    let mut file = tempfile::Builder::new()
        .prefix(UPLOAD_PREFIX)
        .suffix(".zip")
        .tempfile_in(store.backups_dir())
        .map_err(ApiError::internal)?;
    let mut body = request.into_body();
    let mut received = 0u64;
    while let Some(frame) = body.frame().await {
        let frame = frame
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, "upload_failed", e.to_string()))?;
        if let Some(chunk) = frame.data_ref() {
            received += chunk.len() as u64;
            if received > inkubator_core::backup::MAX_BACKUP_BYTES {
                return Err(BackupError::TooLarge.into());
            }
            file.write_all(chunk).map_err(ApiError::internal)?;
        }
    }
    let restored =
        blocking(move || Ok(store.restore_backup(file.path(), &query.revision, VERSION, now())?))
            .await?;
    let mut body = state_json(&restored.loaded);
    body["damaged_photos"] = json!(restored.damaged_photos);
    Ok(Json(body))
}

#[cfg(test)]
mod tests {
    use super::date_of;

    #[test]
    fn dates() {
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(date_of(1_759_795_200_000), "2025-10-07");
        assert_eq!(date_of(951_782_400_000), "2000-02-29");
    }
}
