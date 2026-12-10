//! eklenti köprüsü, 127.0.0.1:47321

use crate::manager::Manager;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};

pub const PORT: u16 = 47321;

// chromium'da kimlik sabit, başka eklenti köprüyü kullanamasın. firefox her kurulumda rastgele uuid veriyor, orada kimlikle kilitlenemiyor
fn ext_origin(o: &str) -> bool {
    let o = o.trim_end_matches('/');
    match o.strip_prefix("chrome-extension://") {
        Some(id) => crate::native::CHROME_IDS.contains(&id),
        None => o.starts_with("moz-extension://"),
    }
}

// eklenti her POST'a Origin ekliyor; Origin'siz olanı (yerel betik vs.) ve web sayfasından geleni reddet
fn allowed(h: &HeaderMap) -> bool {
    h.get("origin").and_then(|v| v.to_str().ok()).map(ext_origin).unwrap_or(false)
}

// GET'te Origin her zaman gelmiyor. özel başlığı web sayfası ön kontrolsüz gönderemez, ön kontrolü de cors reddediyor
fn from_ext(h: &HeaderMap) -> bool {
    allowed(h) || h.contains_key("x-trawl")
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AddReq {
    url: String,
    referer: String,
    cookies: String,
    filename: String,
    mode: String,
    title: String,
    page: String,
    size: u64,
    /// panelden seçilen kalite, 0 ise ayardaki varsayılan
    height: u32,
    /// eklentinin yakaladığı gerçek istek başlıkları
    headers: BTreeMap<String, String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RefreshRes {
    id: String,
    candidates: Vec<crate::refresh::Cand>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SiteReq {
    host: String,
    skip: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ProbeReq {
    url: String,
    headers: BTreeMap<String, String>,
}

pub fn show(app: &crate::app::App) {
    app.send(crate::app::Ev::Show);
}

/// uygulamayla gelen eklentinin sürümü
fn ext_version() -> String {
    let m: Value = serde_json::from_str(include_str!("../../extension/manifest.json")).unwrap_or_default();
    m["version"].as_str().unwrap_or("").to_string()
}

fn older(have: &str, want: &str) -> bool {
    let p = |s: &str| s.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    !want.is_empty() && p(have) < p(want)
}

async fn ping(State(m): State<Arc<Manager>>, h: HeaderMap, Query(q): Query<BTreeMap<String, String>>) -> Json<Value> {
    // ping'de sürüm ve tarayıcı da geliyor (GET'te Origin her zaman olmuyor)
    if !from_ext(&h) {
        return Json(json!({"app": "Trawl"}));
    }
    if let Some(v) = q.get("v") {
        if let Some(ua) = h.get("user-agent").and_then(|v| v.to_str().ok()) {
            crate::util::set_browser_ua(ua);
        }
        m.ext_seen.store(crate::model::now(), std::sync::atomic::Ordering::Relaxed);
        *m.ext_info.lock() = (v.chars().take(20).collect(), q.get("b").map(|b| b.chars().take(20).collect()).unwrap_or_default());
        // paketlenmiş eklenti kendiliğinden yenilenmiyor, uygulama güncellense de tarayıcıda eskisi kalıyor
        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let want = ext_version();
        if older(v, &want) && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            m.notice(json!({"type": "ext_old", "have": v.chars().take(20).collect::<String>(), "want": want}));
        }
    }
    let s = m.settings.lock();
    let exts: Vec<String> = s.intercept_exts.split_whitespace().map(|e| e.trim_start_matches('.').to_lowercase()).collect();
    Json(json!({"app": "Trawl", "version": env!("CARGO_PKG_VERSION"), "proto": 2, "intercept": s.intercept, "min_kb": s.min_intercept_kb,
        "exts": exts, "skip": s.intercept_skip, "ask_mb": s.intercept_ask_mb}))
}

async fn add(State(m): State<Arc<Manager>>, h: HeaderMap, Json(r): Json<AddReq>) -> (StatusCode, Json<Value>) {
    if !allowed(&h) || !r.url.starts_with("http") {
        return (StatusCode::FORBIDDEN, Json(json!({"ok": false})));
    }
    let mut hd: BTreeMap<String, String> =
        r.headers.into_iter().filter(|(k, v)| !v.is_empty() && (k == crate::util::BODY_KEY || !crate::util::hop_header(k))).collect();
    if !r.referer.is_empty() && crate::util::hget(&hd, "Referer").is_none() {
        crate::util::hput(&mut hd, "Referer", r.referer.clone());
    }
    if !r.cookies.is_empty() && crate::util::hget(&hd, "Cookie").is_none() {
        crate::util::hput(&mut hd, "Cookie", r.cookies.clone());
    }
    if r.mode == "video" || r.mode == "audio" {
        let s = m.settings.lock().clone();
        let opts = crate::model::MediaOpts {
            mode: r.mode.clone(),
            height: if r.height > 0 { r.height } else { s.default_height },
            container: s.default_container,
            codec: s.default_codec,
            bitrate: s.default_bitrate,
            chapters: true,
            ..Default::default()
        };
        let id = m.add_media(r.url, opts, r.title, String::new(), String::new(), hd, true);
        if m.settings.lock().focus_on_add {
            show(&m.app);
        }
        return (StatusCode::OK, Json(json!({"ok": true, "id": id})));
    }
    if r.mode == "direct" {
        // zaten listedeyse kullanıcı seçsin, açsın ya da yeniden indirsin
        if let Some((id, st, exists)) = m.find_dup(&r.url, &r.filename) {
            let done = st == crate::model::Status::Done;
            if !done || exists {
                m.notice(json!({"type": "dup", "id": id, "done": done, "status": st, "url": r.url, "filename": r.filename, "headers": hd, "page": r.page}));
                show(&m.app);
                return (StatusCode::OK, Json(json!({"ok": true, "id": id, "dup": true})));
            }
        }
        // POST'ta sunucu formu her istekte yeniden işliyor, tek bağlantı daha güvenli
        let conns = if hd.contains_key(crate::util::BODY_KEY) { 1 } else { 0 };
        let id = m.add_http(r.url, r.filename, hd, String::new(), conns, true, r.page);
        if m.settings.lock().focus_on_add {
            show(&m.app);
            m.notice(json!({"type": "added", "id": id}));
        }
        return (StatusCode::OK, Json(json!({"ok": true, "id": id})));
    }
    m.notice(json!({"type": "external", "url": r.url, "headers": hd, "filename": r.filename, "title": r.title, "size": r.size}));
    show(&m.app);
    (StatusCode::OK, Json(json!({"ok": true})))
}

async fn grab(State(m): State<Arc<Manager>>, h: HeaderMap, Json(v): Json<Value>) -> (StatusCode, Json<Value>) {
    if !allowed(&h) {
        return (StatusCode::FORBIDDEN, Json(json!({"ok": false})));
    }
    m.notice(json!({"type": "grab", "data": v}));
    show(&m.app);
    (StatusCode::OK, Json(json!({"ok": true})))
}

async fn probe_stream(h: HeaderMap, Json(r): Json<ProbeReq>) -> (StatusCode, Json<Value>) {
    if !allowed(&h) || !r.url.starts_with("http") {
        return (StatusCode::FORBIDDEN, Json(json!({"ok": false})));
    }
    let hd: BTreeMap<String, String> = r.headers.into_iter().filter(|(k, _)| !crate::util::hop_header(k)).collect();
    match tokio::time::timeout(std::time::Duration::from_secs(30), crate::stream::probe(&r.url, &hd)).await {
        Ok(Ok(si)) => (StatusCode::OK, Json(json!({"ok": true, "info": si}))),
        Ok(Err(e)) => (StatusCode::OK, Json(json!({"ok": false, "error": e.to_string()}))),
        Err(_) => (StatusCode::OK, Json(json!({"ok": false, "error": "zaman aşımı"}))),
    }
}

// popup'taki "bu sitede devralma" anahtarı
async fn site(State(m): State<Arc<Manager>>, h: HeaderMap, Json(r): Json<SiteReq>) -> (StatusCode, Json<Value>) {
    let host = r.host.trim().trim_start_matches("www.").to_lowercase();
    if !allowed(&h) || host.is_empty() || host.contains(['/', ' ']) {
        return (StatusCode::FORBIDDEN, Json(json!({"ok": false})));
    }
    let mut s = m.settings.lock().clone();
    s.intercept_skip.retain(|x| *x != host);
    if r.skip {
        s.intercept_skip.push(host);
    }
    m.set_settings(s.clone());
    m.app.send(crate::app::Ev::Settings(s.clone()));
    (StatusCode::OK, Json(json!({"ok": true, "skip": s.intercept_skip})))
}

// eklenti bekleyen tazeleme işlerini buradan çekiyor (30 sn'de bir)
async fn jobs(State(m): State<Arc<Manager>>, h: HeaderMap) -> (StatusCode, Json<Value>) {
    if !allowed(&h) {
        return (StatusCode::FORBIDDEN, Json(json!({"ok": false})));
    }
    (StatusCode::OK, Json(json!({"ok": true, "jobs": crate::refresh::take(&m)})))
}

async fn refresh_result(State(m): State<Arc<Manager>>, h: HeaderMap, Json(r): Json<RefreshRes>) -> (StatusCode, Json<Value>) {
    if !allowed(&h) {
        return (StatusCode::FORBIDDEN, Json(json!({"ok": false})));
    }
    let ok = crate::refresh::result(m, r.id, r.candidates).await;
    (StatusCode::OK, Json(json!({"ok": ok})))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct InstanceReq {
    url: String,
}

/// ikinci kez açılan Trawl buraya haber verip kapanıyor. web sayfası özel başlığı ön kontrolsüz yollayamaz
async fn instance(State(m): State<Arc<Manager>>, h: HeaderMap, Json(r): Json<InstanceReq>) -> StatusCode {
    if h.contains_key("origin") || h.get("x-trawl-instance").is_none() {
        return StatusCode::FORBIDDEN;
    }
    show(&m.app);
    if r.url.starts_with("http") {
        m.notice(json!({"type": "external", "url": r.url}));
    }
    StatusCode::OK
}

/// zaten açık bir Trawl varsa öne getirir, true dönerse bu örnek kapanmalı
pub fn hand_off(url: Option<&str>) -> bool {
    use std::io::{Read, Write};
    // geliştirirken asıl Trawl açıkken ikinci kopya denenebilsin
    if cfg!(debug_assertions) && std::env::var_os("TRAWL_DEMO").is_some() {
        return false;
    }
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], PORT).into(), std::time::Duration::from_millis(400)) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let body = json!({"url": url.unwrap_or("")}).to_string();
    let req = format!("POST /instance HTTP/1.1\r\nHost: 127.0.0.1\r\nx-trawl-instance: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 32];
    let n = s.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200")
}

async fn show_req(State(m): State<Arc<Manager>>, h: HeaderMap) -> StatusCode {
    if !allowed(&h) {
        return StatusCode::FORBIDDEN;
    }
    show(&m.app);
    StatusCode::OK
}

pub async fn serve(m: Arc<Manager>) {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|o: &HeaderValue, _| o.to_str().map(ext_origin).unwrap_or(false)))
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([axum::http::header::CONTENT_TYPE, axum::http::HeaderName::from_static("x-trawl")]);
    let app = Router::new()
        .route("/ping", get(ping))
        .route("/add", post(add))
        .route("/grab", post(grab))
        .route("/probe-stream", post(probe_stream))
        .route("/site", post(site))
        .route("/jobs", post(jobs))
        .route("/refresh-result", post(refresh_result))
        .route("/show", post(show_req))
        .route("/instance", post(instance))
        .layer(cors)
        .with_state(m.clone());
    // önceki örnek yeni kapanıyorsa port bir an dolu kalabiliyor
    let mut last = String::new();
    for _ in 0..10 {
        match tokio::net::TcpListener::bind(("127.0.0.1", PORT)).await {
            Ok(l) => {
                let _ = axum::serve(l, app).await;
                return;
            }
            Err(e) => last = e.to_string(),
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    let msg = format!("Tarayıcı eklentisi bağlanamıyor: {PORT} numaralı port başka bir program tarafından kullanılıyor ({last}).");
    *m.bridge_err.lock() = msg.clone();
    m.notice(json!({"type": "bridge", "error": msg}));
}

#[cfg(test)]
mod tests {
    #[test]
    fn ext_older() {
        assert!(super::older("1.7.0", "1.7.1") && super::older("1.6.9", "1.7.0") && super::older("1.7", "1.7.1"));
        assert!(!super::older("1.7.1", "1.7.1") && !super::older("1.10.0", "1.9.0") && !super::older("1.0", ""));
        assert!(!super::ext_version().is_empty());
    }

    #[test]
    fn only_trawl_extension_origin() {
        let id = crate::native::CHROME_IDS[0];
        assert!(super::ext_origin(&format!("chrome-extension://{id}")));
        assert!(super::ext_origin(&format!("chrome-extension://{id}/")));
        assert!(!super::ext_origin("chrome-extension://baskabireklentikimligi"));
        assert!(!super::ext_origin("https://kotu.site"));
        assert!(!super::ext_origin("extension://x"));
    }
}
