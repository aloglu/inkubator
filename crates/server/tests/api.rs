mod authenticator;

use std::io::Cursor;

use authenticator::Authenticator;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use inkubator_server::{codes, router, AppState, Config};
use serde_json::{json, Value};
use tower::ServiceExt;

const HOST: &str = "inkubator.local";
/// Browsers only allow passkeys here, not at `http://inkubator.local`. The server
/// sees plain http from a proxy that does not say so, such as `tailscale serve`.
const SITE: &str = "https://inkubator.local";

struct Server {
    app: Router,
    dir: tempfile::TempDir,
}

fn server() -> Server {
    server_in(tempfile::tempdir().unwrap())
}

fn server_in(dir: tempfile::TempDir) -> Server {
    let config = Config::from_lookup(|key| match key {
        "INKUBATOR_DATA_DIR" => Some(dir.path().display().to_string()),
        "INKUBATOR_WEB_DIR" => Some(dir.path().join("web").display().to_string()),
        _ => None,
    })
    .unwrap();
    let app = router(AppState::new(config).unwrap());
    Server { app, dir }
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }
}

impl Server {
    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        Reply {
            status,
            headers,
            bytes,
        }
    }

    /// Signs in the way a new owner does: a setup code, a passkey, a sign-in.
    async fn login(&self) -> String {
        self.login_with(&mut Authenticator::new()).await
    }

    async fn login_with(&self, device: &mut Authenticator) -> String {
        let code = codes::create(self.dir.path(), None).unwrap();
        let added = self.set_up(&code, device).await;
        assert_eq!(added.status, StatusCode::OK, "{:?}", added.json());
        self.sign_in(device).await
    }

    async fn start_setup(&self, site: &str, code: &str) -> Reply {
        self.post_from(site, "/auth/setup/start", None, json!({ "code": code }))
            .await
    }

    /// Adds a passkey with a setup code.
    async fn set_up(&self, code: &str, device: &mut Authenticator) -> Reply {
        let start = self.start_setup(SITE, code).await;
        if start.status != StatusCode::OK {
            return start;
        }
        self.finish_setup(code, &start.json(), device).await
    }

    async fn finish_setup(&self, code: &str, prompt: &Value, device: &mut Authenticator) -> Reply {
        let mut answer = new_passkey(prompt, device);
        answer["code"] = json!(code);
        self.post_from(SITE, "/auth/setup/finish", None, answer)
            .await
    }

    async fn sign_in(&self, device: &mut Authenticator) -> String {
        let prompt = self.passkey_prompt().await;
        let reply = self
            .answer(&prompt, device.sign(&prompt["options"], SITE))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.json());
        session_of(&reply)
    }

    async fn is_signed_in(&self, cookie: &str) -> bool {
        self.send(get("/api/collection", Some(cookie))).await.status == StatusCode::OK
    }

    async fn post_from(&self, site: &str, uri: &str, cookie: Option<&str>, body: Value) -> Reply {
        let mut builder = Request::post(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::HOST, site.split_once("://").unwrap().1)
            .header(header::ORIGIN, site);
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        self.send(builder.body(Body::from(body.to_string())).unwrap())
            .await
    }

    async fn add_passkey(&self, cookie: &str, device: &mut Authenticator) -> Reply {
        let start = self
            .post_from(SITE, "/api/passkeys/start", Some(cookie), json!({}))
            .await;
        assert_eq!(start.status, StatusCode::OK, "{:?}", start.json());
        let answer = new_passkey(&start.json(), device);
        self.post_from(SITE, "/api/passkeys/finish", Some(cookie), answer)
            .await
    }

    /// Starts a passkey sign-in and returns the prompt for the device.
    async fn passkey_prompt(&self) -> Value {
        let start = self
            .post_from(SITE, "/auth/passkey/start", None, json!({}))
            .await;
        assert_eq!(start.status, StatusCode::OK, "{:?}", start.json());
        start.json()
    }

    async fn answer(&self, prompt: &Value, credential: Value) -> Reply {
        self.post_from(
            SITE,
            "/auth/passkey/finish",
            None,
            json!({ "ceremony": prompt["ceremony"], "credential": credential }),
        )
        .await
    }

    async fn collection(&self, cookie: &str) -> Value {
        self.send(get("/api/collection", Some(cookie))).await.json()
    }

    async fn command(&self, cookie: &str, command: Value) -> Reply {
        let revision = self.collection(cookie).await["revision"].clone();
        self.send(json_request(
            "POST",
            "/api/commands",
            Some(cookie),
            json!({ "command": command, "revision": revision }),
        ))
        .await
    }
}

/// What a browser sends back once the device made a passkey.
fn new_passkey(prompt: &Value, device: &mut Authenticator) -> Value {
    json!({
        "ceremony": prompt["ceremony"],
        "credential": device.create(&prompt["options"], SITE),
        "name": "Phone",
    })
}

fn session_of(reply: &Reply) -> String {
    let cookie = reply.headers[header::SET_COOKIE].to_str().unwrap();
    for part in ["HttpOnly", "SameSite=Lax", "Secure"] {
        assert!(cookie.contains(part), "{cookie}");
    }
    cookie.split(';').next().unwrap().to_string()
}

fn get(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut builder = Request::get(uri);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    builder.body(Body::empty()).unwrap()
}

fn json_request(method: &str, uri: &str, cookie: Option<&str>, body: Value) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::HOST, HOST)
        .header(header::ORIGIN, "http://inkubator.local");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

fn bytes_request(uri: &str, cookie: &str, bytes: Vec<u8>) -> Request<Body> {
    Request::post(uri)
        .header(header::COOKIE, cookie)
        .header(header::HOST, HOST)
        .body(Body::from(bytes))
        .unwrap()
}

fn pen(id: &str, price: f64) -> Value {
    json!({
        "id": id, "brand": "Pelikan", "model": "M800", "color_name": "Green Stripe",
        "colors": ["#2f6b3a"], "nib_size": "B", "nib_material": "18k gold",
        "body_material": "Resin", "filling_systems": ["Piston"], "price": price,
        "purchased_on": null, "purchased_from": "A friend", "notes": "",
        "images": [], "created_at": 1, "updated_at": 1
    })
}

fn ink(id: &str) -> Value {
    json!({
        "id": id, "brand": "J. Herbin", "line": "1670", "name": "Emerald of Chivor",
        "kind": "bottle", "volume_ml": 50.0, "amount": 1, "price": 28.0,
        "base_color": "#0f6b5c", "sheen_color": "#c2502e", "shimmer": "gold",
        "sheen": "high", "shading": "high", "water_resistance": "none", "flow": "average",
        "lubrication": "low", "dry_time_seconds": 30, "base_types": ["dye", "shimmer"],
        "paper": ["friendly"], "notes": "", "images": [], "created_at": 1, "updated_at": 1
    })
}

fn png() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(64, 48, image::Rgb([47, 107, 58]));
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn admin_endpoints_need_a_sign_in() {
    let s = server();
    let reply = s.send(get("/api/collection", None)).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.json()["code"], "unauthorized");
    assert_eq!(
        s.send(get("/api/health", None)).await.status,
        StatusCode::OK
    );
    let private = s.send(get("/api/public", None)).await;
    assert_eq!(
        private.status,
        StatusCode::NOT_FOUND,
        "the showcase starts off"
    );
    assert_eq!(private.json()["code"], "showcase_off");

    let cookie = s.login().await;
    let state = s.collection(&cookie).await;
    assert_eq!(state["revision"], "empty");
    assert_eq!(state["collection"]["schema_version"], 3);

    let reply = s
        .send(json_request(
            "POST",
            "/auth/logout",
            Some(&cookie),
            json!({}),
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        s.send(get("/api/collection", Some(&cookie))).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn a_setup_code_adds_one_passkey_and_signs_nobody_in() {
    let s = server();
    let code = codes::create(s.dir.path(), None).unwrap();
    let wrong = s.start_setup(SITE, "0000-0000-0000").await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.json()["code"], "bad_code");

    // Both prompts are open before the code is used.
    let first = s.start_setup(SITE, &code).await.json();
    let second = s.start_setup(SITE, &code).await.json();
    let mut phone = Authenticator::new();
    let guessed = s.finish_setup("0000-0000-0000", &first, &mut phone).await;
    assert_eq!(guessed.json()["code"], "bad_code", "checked at the end too");
    let added = s.finish_setup(&code, &first, &mut phone).await;
    assert_eq!(added.status, StatusCode::OK, "{:?}", added.json());
    assert!(!added.headers.contains_key(header::SET_COOKIE));

    let mut another = Authenticator::new();
    let late = s.finish_setup(&code, &second, &mut another).await;
    assert_eq!(late.json()["code"], "bad_code", "used up");
    let again = s.set_up(&code, &mut another).await;
    assert_eq!(again.json()["code"], "bad_code");

    let cookie = s.sign_in(&mut phone).await;
    assert!(s.is_signed_in(&cookie).await);
    let listed = s.send(get("/api/passkeys", Some(&cookie))).await.json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn nothing_but_a_passkey_signs_in() {
    let s = server();
    let code = codes::create(s.dir.path(), None).unwrap();
    for uri in ["/auth/code", "/auth/login"] {
        let reply = s
            .post_from(
                SITE,
                uri,
                None,
                json!({ "code": code, "username": "admin", "password": code }),
            )
            .await;
        assert!(!reply.status.is_success(), "{uri}: {}", reply.status);
        assert!(!reply.headers.contains_key(header::SET_COOKIE));
    }
    // Over plain http, not even a good code gets anywhere.
    for site in ["http://192.168.1.20:8080", "http://inkubator.local"] {
        let reply = s.start_setup(site, &code).await;
        assert_eq!(reply.json()["code"], "passkeys_unavailable", "{site}");
    }
}

#[tokio::test]
async fn a_passkey_signs_in_until_it_is_removed() {
    let s = server();
    let mut laptop = Authenticator::new();
    let first = s.login_with(&mut laptop).await;
    let mut phone = Authenticator::new();
    let added = s.add_passkey(&first, &mut phone).await;
    assert_eq!(added.status, StatusCode::OK, "{:?}", added.json());
    let id = added.json()["id"].as_str().unwrap().to_string();

    let session = s.send(get("/auth/session", None)).await;
    assert_eq!(session.json()["has_passkey"], false, "no Host header");
    let here = Request::get("/auth/session")
        .header(header::HOST, HOST)
        .body(Body::empty())
        .unwrap();
    assert_eq!(s.send(here).await.json()["has_passkey"], true);

    let prompt = s.passkey_prompt().await;
    let answer = phone.sign(&prompt["options"], SITE);
    let reply = s.answer(&prompt, answer.clone()).await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.json());
    let on_phone = session_of(&reply);
    assert!(s.is_signed_in(&on_phone).await);
    assert_eq!(
        s.answer(&prompt, answer).await.json()["code"],
        "passkey_expired",
        "an answer works once"
    );
    let listed = s.send(get("/api/passkeys", Some(&first))).await.json();
    assert_eq!(listed[1]["name"], "Phone");
    assert_eq!(listed[1]["site"], HOST);
    assert!(listed[1]["last_used_at"].is_i64());
    assert!(
        listed[1].get("passkey").is_none(),
        "keys stay on the server"
    );

    // Removing it signs out the device that used it, not the others.
    let remove = || {
        json_request(
            "DELETE",
            &format!("/api/passkeys/{id}"),
            Some(&first),
            json!({}),
        )
    };
    let left = s.send(remove()).await.json();
    assert_eq!(left.as_array().unwrap().len(), 1);
    assert_eq!(s.send(remove()).await.status, StatusCode::NOT_FOUND);
    assert!(!s.is_signed_in(&on_phone).await);
    assert!(s.is_signed_in(&first).await);
    let prompt = s.passkey_prompt().await;
    let removed = phone.sign(&prompt["options"], SITE);
    assert_eq!(
        s.answer(&prompt, removed).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn passkeys_outlive_a_restart() {
    let s = server();
    let mut phone = Authenticator::new();
    let before = s.login_with(&mut phone).await;

    let Server { app, dir } = s;
    drop(app);
    let s = server_in(dir);
    assert!(!s.is_signed_in(&before).await);
    let cookie = s.sign_in(&mut phone).await;
    assert!(s.is_signed_in(&cookie).await);
}

#[tokio::test]
async fn wrong_passkey_answers_are_refused() {
    let s = server();
    let mut phone = Authenticator::new();
    s.login_with(&mut phone).await;

    let prompt = s.passkey_prompt().await;
    let mut stranger = phone.with_another_key();
    let forged = stranger.sign(&prompt["options"], SITE);
    assert_eq!(
        s.answer(&prompt, forged).await.status,
        StatusCode::UNAUTHORIZED,
        "signed with another key"
    );

    let prompt = s.passkey_prompt().await;
    let phished = phone.sign(&prompt["options"], "https://evil.example");
    assert_eq!(
        s.answer(&prompt, phished).await.status,
        StatusCode::UNAUTHORIZED,
        "made on another site"
    );

    let old = s.passkey_prompt().await;
    let new = s.passkey_prompt().await;
    let replayed = phone.sign(&old["options"], SITE);
    assert_eq!(
        s.answer(&new, replayed).await.status,
        StatusCode::UNAUTHORIZED,
        "an answer to another prompt"
    );

    let prompt = s.passkey_prompt().await;
    phone.verifies_user = false;
    let unverified = phone.sign(&prompt["options"], SITE);
    assert_eq!(
        s.answer(&prompt, unverified).await.status,
        StatusCode::UNAUTHORIZED,
        "no fingerprint, face or PIN"
    );
}

#[tokio::test]
async fn passkeys_belong_to_one_address_and_need_a_sign_in_to_add() {
    let s = server();
    s.login().await;

    let elsewhere = s
        .post_from(
            "https://pens.example.com",
            "/auth/passkey/start",
            None,
            json!({}),
        )
        .await;
    assert_eq!(elsewhere.json()["code"], "no_passkey");
    let plain = s
        .post_from(
            "http://192.168.1.20:8080",
            "/auth/passkey/start",
            None,
            json!({}),
        )
        .await;
    assert_eq!(plain.json()["code"], "passkeys_unavailable");
    for (method, uri) in [
        ("GET", "/api/passkeys"),
        ("POST", "/api/passkeys/start"),
        ("POST", "/api/passkeys/finish"),
        ("DELETE", "/api/passkeys/x"),
    ] {
        let reply = s.send(json_request(method, uri, None, json!({}))).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
}

#[tokio::test]
async fn cross_site_changes_are_refused() {
    let s = server();
    let cookie = s.login().await;
    let request = Request::post("/api/commands")
        .header(header::COOKIE, &cookie)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, "https://evil.example")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    assert_eq!(s.send(request).await.status, StatusCode::FORBIDDEN);

    let request = Request::post("/auth/logout")
        .header(header::COOKIE, &cookie)
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    assert_eq!(s.send(request).await.status, StatusCode::FORBIDDEN);

    // Another site with the same host name on a different port is still another site.
    let request = Request::post("/auth/logout")
        .header(header::COOKIE, &cookie)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, "http://inkubator.local:9999")
        .body(Body::empty())
        .unwrap();
    assert_eq!(s.send(request).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn commands_change_the_collection_and_report_conflicts() {
    let s = server();
    let cookie = s.login().await;
    assert_eq!(
        s.command(
            &cookie,
            json!({ "type": "save_pen", "pen": pen("pen_1", 560.0) })
        )
        .await
        .status,
        StatusCode::OK
    );
    assert_eq!(
        s.command(&cookie, json!({ "type": "save_ink", "ink": ink("ink_1") }))
            .await
            .status,
        StatusCode::OK
    );
    let reply = s
        .command(
            &cookie,
            json!({ "type": "ink_pen", "pen_id": "pen_1", "ink_id": "ink_1" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let fills = &reply.json()["collection"]["fills"];
    assert_eq!(fills[0]["ink_id"], "ink_1");
    assert!(fills[0]["emptied_at"].is_null());

    // Business rules come back as readable errors.
    let reply = s
        .command(&cookie, json!({ "type": "delete_ink", "id": "ink_1" }))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.json()["code"], "ink_in_use");

    // A window holding an old revision is told to reload.
    let reply = s
        .send(json_request(
            "POST",
            "/api/commands",
            Some(&cookie),
            json!({ "command": { "type": "flush_pen", "pen_id": "pen_1" }, "revision": "empty" }),
        ))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.json()["code"], "conflict");
    assert!(reply.json()["revision"].is_string());
}

#[tokio::test]
async fn photos_upload_attach_serve_and_retire() {
    let s = server();
    let cookie = s.login().await;
    let reply = s
        .send(bytes_request(
            "/api/uploads/pens?name=Pelikan%20M800",
            &cookie,
            png(),
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let path = reply.json()["path"].as_str().unwrap().to_string();
    assert_eq!(path, "pens/pelikan-m800.webp");

    let mut with_photo = pen("pen_1", 560.0);
    with_photo["images"] = json!([{ "id": "img_1", "path": path, "primary": true, "rotation": 0, "focus_x": 0.5, "focus_y": 0.5, "zoom": 1.0 }]);
    s.command(&cookie, json!({ "type": "save_pen", "pen": with_photo }))
        .await;

    let photo = s
        .send(get(&format!("/api/photos/{path}"), Some(&cookie)))
        .await;
    assert_eq!(photo.status, StatusCode::OK);
    assert_eq!(photo.headers[header::CONTENT_TYPE], "image/webp");
    assert_eq!(
        s.send(get(&format!("/api/thumbs/{path}"), Some(&cookie)))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        s.send(get(&format!("/api/photos/{path}"), None))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        s.send(get(
            "/api/photos/pens/..%2F..%2Finkubator.json",
            Some(&cookie)
        ))
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Removing the photo from the pen retires the file.
    let reply = s
        .command(
            &cookie,
            json!({ "type": "save_pen", "pen": pen("pen_1", 560.0) }),
        )
        .await;
    assert_eq!(reply.json()["retired_photos"], json!([path]));
    assert_eq!(
        s.send(get(&format!("/api/photos/{path}"), Some(&cookie)))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let reply = s
        .send(bytes_request(
            "/api/uploads/pens",
            &cookie,
            b"text".to_vec(),
        ))
        .await;
    assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let reply = s
        .send(bytes_request("/api/uploads/notes", &cookie, png()))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_showcase_only_shows_what_is_allowed() {
    let s = server();
    let cookie = s.login().await;
    let photo = s
        .send(bytes_request("/api/uploads/pens?name=M800", &cookie, png()))
        .await
        .json()["path"]
        .as_str()
        .unwrap()
        .to_string();
    let mut with_photo = pen("pen_1", 560.0);
    with_photo["images"] = json!([{ "id": "img_1", "path": photo, "primary": true, "rotation": 0, "focus_x": 0.5, "focus_y": 0.5, "zoom": 1.0 }]);
    s.command(&cookie, json!({ "type": "save_pen", "pen": with_photo }))
        .await;

    // Off: neither the collection nor its photos are public.
    let photo_url = format!("/public/photos/{photo}");
    assert_eq!(
        s.send(get(&photo_url, None)).await.status,
        StatusCode::NOT_FOUND
    );

    let mut settings = s.collection(&cookie).await["collection"]["settings"].clone();
    settings["showcase"]["enabled"] = json!(true);
    s.command(
        &cookie,
        json!({ "type": "update_settings", "settings": settings }),
    )
    .await;

    let public = s.send(get("/api/public", None)).await.json();
    assert_eq!(public["show_pens"], true);
    assert_eq!(public["pens"][0]["model"], "M800");
    assert!(
        public["pens"][0]["price"].is_null(),
        "prices hidden by default"
    );
    assert_eq!(public["pens"][0]["purchased_from"], "");
    assert!(public.get("settings").is_none());
    assert_eq!(
        s.send(get(&format!("/public/photos/{photo}"), None))
            .await
            .status,
        StatusCode::OK
    );

    // Hide pens: their photos stop being served too.
    let mut settings = s.collection(&cookie).await["collection"]["settings"].clone();
    settings["showcase"]["show_pens"] = json!(false);
    s.command(
        &cookie,
        json!({ "type": "update_settings", "settings": settings }),
    )
    .await;
    assert_eq!(
        s.send(get("/api/public", None)).await.json()["pens"],
        json!([])
    );
    assert_eq!(
        s.send(get(&format!("/public/photos/{photo}"), None))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn backups_export_and_restore() {
    let s = server();
    let cookie = s.login().await;
    s.command(
        &cookie,
        json!({ "type": "save_pen", "pen": pen("pen_1", 560.0) }),
    )
    .await;

    let export = s.send(get("/api/backups/export", Some(&cookie))).await;
    assert_eq!(export.status, StatusCode::OK);
    assert_eq!(export.headers[header::CONTENT_TYPE], "application/zip");
    assert_eq!(
        export.headers[header::CONTENT_LENGTH],
        export.bytes.len().to_string()
    );
    assert!(
        !s.dir.path().join("backups").read_dir().unwrap().any(|f| f
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".export-")),
        "the temporary file is gone once sent"
    );
    assert!(export.headers[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .starts_with("attachment; filename=\"inkubator-backup-"));

    s.command(&cookie, json!({ "type": "delete_pen", "id": "pen_1" }))
        .await;
    let revision = s.collection(&cookie).await["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let restore = s
        .send(bytes_request(
            &format!("/api/backups/restore?revision={revision}"),
            &cookie,
            export.bytes.clone(),
        ))
        .await;
    assert_eq!(restore.status, StatusCode::OK, "{:?}", restore.json());
    assert_eq!(restore.json()["collection"]["pens"][0]["id"], "pen_1");
    assert_eq!(restore.json()["damaged_photos"], json!([]));

    let backups = s.send(get("/api/backups", Some(&cookie))).await.json();
    assert_eq!(
        backups["scheduled"].as_array().unwrap().len(),
        1,
        "the safety backup"
    );

    let reply = s
        .send(bytes_request(
            &format!("/api/backups/restore?revision={revision}"),
            &cookie,
            b"junk".to_vec(),
        ))
        .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.json()["code"], "bad_backup");

    // `revision` is stale now that the restore changed the collection.
    let reply = s
        .send(bytes_request(
            &format!("/api/backups/restore?revision={revision}"),
            &cookie,
            export.bytes,
        ))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn photos_no_backup_can_hold_are_reported() {
    let s = server();
    let cookie = s.login().await;
    let photo = s
        .send(bytes_request("/api/uploads/pens?name=M800", &cookie, png()))
        .await
        .json()["path"]
        .clone();
    let mut with_photo = pen("pen_1", 560.0);
    with_photo["images"] = json!([{ "id": "img_1", "path": photo, "primary": true, "rotation": 0, "focus_x": 0.5, "focus_y": 0.5, "zoom": 1.0 }]);
    let save = json!({ "type": "save_pen", "pen": with_photo });
    assert_eq!(s.command(&cookie, save).await.status, StatusCode::OK);
    let list = || s.send(get("/api/backups", Some(&cookie)));
    let fine = list().await.json();
    assert_eq!(fine["missing_photos"], json!([]));
    assert!(fine["problem"].is_null());

    std::fs::remove_file(s.dir.path().join("images").join(photo.as_str().unwrap())).unwrap();
    assert_eq!(list().await.json()["missing_photos"], json!([photo]));
    let export = s.send(get("/api/backups/export", Some(&cookie))).await;
    assert_eq!(export.status, StatusCode::OK, "{:?}", export.json());

    with_photo["images"][0]["path"] = json!("pens/nowhere.webp");
    let save = json!({ "type": "save_pen", "pen": with_photo });
    assert_eq!(
        s.command(&cookie, save).await.json()["code"],
        "no_such_photo"
    );
}

#[tokio::test]
async fn unknown_api_paths_answer_in_json() {
    let s = server();
    let reply = s.send(get("/api/nope", None)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.json()["code"], "not_found");
    assert_eq!(reply.headers[header::X_FRAME_OPTIONS], "DENY");
}

#[tokio::test]
async fn update_checks_need_a_sign_in_and_can_be_turned_off() {
    let s = server();
    assert_eq!(
        s.send(get("/api/update", None)).await.status,
        StatusCode::UNAUTHORIZED
    );

    let cookie = s.login().await;
    let mut settings = s.collection(&cookie).await["collection"]["settings"].clone();
    assert_eq!(settings["check_for_updates"], true, "on by default");
    settings["check_for_updates"] = json!(false);
    s.command(
        &cookie,
        json!({ "type": "update_settings", "settings": settings }),
    )
    .await;

    // Off, nothing is asked of GitHub.
    let status = s.send(get("/api/update", Some(&cookie))).await.json();
    assert_eq!(
        status,
        json!({
            "current": env!("CARGO_PKG_VERSION"),
            "checking": false,
            "latest": null,
            "checked_at": null,
            "available": false,
        })
    );
}
