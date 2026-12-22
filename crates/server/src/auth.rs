//! Signing in, only ever with a passkey; session cookies for the browser; and
//! refusal of cross-site requests that change data. A setup code lets a browser
//! add a passkey, not sign in.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use inkubator_core::now;
use serde::Deserialize;
use serde_json::{json, Value};
use webauthn_rs::prelude::{PublicKeyCredential, RegisterPublicKeyCredential, Url};

use crate::passkeys::{PasskeyInfo, Site};
use crate::{blocking, codes, ApiError, ApiResult, AppState};

pub const SESSION_COOKIE: &str = "inkubator_session";
pub const SESSION_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

struct Session {
    started: Instant,
    /// The passkey that started it.
    passkey: String,
}

#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String, Session>>);

impl Sessions {
    fn create(&self, passkey: String) -> String {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the system random source works");
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let mut sessions = self.0.lock().unwrap();
        sessions.retain(|_, session| session.started.elapsed() < SESSION_TTL);
        sessions.insert(
            token.clone(),
            Session {
                started: Instant::now(),
                passkey,
            },
        );
        token
    }

    fn is_valid(&self, token: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(token)
            .is_some_and(|session| session.started.elapsed() < SESSION_TTL)
    }

    fn end(&self, token: &str) {
        self.0.lock().unwrap().remove(token);
    }

    /// Signs out every device that came in with a passkey, except `keep`.
    fn end_started_with(&self, passkey: &str, keep: Option<&str>) {
        self.0
            .lock()
            .unwrap()
            .retain(|token, session| Some(token.as_str()) == keep || session.passkey != passkey);
    }
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

fn first_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// The session cookie, for https only unless the browser is on `localhost`
/// (passkeys work nowhere else, and Safari drops `Secure` cookies there).
fn session_cookie(token: &str, max_age: u64, headers: &HeaderMap) -> String {
    let mut value =
        format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}");
    if !first_value(headers, "origin").is_some_and(|origin| origin.starts_with("http://")) {
        value.push_str("; Secure");
    }
    value
}

pub fn is_authorized(state: &AppState, headers: &HeaderMap) -> bool {
    cookie(headers, SESSION_COOKIE).is_some_and(|token| state.sessions.is_valid(token))
}

/// Requires a signed-in admin.
pub async fn require_admin(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if is_authorized(&state, request.headers()) {
        next.run(request).await
    } else {
        ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", "Sign in first.").into_response()
    }
}

/// Refuses requests that change data when they come from another site.
pub async fn same_origin_only(request: Request, next: Next) -> Response {
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let headers = request.headers();
    let forbidden = || {
        ApiError::new(
            StatusCode::FORBIDDEN,
            "cross_site",
            "Requests from other sites are not allowed.",
        )
        .into_response()
    };
    if let Some(site) = first_value(headers, "sec-fetch-site") {
        if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
            return forbidden();
        }
    }
    // The page's host must be the one the request was sent to. Only the host
    // is compared: behind an HTTPS proxy that does not say so, the browser's
    // origin is https while the server sees http, yet it is the same site.
    if let Some(origin) = first_value(headers, "origin") {
        let host =
            first_value(headers, "x-forwarded-host").or_else(|| first_value(headers, "host"));
        let origin_host = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"));
        let same = match (origin_host, host) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        if !same {
            return forbidden();
        }
    }
    next.run(request).await
}

pub async fn start_passkey_sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let site = Site::from_headers(&headers)?;
    Ok(Json(state.passkeys.start_sign_in(site)?).into_response())
}

#[derive(Deserialize)]
pub struct SignInAnswer {
    ceremony: String,
    credential: PublicKeyCredential,
}

pub async fn finish_passkey_sign_in(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(answer): Json<SignInAnswer>,
) -> ApiResult<Response> {
    let passkeys = state.passkeys.clone();
    let used =
        blocking(move || passkeys.finish_sign_in(&answer.ceremony, &answer.credential, now()))
            .await?;
    let token = state.sessions.create(used);
    Ok((
        [(
            header::SET_COOKIE,
            session_cookie(&token, SESSION_TTL.as_secs(), &headers),
        )],
        Json(json!({ "signed_in": true })),
    )
        .into_response())
}

fn bad_code() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "bad_code",
        "That setup code is wrong, already used or too old.",
    )
}

#[derive(Deserialize)]
pub struct SetupStart {
    code: String,
}

/// Lets a browser with a setup code add a passkey.
pub async fn start_setup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<SetupStart>,
) -> ApiResult<Response> {
    let site = Site::from_headers(&headers)?;
    let data_dir = state.config.data_dir.clone();
    let good = blocking(move || {
        codes::is_valid(&data_dir, &request.code, now()).map_err(ApiError::internal)
    })
    .await?;
    if !good {
        return Err(bad_code());
    }
    Ok(Json(state.passkeys.start_registration(site)?).into_response())
}

#[derive(Deserialize)]
pub struct SetupAnswer {
    code: String,
    #[serde(flatten)]
    new: NewPasskey,
}

/// Uses up the code and stores the passkey. The owner then signs in with it.
pub async fn finish_setup(
    State(state): State<AppState>,
    Json(SetupAnswer { code, new }): Json<SetupAnswer>,
) -> ApiResult<Json<PasskeyInfo>> {
    let data_dir = state.config.data_dir.clone();
    blocking(move || {
        if !codes::redeem(&data_dir, &code, now()).map_err(ApiError::internal)? {
            return Err(bad_code());
        }
        state
            .passkeys
            .finish_registration(&new.ceremony, &new.credential, &new.name, now())
    })
    .await
    .map(Json)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = cookie(&headers, SESSION_COOKIE) {
        state.sessions.end(token);
    }
    (
        [(header::SET_COOKIE, session_cookie("", 0, &headers))],
        Json(json!({ "signed_in": false })),
    )
        .into_response()
}

/// Whether this browser is signed in, and whether a passkey exists for the
/// address it is on.
pub async fn session(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let has_passkey = first_value(&headers, "x-forwarded-host")
        .or_else(|| first_value(&headers, "host"))
        .and_then(|host| Url::parse(&format!("http://{host}")).ok())
        .and_then(|url| url.domain().map(|host| state.passkeys.has_for(host)))
        .unwrap_or(false);
    Json(json!({
        "signed_in": is_authorized(&state, &headers),
        "has_passkey": has_passkey,
    }))
}

// ---------- for the signed-in owner ----------

pub async fn list_passkeys(State(state): State<AppState>) -> Json<Vec<PasskeyInfo>> {
    Json(state.passkeys.list())
}

pub async fn start_adding_passkey(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let site = Site::from_headers(&headers)?;
    Ok(Json(state.passkeys.start_registration(site)?).into_response())
}

#[derive(Deserialize)]
pub struct NewPasskey {
    ceremony: String,
    credential: RegisterPublicKeyCredential,
    name: String,
}

pub async fn finish_adding_passkey(
    State(state): State<AppState>,
    Json(new): Json<NewPasskey>,
) -> ApiResult<Json<PasskeyInfo>> {
    let passkeys = state.passkeys.clone();
    blocking(move || passkeys.finish_registration(&new.ceremony, &new.credential, &new.name, now()))
        .await
        .map(Json)
}

/// Removes a passkey and signs out the other devices that used it.
pub async fn remove_passkey(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<PasskeyInfo>>> {
    let passkeys = state.passkeys.clone();
    let removed = id.clone();
    blocking(move || passkeys.remove(&removed)).await?;
    state
        .sessions
        .end_started_with(&id, cookie(&headers, SESSION_COOKIE));
    Ok(Json(state.passkeys.list()))
}
