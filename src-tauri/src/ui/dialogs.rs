//! ekle, seçici, ayarlar ve eklenti pencereleri
use super::*;
use crate::model::{Login, Rule};
use std::collections::BTreeMap;

const STEPS: usize = 4;
const SET_LIMITS: [u64; 9] = [0, 256, 512, 1024, 2048, 5120, 10240, 25600, 51200];
const ASK: [u64; 8] = [0, 10, 50, 100, 250, 500, 1024, 2048];
const HOSTC: [u32; 5] = [4, 8, 16, 32, 0];
const HEIGHTS: [u32; 5] = [2160, 1440, 1080, 720, 480];
const CONTAINERS: [&str; 3] = ["mp4", "mkv", "webm"];
const CODECS: [&str; 4] = ["mp3", "m4a", "opus", "flac"];
const BITRATES: [u32; 4] = [320, 256, 192, 128];
const COOKIES: [&str; 4] = ["", "firefox", "brave", "opera"];
const AFTER: [&str; 5] = ["none", "sleep", "hibernate", "shutdown", "quit"];
const THEMES: [&str; 3] = ["system", "light", "dark"];
const ACCENTS: [&str; 3] = ["cobalt", "signal", "moss"];
const DENSITY: [&str; 3] = ["compact", "default", "comfortable"];
const MOTION: [&str; 4] = ["system", "full", "reduced", "off"];
const LANGS: [&str; 2] = ["tr", "en"];
const TABS: [(&str, &str, &str); 8] = [
    ("genel", "Genel", "klasör konum türe göre pano tepsi windows oturum başlat sürdür bildirim ses bitince uyku kapat"),
    ("indirme", "İndirme", "bağlantı aynı anda hız sınır sunucu saat gündüz proxy zamanlayıcı"),
    ("medya", "Video ve ses", "video kalite kapsayıcı mp4 mkv ses biçim mp3 bit hızı çerez tarayıcı oturum yaş"),
    ("gorunum", "Görünüm", "tema açık koyu sistem vurgu renk hareket animasyon yoğunluk satır dil language"),
    ("tarayici", "Tarayıcı", "eklenti chrome devral alt sınır sor tür uzantı site alt tık"),
    ("kurallar", "Klasör ve giriş", "kural klasör uzantı site giriş kullanıcı şifre parola yetki"),
    ("bilesen", "Bileşenler", "yt-dlp ffmpeg deno bileşen kur güncelle otomatik"),
    ("hakkinda", "Hakkında", "sürüm lisans"),
];

#[derive(Default)]
pub(crate) struct Dialogs {
    // ekle
    res: Value,
    headers: BTreeMap<String, String>,
    filename: String,
    picked: HashSet<usize>,
    more: bool,
    subs: Vec<String>,
    batch: Vec<String>,
    step_timer: Option<slint::Timer>,
    gen: u64,
    // seçici
    page: Value,
    gheaders: BTreeMap<String, String>,
    gpicked: HashSet<String>,
    gshown: Vec<String>,
    // eklenti ve ayarlar
    ext_timer: Option<slint::Timer>,
    saved_timer: Option<slint::Timer>,
    prog: HashMap<String, Value>,
    auto_folder: String,
}

fn idx<T: PartialEq>(a: &[T], v: &T) -> i32 {
    a.iter().position(|x| x == v).unwrap_or(0) as i32
}

fn pick_folder(start: String, done: impl FnOnce(&mut Ctl, String) + Send + 'static) {
    app::spawn(async move {
        let mut d = rfd::AsyncFileDialog::new();
        if !start.is_empty() {
            d = d.set_directory(&start);
        }
        if let Some(f) = d.pick_folder().await {
            let p = f.path().to_string_lossy().to_string();
            later(move |c| done(c, p));
        }
    });
}

pub(super) fn wire(w: &MainWindow) {
    let a = w.global::<Add>();
    a.on_analyze(|u| {
        with(|c| analyze(c, u.to_string()));
    });
    a.on_install(|| {
        with(|c| {
            c.w.global::<Add>().set_installing(true);
            let app = c.m.app.clone();
            app::spawn(async move {
                let r = crate::tools_install(app, "all".into()).await;
                later(move |c| {
                    c.w.global::<Add>().set_installing(false);
                    match r {
                        Ok(()) => {
                            super::refresh_tools();
                            let u = c.w.global::<Add>().get_input().to_string();
                            analyze(c, u);
                        }
                        Err(e) => c.w.global::<Add>().set_err(ss(t(&e))),
                    }
                });
            });
        });
    });
    a.on_pick_folder(|| {
        with(|c| {
            let cur = c.w.global::<Add>().get_folder().to_string();
            let start = if cur.is_empty() { c.settings.folder.clone() } else { cur };
            pick_folder(start, |c, p| {
                c.w.global::<Add>().set_folder(ss(p));
            });
        });
    });
    a.on_go(|start| {
        with(|c| go(c, start));
    });
    a.on_toggle_more(|| {
        with(|c| {
            c.dlg.more = !c.dlg.more;
            add_view(c);
        });
    });
    a.on_set_mode(|m| {
        with(|c| {
            c.w.global::<Add>().set_mode(m);
            add_view(c);
        });
    });
    a.on_toggle_sub(|i| {
        with(|c| {
            if let Some(l) = c.dlg.res["media"]["subs"].get(i as usize).and_then(|x| x.as_str()).map(String::from) {
                if let Some(p) = c.dlg.subs.iter().position(|x| *x == l) {
                    c.dlg.subs.remove(p);
                } else {
                    c.dlg.subs.push(l);
                }
            }
            add_view(c);
        });
    });
    a.on_toggle_entry(|i| {
        with(|c| {
            let i = i as usize;
            if !c.dlg.picked.remove(&i) {
                c.dlg.picked.insert(i);
            }
            add_view(c);
        });
    });
    a.on_toggle_all(|| {
        with(|c| {
            let n = c.dlg.res["media"]["entries"].as_array().map(|a| a.len()).unwrap_or(0);
            c.dlg.picked = if c.dlg.picked.len() == n { HashSet::new() } else { (0..n).collect() };
            add_view(c);
        });
    });
    a.on_open_grabber(|| {
        with(|c| {
            let page = c.dlg.res["page"].clone();
            let h = c.dlg.headers.clone();
            if page.is_object() {
                open_grab_with(c, page, h);
            }
        });
    });
    a.on_open_existing(|| {
        with(|c| {
            if let Some(id) = dup(c).map(|t| t.id.clone()) {
                c.open_task(&id);
                c.close_modal();
            }
        });
    });
    a.on_close(|| {
        with(|c| c.close_modal());
    });
    a.on_changed(|| {
        with(add_view);
    });

    let g = w.global::<Grab>();
    g.on_set_tab(|k| {
        with(|c| {
            c.w.global::<Grab>().set_tab(k);
            grab_view(c);
        });
    });
    g.on_set_q(|q| {
        with(|c| {
            c.w.global::<Grab>().set_q(q);
            grab_view(c);
        });
    });
    g.on_toggle_min(|| {
        with(|c| {
            let g = c.w.global::<Grab>();
            g.set_min_size(!g.get_min_size());
            grab_view(c);
        });
    });
    g.on_toggle(|i| {
        with(|c| {
            if let Some(u) = c.dlg.gshown.get(i as usize).cloned() {
                if !c.dlg.gpicked.remove(&u) {
                    c.dlg.gpicked.insert(u);
                }
            }
            grab_view(c);
        });
    });
    g.on_toggle_all(|| {
        with(|c| {
            let all = !c.dlg.gshown.is_empty() && c.dlg.gshown.iter().all(|u| c.dlg.gpicked.contains(u));
            for u in c.dlg.gshown.clone() {
                if all {
                    c.dlg.gpicked.remove(&u);
                } else {
                    c.dlg.gpicked.insert(u);
                }
            }
            grab_view(c);
        });
    });
    g.on_deep(|d| {
        with(|c| deep(c, d));
    });
    g.on_download(|| {
        with(grab_download);
    });
    g.on_clear_filters(|| {
        with(|c| {
            let g = c.w.global::<Grab>();
            g.set_q("".into());
            g.set_tab("all".into());
            g.set_min_size(false);
            grab_view(c);
        });
    });
    g.on_close(|| {
        with(|c| c.close_modal());
    });

    let f = w.global::<Cfg>();
    f.on_set_bool(|k, v| {
        with(|c| set_bool(c, &k, v));
    });
    f.on_set_int(|k, v| {
        with(|c| set_int(c, &k, v));
    });
    f.on_set_str(|k, v| {
        with(|c| set_str(c, &k, v.to_string()));
    });
    f.on_search(|q| {
        with(|c| search(c, &q));
    });
    f.on_pick_folder(|i| {
        with(|c| {
            let start = if i < 0 { c.settings.folder.clone() } else { c.settings.rules.get(i as usize).map(|r| r.folder.clone()).filter(|f| !f.is_empty()).unwrap_or(c.settings.folder.clone()) };
            pick_folder(start, move |c, p| {
                if i < 0 {
                    saved(c, |s| s.folder = p);
                } else {
                    saved(c, |s| {
                        if let Some(r) = s.rules.get_mut(i as usize) {
                            r.folder = p;
                        }
                    });
                }
            });
        });
    });
    f.on_open_folder(|| {
        with(|c| drop(crate::open_folder(&c.m, None)));
    });
    f.on_export_list(|| {
        with(|c| {
            let m = c.m.clone();
            app::spawn(async move {
                let Some(f) = rfd::AsyncFileDialog::new().set_file_name("trawl-liste.txt").add_filter(t("Metin"), &["txt"]).save_file().await else { return };
                let r = crate::export_list(&m, f.path().to_string_lossy().to_string(), false);
                later(move |c| match r {
                    Ok(n) => {
                        c.toast("ok", &tf("{n} bağlantı kaydedildi", &[("n", n.to_string())]), "", 5000, vec![]);
                    }
                    Err(e) => {
                        c.toast("error", &t("Kaydedilemedi"), &t(&e), 5000, vec![]);
                    }
                });
            });
        });
    });
    f.on_import_list(|| {
        app::spawn(async move {
            let Some(f) = rfd::AsyncFileDialog::new().add_filter(t("Metin"), &["txt", "lst", "csv"]).pick_file().await else { return };
            let p = f.path().to_string_lossy().to_string();
            later(move |c| c.import_file(p));
        });
    });
    f.on_install(|which| {
        with(|c| install(c, which.to_string()));
    });
    f.on_rule(|i, field, v| {
        with(|c| {
            saved(c, |s| {
                if let Some(r) = s.rules.get_mut(i as usize) {
                    if field == 0 {
                        r.exts = v.trim().to_string();
                    } else {
                        r.host = v.trim().to_string();
                    }
                }
            })
        });
    });
    f.on_login(|i, field, v| {
        with(|c| {
            saved(c, |s| {
                if let Some(l) = s.logins.get_mut(i as usize) {
                    match field {
                        0 => l.host = v.trim().to_string(),
                        1 => l.user = v.to_string(),
                        _ => l.pass = v.to_string(),
                    }
                }
            })
        });
    });
    f.on_add_rule(|| {
        with(|c| saved(c, |s| s.rules.push(Rule::default())));
    });
    f.on_del_rule(|i| {
        with(|c| {
            saved(c, |s| {
                if (i as usize) < s.rules.len() {
                    s.rules.remove(i as usize);
                }
            })
        });
    });
    f.on_add_login(|| {
        with(|c| saved(c, |s| s.logins.push(Login::default())));
    });
    f.on_del_login(|i| {
        with(|c| {
            saved(c, |s| {
                if (i as usize) < s.logins.len() {
                    s.logins.remove(i as usize);
                }
            })
        });
    });
    f.on_day(|i| {
        with(|c| {
            saved(c, |s| {
                let d = i as u8;
                if let Some(p) = s.schedule_days.iter().position(|x| *x == d) {
                    s.schedule_days.remove(p);
                } else {
                    s.schedule_days.push(d);
                    s.schedule_days.sort();
                }
            })
        });
    });
    f.on_unskip(|h| {
        with(|c| saved(c, |s| s.intercept_skip.retain(|x| *x != h.as_str())));
    });
    f.on_default_exts(|| {
        with(|c| saved(c, |s| s.intercept_exts = crate::model::DEFAULT_EXTS.into()));
    });
    f.on_close(|| {
        with(|c| c.close_modal());
    });
    f.on_open_ext(|| {
        with(|c| c.open_modal("ext"));
    });

    let e = w.global::<Ext>();
    e.on_copy_addr(|| {
        with(|c| {
            crate::write_clipboard("chrome://extensions".into());
            c.toast("ok", &t("Adres kopyalandı"), "", 1500, vec![]);
        });
    });
    e.on_open_folder(|| {
        with(|c| {
            let p = crate::ext_folder();
            c.w.global::<Ext>().set_path(ss(p));
        });
    });
    e.on_close(|| {
        with(|c| c.close_modal());
    });
}

pub(super) fn closed(c: &mut Ctl, was: &str) {
    match was {
        "add" => {
            c.dlg.gen += 1;
            c.dlg.step_timer = None;
            c.w.global::<Add>().set_thumb(Default::default());
        }
        "ext" => c.dlg.ext_timer = None,
        "grab" => c.w.global::<Grab>().set_items(model(vec![])),
        _ => {}
    }
}

// ekle penceresi
pub(super) fn open_add(c: &mut Ctl, url: &str, headers: BTreeMap<String, String>, filename: &str) {
    let s = c.settings.clone();
    c.dlg.res = Value::Null;
    c.dlg.headers = headers;
    c.dlg.filename = filename.to_string();
    c.dlg.picked.clear();
    c.dlg.more = false;
    c.dlg.subs.clear();
    c.dlg.batch.clear();
    let a = c.w.global::<Add>();
    a.set_input(ss(url));
    a.set_err("".into());
    a.set_tools_err(false);
    a.set_installing(false);
    a.set_folder("".into());
    c.dlg.auto_folder.clear();
    a.set_name("".into());
    a.set_container(ss(if s.default_container.is_empty() { "mp4" } else { s.default_container.as_str() }));
    a.set_codec(ss(if s.default_codec.is_empty() { "mp3" } else { s.default_codec.as_str() }));
    a.set_bitrate(if s.default_bitrate > 0 { s.default_bitrate as i32 } else { 320 });
    a.set_conns(if s.connections > 0 { s.connections as i32 } else { 8 });
    a.set_chapters(true);
    a.set_sponsor(false);
    a.set_adv(false);
    a.set_mode("video".into());
    a.set_has_thumb(false);
    if url.is_empty() {
        a.set_phase("input".into());
        let clip = crate::read_clipboard();
        let clip = clip.trim();
        if clip.starts_with("http://") || clip.starts_with("https://") || clip.starts_with("magnet:?") {
            a.set_input(ss(clip));
        }
    } else {
        analyze(c, url.to_string());
    }
}

pub(super) fn open_batch(c: &mut Ctl, text: &str) {
    if !text.contains("http://") && !text.contains("https://") && !text.contains("magnet:?") {
        c.toast("error", &t("Dosyada bağlantı yok"), "", 5000, vec![]);
        return;
    }
    c.open_add("", Default::default(), "");
    analyze(c, text.to_string());
}

fn analyze(c: &mut Ctl, u: String) {
    let u = u.trim().to_string();
    if u.is_empty() {
        return;
    }
    let a = c.w.global::<Add>();
    a.set_input(ss(&u));
    a.set_host(ss(fmt::host(&u)));
    let list = fmt::expand_batch(&u, 5000);
    if list.len() > 1 {
        c.dlg.batch = list;
        a.set_phase("batch".into());
        add_view(c);
        return;
    }
    a.set_phase("loading".into());
    a.set_err("".into());
    a.set_tools_err(false);
    a.set_step(0);
    let tm = slint::Timer::default();
    tm.start(slint::TimerMode::Repeated, Duration::from_millis(900), || {
        with(|c| {
            let a = c.w.global::<Add>();
            a.set_step((a.get_step() + 1).min(STEPS as i32 - 1));
        });
    });
    c.dlg.step_timer = Some(tm);
    c.dlg.gen += 1;
    let gen = c.dlg.gen;
    let h = c.dlg.headers.clone();
    app::spawn(async move {
        let r = crate::analyze(u, Some(h)).await;
        later(move |c| {
            // pencere kapandı ya da yeni çözümleme başladıysa eski sonucu at
            if c.dlg.gen != gen {
                return;
            }
            c.dlg.step_timer = None;
            analyzed(c, r);
        });
    });
}

fn analyzed(c: &mut Ctl, r: Result<Value, String>) {
    let a = c.w.global::<Add>();
    match r {
        Err(e) => {
            let tools = e.starts_with("TOOLS:");
            a.set_tools_err(tools);
            a.set_err(ss(t(e.trim_start_matches("TOOLS:"))));
            a.set_phase("error".into());
        }
        Ok(res) => {
            let kind = res["kind"].as_str().unwrap_or("").to_string();
            c.dlg.res = res;
            if kind == "page" {
                let page = c.dlg.res["page"].clone();
                let h = c.dlg.headers.clone();
                open_grab_with(c, page, h);
                return;
            }
            if kind == "media" || kind == "playlist" {
                let m = &c.dlg.res["media"];
                let vids = m["videos"].as_array().cloned().unwrap_or_default();
                let has_video = m["has_video"].as_bool().unwrap_or(false);
                a.set_mode(ss(if has_video || kind == "playlist" { "video" } else { "audio" }));
                let want = if c.settings.default_height > 0 { c.settings.default_height as i64 } else { 1080 };
                let hs: Vec<i64> = vids.iter().filter_map(|v| v["height"].as_i64()).collect();
                a.set_height(hs.iter().find(|h| **h <= want).or(hs.first()).copied().unwrap_or(want) as i32);
                if kind == "playlist" {
                    let n = m["entries"].as_array().map(|x| x.len()).unwrap_or(0);
                    c.dlg.picked = (0..n).collect();
                }
                let thumb = m["thumb"].as_str().unwrap_or("").to_string();
                if !thumb.is_empty() {
                    let gen = c.dlg.gen;
                    app::spawn(async move {
                        let b = super::fetch_thumb(&thumb).await;
                        later(move |c| {
                            if let (Some(b), true) = (b, c.dlg.gen == gen) {
                                let a = c.w.global::<Add>();
                                a.set_thumb(slint::Image::from_rgba8(b));
                                a.set_has_thumb(true);
                            }
                        });
                    });
                }
            }
            if kind == "http" {
                let n = if c.dlg.filename.is_empty() { c.dlg.res["http"]["name"].as_str().unwrap_or("").to_string() } else { c.dlg.filename.clone() };
                a.set_name(ss(n));
            }
            a.set_phase(ss(&kind));
            add_view(c);
        }
    }
}

fn dup(c: &Ctl) -> Option<&TaskView> {
    let r = &c.dlg.res;
    let u = r["media"]["url"].as_str().or(r["http"]["url"].as_str()).map(String::from).unwrap_or_else(|| c.w.global::<Add>().get_input().trim().to_string());
    if u.is_empty() {
        return None;
    }
    c.tasks.values().find(|t| t.url == u || t.page == u)
}

fn lossless(codec: &str) -> bool {
    codec == "flac" || codec == "wav"
}

/// türetilen her şeyi yeniden yaz
fn add_view(c: &mut Ctl) {
    let a = c.w.global::<Add>();
    let phase = a.get_phase().to_string();
    let mode = a.get_mode().to_string();
    let height = a.get_height() as i64;
    let codec = a.get_codec().to_string();
    let bitrate = a.get_bitrate() as f64;
    let res = c.dlg.res.clone();
    let m = &res["media"];
    // yinelenen
    let (dup_text, dup_done) = match dup(c) {
        Some(d) if phase != "input" && phase != "loading" && phase != "error" => {
            let file = phase == "http";
            if d.status == Status::Done {
                let w = fmt::ago(d.finished);
                // cümle ortasında küçük harf, ingilizce ay adı büyük kalsın
                let w = if w.chars().next().is_some_and(|ch| ch.is_uppercase()) && !w.chars().nth(3).is_some_and(|ch| ch == ' ') { w.to_lowercase() } else { w };
                (tf(if file { "Bu dosya listede var, {when} indirildi." } else { "Bu bağlantı listede var, {when} indirildi." }, &[("when", w)]), true)
            } else {
                (t(if file { "Bu dosya listede var." } else { "Bu bağlantı listede var." }), false)
            }
        }
        _ => (String::new(), false),
    };
    a.set_dup(ss(dup_text));
    a.set_dup_done(dup_done);
    if phase == "media" || phase == "playlist" {
        a.set_title(ss(m["title"].as_str().unwrap_or("")));
        a.set_has_video(m["has_video"].as_bool().unwrap_or(false) || phase == "playlist");
        let entries = m["entries"].as_array().cloned().unwrap_or_default();
        let mut meta = vec![];
        if let Some(u) = m["uploader"].as_str().filter(|s| !s.is_empty()) {
            meta.push(u.to_string());
        }
        if let Some(d) = m["duration"].as_f64().filter(|d| *d > 0.0) {
            meta.push(fmt::dur(d));
        }
        if phase == "playlist" {
            meta.push(tf("{n} video", &[("n", entries.len().to_string())]));
        }
        if let Some(v) = m["views"].as_f64().filter(|v| *v > 0.0) {
            meta.push(tf("{n} izlenme", &[("n", compact(v))]));
        }
        a.set_meta(ss(meta.join(" · ")));
        let pc = res["page"]["items"].as_array().map(|x| x.len()).unwrap_or(0);
        a.set_page_more(ss(if pc > 1 && phase == "media" { tf("Sayfada {n} öğe daha var, hepsini listele", &[("n", pc.to_string())]) } else { String::new() }));
        // kaliteler
        let vids = m["videos"].as_array().cloned().unwrap_or_default();
        let q = |h: i64, label: &str, size: f64, fps: i64, hdr: bool| {
            let mut sub = if label == "best" { format!("{h}p · {}", fmt::qlabel(h as u32)) } else { fmt::qlabel(h as u32).to_string() };
            if fps > 30 {
                sub += &format!(" · {fps} fps");
            }
            if hdr {
                sub += " · HDR";
            }
            Quality {
                height: h as i32,
                label: ss(if label == "best" { t("En iyi") } else { format!("{h}p") }),
                sub: ss(sub),
                size: ss(if size > 0.0 { format!("~{}", fmt::bytes(size)) } else if phase == "playlist" { t("en fazla") } else { String::new() }),
            }
        };
        let one = |v: &Value, label: &str| q(v["height"].as_i64().unwrap_or(0), label, v["size"].as_f64().unwrap_or(0.0), v["fps"].as_i64().unwrap_or(0), v["hdr"].as_bool().unwrap_or(false));
        let mut quick: Vec<Quality> = vec![];
        if let Some(best) = vids.first() {
            quick.push(one(best, "best"));
            for h in [1080, 720] {
                if let Some(v) = vids.iter().find(|v| v["height"].as_i64().unwrap_or(0) <= h) {
                    let vh = v["height"].as_i64().unwrap_or(0) as i32;
                    if vh != quick[0].height && !quick.iter().any(|o| o.height == vh) {
                        quick.push(one(v, ""));
                    }
                }
            }
        }
        let list: Vec<Quality> = if phase == "playlist" {
            HEIGHTS.iter().map(|h| q(*h as i64, "", 0.0, 0, false)).collect()
        } else if c.dlg.more || quick.len() < 2 {
            vids.iter().map(|v| one(v, "")).collect()
        } else {
            quick.clone()
        };
        a.set_qualities(model(list));
        a.set_more_link(ss(if phase == "media" && quick.len() >= 2 && vids.len() > quick.len() {
            if c.dlg.more { t("Daha az seçenek") } else { tf("Bütün kaliteler ({n})", &[("n", vids.len().to_string())]) }
        } else {
            String::new()
        }));
        a.set_hi_hint(ss(if mode == "video" && height > 1080 && a.get_container() == "mp4" {
            tf("{h}p genelde yalnızca VP9/AV1 olarak gelir; bazı eski oynatıcılar açamayabilir. Garanti uyumluluk için 1080p seçin.", &[("h", height.to_string())])
        } else {
            String::new()
        }));
        let subs: Vec<Chip> = m["subs"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str()).map(|l| Chip { label: ss(l), on: c.dlg.subs.iter().any(|s| s == l) }).collect();
        a.set_subs(model(subs));
        let ents: Vec<Entry> = entries.iter().enumerate().map(|(i, e)| Entry { title: ss(e["title"].as_str().unwrap_or("")), dur: ss(fmt::dur(e["duration"].as_f64().unwrap_or(0.0))), on: c.dlg.picked.contains(&i) }).collect();
        a.set_entries(model(ents));
        a.set_picked(c.dlg.picked.len() as i32);
        let dur = m["duration"].as_f64().unwrap_or(0.0);
        let est = if mode == "video" {
            vids.iter().find(|v| v["height"].as_i64() == Some(height)).and_then(|v| v["size"].as_f64()).unwrap_or(0.0)
        } else if lossless(&codec) {
            dur * 110000.0
        } else {
            dur * bitrate * 1000.0 / 8.0
        };
        a.set_estimate(ss(if est > 0.0 { format!("~{}", fmt::bytes(est)) } else { String::new() }));
    }
    if phase == "http" {
        let h = &res["http"];
        let cat = res["category"].as_str().unwrap_or("diger");
        let (label, icon) = CATS.iter().find(|x| x.0 == cat).map(|x| (x.1, x.2)).unwrap_or(("Diğer", "file"));
        a.set_cat_icon(ss(icon));
        let size = h["size"].as_f64().unwrap_or(0.0);
        let ctype = h["ctype"].as_str().unwrap_or("");
        let resumable = h["resumable"].as_bool().unwrap_or(false);
        a.set_resumable(resumable);
        a.set_facts(model(vec![
            ss(if size > 0.0 { fmt::bytes(size) } else { t("Bilinmiyor") }),
            ss(if ctype.is_empty() { t(label) } else { format!("{} · {ctype}", t(label)) }),
            ss(t(if resumable { "Kaldığı yerden sürer" } else { "Desteklemiyor, kesilirse baştan iner" })),
            ss(h["url"].as_str().unwrap_or("")),
        ]));
    }
    if phase == "batch" {
        let b = &c.dlg.batch;
        a.set_batch_count(ss(tf(if b.len() >= 5000 { "{n} dosya (en fazla 5000)" } else { "{n} dosya" }, &[("n", b.len().to_string())])));
        let mut lines: Vec<SharedString> = b.iter().take(4).map(ss).collect();
        if b.len() > 5 {
            lines.push(ss(tf("… {n} tane daha", &[("n", (b.len() - 5).to_string())])));
        }
        if b.len() > 4 {
            lines.push(ss(b.last().unwrap()));
        }
        a.set_batch_lines(model(lines));
    }
    // klasör; kullanıcı seçtiyse dokunma
    let cur = a.get_folder().to_string();
    if cur.is_empty() || cur == c.dlg.auto_folder {
        let s = &c.settings;
        let sep = std::path::MAIN_SEPARATOR;
        let def = if phase == "batch" {
            if s.categorize { t("Türüne göre klasörler") } else { s.folder.clone() }
        } else if s.categorize {
            let sub = if phase == "http" {
                let cat = res["category"].as_str().unwrap_or("diger");
                CATS.iter().find(|x| x.0 == cat).map(|x| x.1).unwrap_or("Diğer").to_string()
            } else if mode == "audio" {
                "Müzik".into()
            } else {
                "Video".into()
            };
            format!("{}{sep}{}", s.folder, sub)
        } else {
            s.folder.clone()
        };
        a.set_folder(ss(&def));
        c.dlg.auto_folder = def;
    }
}

fn compact(v: f64) -> String {
    let (n, s) = if v >= 1e9 { (v / 1e9, if fmt::en() { "B" } else { " Mr" }) } else if v >= 1e6 { (v / 1e6, if fmt::en() { "M" } else { " Mn" }) } else if v >= 1e3 { (v / 1e3, if fmt::en() { "K" } else { " B" }) } else { (v, "") };
    let r = (n * 10.0).round() / 10.0;
    let txt = if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r:.1}") };
    let txt = if fmt::en() { txt } else { txt.replace('.', ",") };
    format!("{txt}{s}")
}

fn go(c: &mut Ctl, start: bool) {
    let a = c.w.global::<Add>();
    let phase = a.get_phase().to_string();
    let folder = {
        let f = a.get_folder().to_string();
        // varsayılan gösterimse arka uç kendisi seçsin
        if f == c.dlg.auto_folder { String::new() } else { f }
    };
    let mode = a.get_mode().to_string();
    let codec = a.get_codec().to_string();
    let opts = json!({
        "mode": mode,
        "height": if mode == "video" { a.get_height() } else { 0 },
        "container": a.get_container().to_string(),
        "codec": codec,
        "bitrate": if lossless(&codec) { 0 } else { a.get_bitrate() },
        "subs": c.dlg.subs,
        "chapters": a.get_chapters(),
        "sponsorblock": a.get_sponsor(),
    });
    let h = c.dlg.headers.clone();
    let conns = a.get_conns();
    let m = &c.dlg.res["media"];
    let p = match phase.as_str() {
        "media" => json!({"kind": "media", "url": m["url"], "title": m["title"], "thumb": m["thumb"], "folder": folder, "headers": h, "opts": opts, "start": start}),
        "playlist" => {
            let entries: Vec<Value> = m["entries"].as_array().cloned().unwrap_or_default().into_iter().enumerate().filter(|(i, _)| c.dlg.picked.contains(i)).map(|(_, e)| e).collect();
            if entries.is_empty() {
                return;
            }
            let n = entries.len();
            let p = json!({"kind": "media", "url": m["url"], "folder": folder, "headers": h, "opts": opts, "start": start, "entries": entries});
            add_json(c, p);
            c.toast("ok", &tf("{n} video sıraya eklendi", &[("n", n.to_string())]), "", 5000, vec![]);
            c.close_modal();
            return;
        }
        "http" => json!({"kind": "http", "url": c.dlg.res["http"]["url"], "name": a.get_name().to_string(), "folder": folder, "headers": h, "conns": conns, "start": start}),
        "batch" => {
            let list: Vec<crate::AddIn> = c.dlg.batch.iter().filter_map(|u| serde_json::from_value(json!({"kind": "http", "url": u, "folder": folder, "headers": h, "conns": conns, "start": start})).ok()).collect();
            let n = crate::add_many(&c.m, list);
            c.toast("ok", &tf("{n} indirme sıraya eklendi", &[("n", n.to_string())]), "", 5000, vec![]);
            c.close_modal();
            return;
        }
        _ => return,
    };
    add_json(c, p);
    c.close_modal();
}

fn add_json(c: &mut Ctl, p: Value) {
    match serde_json::from_value::<crate::AddIn>(p) {
        Ok(p) => {
            crate::add(&c.m, p);
        }
        Err(e) => {
            c.toast("error", &t("Eklenemedi"), &e.to_string(), 5000, vec![]);
        }
    }
}

// seçici
pub(super) fn open_grab(c: &mut Ctl, data: Value) {
    open_grab_with(c, data, Default::default());
}

pub(super) fn open_clips(c: &mut Ctl, urls: Vec<String>) {
    let items: Vec<Value> = urls
        .iter()
        .map(|u| {
            let last = u.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
            let name = urlencoding_decode(last);
            let name = if name.is_empty() { fmt::host(u) } else { name };
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).filter(|e| e.len() <= 5 && e.chars().all(|ch| ch.is_alphanumeric())).unwrap_or_default();
            json!({"url": u, "kind": kind_of_ext(&ext), "name": name, "ext": ext, "size": 0, "mime": "", "source": "pano", "thumb": "", "title": "", "page": ""})
        })
        .collect();
    open_grab_with(c, json!({"url": "", "title": t("Panodaki bağlantılar"), "icon": "", "pages": 1, "items": items}), Default::default());
}

fn urlencoding_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("a={}", s.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or_else(|| s.to_string())
}

/// rust tarafındaki scrape::kind_of_ext ile aynı
fn kind_of_ext(e: &str) -> &'static str {
    const K: [(&str, &[&str]); 7] = [
        ("video", &["mp4", "mkv", "webm", "avi", "mov", "wmv", "flv", "m4v", "ts", "3gp", "mpg", "mpeg", "ogv"]),
        ("audio", &["mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "wma", "alac", "aiff", "mid"]),
        ("doc", &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "epub", "csv", "odt", "rtf", "mobi", "djvu"]),
        ("app", &["exe", "msi", "apk", "dmg", "deb", "rpm", "appimage", "msix", "jar", "xapk"]),
        ("archive", &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "iso", "img", "zst", "tgz", "cab"]),
        ("image", &["jpg", "jpeg", "png", "gif", "webp", "bmp", "svg", "tiff", "avif", "heic", "ico", "psd"]),
        ("stream", &["m3u8", "mpd"]),
    ];
    K.iter().find(|(_, l)| l.contains(&e)).map(|(k, _)| *k).unwrap_or(if e.is_empty() { "embed" } else { "other" })
}

const KINDS: [(&str, &str, &str); 10] = [
    ("all", "Tümü", "list"),
    ("video", "Video", "video"),
    ("audio", "Ses", "music"),
    ("stream", "Akış", "stream"),
    ("embed", "Gömülü", "embed"),
    ("image", "Resim", "image"),
    ("doc", "Belge", "doc"),
    ("archive", "Arşiv", "archive"),
    ("app", "Program", "app"),
    ("unknown", "Diğer", "file"),
];

/// görseller dışındakiler; aynı dosyanın aynaları varsa tek kopya, tarayıcı istemeyen tercih edilir
fn first_picks(items: &[Value]) -> HashSet<String> {
    let mut by_key: Vec<(String, String)> = vec![];
    // oyun ya da program sayfasında fragman videoları değil dosya parçaları istenir
    let hosted = items.iter().any(|i| i["url"].as_str().is_some_and(crate::hosters::is_page));
    for i in items.iter().filter(|i| !matches!(i["kind"].as_str(), Some("image") | Some("unknown"))) {
        if hosted && !i["url"].as_str().is_some_and(crate::hosters::is_page) {
            continue;
        }
        let url = i["url"].as_str().unwrap_or("").to_string();
        let key = if crate::hosters::is_page(&url) { i["name"].as_str().unwrap_or("").to_lowercase() } else { url.clone() };
        match by_key.iter_mut().find(|(k, _)| *k == key && !key.is_empty()) {
            Some(slot) if !crate::hosters::resolvable(&slot.1) && crate::hosters::resolvable(&url) => slot.1 = url,
            Some(_) => {}
            None => by_key.push((key, url)),
        }
    }
    // shortcut: 500'den fazlası seçili gelmiyor, elle seçilebilir
    by_key.into_iter().take(500).map(|(_, u)| u).collect()
}

fn open_grab_with(c: &mut Ctl, page: Value, headers: BTreeMap<String, String>) {
    c.dlg.gen += 1;
    c.dlg.step_timer = None;
    c.dlg.gheaders = headers;
    c.dlg.gpicked = first_picks(page["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]));
    let icon = page["icon"].as_str().unwrap_or("").to_string();
    c.dlg.page = page;
    let g = c.w.global::<Grab>();
    g.set_tab("all".into());
    g.set_q("".into());
    g.set_min_size(true);
    g.set_depth(0);
    g.set_scanning(false);
    g.set_has_icon(false);
    if !icon.is_empty() {
        app::spawn(async move {
            let b = super::fetch_thumb(&icon).await;
            later(move |c| {
                if let Some(b) = b {
                    let g = c.w.global::<Grab>();
                    g.set_icon(slint::Image::from_rgba8(b));
                    g.set_has_icon(true);
                }
            });
        });
    }
    grab_view(c);
    c.open_modal("grab");
}

fn grab_view(c: &mut Ctl) {
    let g = c.w.global::<Grab>();
    let page = &c.dlg.page;
    let items = page["items"].as_array().cloned().unwrap_or_default();
    let min = g.get_min_size();
    let base: Vec<&Value> = items
        .iter()
        .filter(|i| {
            let size = i["size"].as_f64().unwrap_or(0.0);
            let k = i["kind"].as_str().unwrap_or("");
            // "1 MB üstü" ikonları ve küçük görselleri eler, boyutu bilinmeyen kalır
            !(min && size > 0.0 && size < 1048576.0 && (k == "image" || k == "unknown"))
        })
        .collect();
    let count = |k: &str| if k == "all" { base.len() } else { base.iter().filter(|i| i["kind"].as_str() == Some(k)).count() };
    let tabs: Vec<GTab> = KINDS.iter().filter(|(k, _, _)| *k == "all" || count(k) > 0).map(|(k, l, i)| GTab { key: ss(*k), label: ss(t(l)), icon: ss(*i), n: count(k) as i32 }).collect();
    g.set_tabs(model(tabs));
    let tab = g.get_tab().to_string();
    let q = g.get_q().to_lowercase();
    let list: Vec<&Value> = base
        .into_iter()
        .filter(|i| tab == "all" || i["kind"].as_str() == Some(&tab))
        .filter(|i| q.is_empty() || format!("{} {} {}", i["name"].as_str().unwrap_or(""), i["title"].as_str().unwrap_or(""), i["url"].as_str().unwrap_or("")).to_lowercase().contains(&q))
        .collect();
    let icon_of = |k: &str| KINDS.iter().find(|x| x.0 == k).map(|x| x.2).unwrap_or("file");
    let gi: Vec<GItem> = list
        .iter()
        .map(|i| {
            let k = i["kind"].as_str().unwrap_or("");
            let url = i["url"].as_str().unwrap_or("");
            let title = i["title"].as_str().unwrap_or("");
            let name = i["name"].as_str().unwrap_or("");
            let ext = i["ext"].as_str().unwrap_or("");
            let size = i["size"].as_f64().unwrap_or(0.0);
            GItem {
                title: ss(if !title.is_empty() && k != "image" { title.to_string() } else if !name.is_empty() { name.to_string() } else { fmt::host(url) }),
                url: ss(url),
                src: ss(if !ext.is_empty() { ext.to_uppercase() } else if k == "embed" { t("Gömülü") } else if k == "stream" { t("Akış") } else { String::new() }),
                size: ss(if size > 0.0 { fmt::bytes(size) } else if k == "embed" || k == "stream" { "Video".into() } else { "—".into() }),
                icon: ss(icon_of(k)),
                on: c.dlg.gpicked.contains(url),
                // shortcut: resim satırlarında küçük önizleme yok, ikon gösteriliyor; gerekirse tembel indirme eklenir
                img: Default::default(),
                has_img: false,
            }
        })
        .collect();
    c.dlg.gshown = list.iter().filter_map(|i| i["url"].as_str().map(String::from)).collect();
    g.set_all_on(!c.dlg.gshown.is_empty() && c.dlg.gshown.iter().all(|u| c.dlg.gpicked.contains(u)));
    g.set_items(model(gi));
    g.set_has_any(!items.is_empty());
    let sel_size: f64 = items.iter().filter(|i| i["url"].as_str().is_some_and(|u| c.dlg.gpicked.contains(u))).map(|i| i["size"].as_f64().unwrap_or(0.0)).sum();
    g.set_picked(c.dlg.gpicked.len() as i32);
    g.set_sel_size(ss(if sel_size > 0.0 { fmt::bytes(sel_size) } else { String::new() }));
    let purl = page["url"].as_str().unwrap_or("");
    let title = page["title"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| fmt::host(purl));
    g.set_title(ss(title));
    let sub = tf("{p} sayfa tarandı · {n} öğe", &[("p", page["pages"].as_u64().unwrap_or(1).to_string()), ("n", items.len().to_string())]);
    let h = fmt::host(purl);
    g.set_sub(ss(if h.is_empty() { sub } else { format!("{h} · {sub}") }));
}

fn deep(c: &mut Ctl, d: i32) {
    let url = c.dlg.page["url"].as_str().unwrap_or("").to_string();
    if url.is_empty() {
        return;
    }
    let g = c.w.global::<Grab>();
    g.set_depth(d);
    g.set_scanning(true);
    g.set_prog(ss(tf("{p} sayfa tarandı · {n} öğe", &[("p", "0".into()), ("n", "0".into())])));
    let (app, h) = (c.m.app.clone(), c.dlg.gheaders.clone());
    app::spawn(async move {
        let r = crate::scrape_page(app, url, d as u32, Some(h)).await.and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string()));
        later(move |c| {
            c.w.global::<Grab>().set_scanning(false);
            match r {
                Ok(v) => {
                    let had: HashSet<String> = c.dlg.page["items"].as_array().cloned().unwrap_or_default().iter().filter_map(|i| i["url"].as_str().map(String::from)).collect();
                    for i in v["items"].as_array().cloned().unwrap_or_default() {
                        let u = i["url"].as_str().unwrap_or("").to_string();
                        if !had.contains(&u) && !matches!(i["kind"].as_str(), Some("image") | Some("unknown")) {
                            c.dlg.gpicked.insert(u);
                        }
                    }
                    c.dlg.page = v;
                    grab_view(c);
                }
                Err(e) => {
                    c.toast("error", &t("Sayfa taranamadı"), &t(&e), 5000, vec![]);
                }
            }
        });
    });
}

pub(super) fn scrape_progress(c: &mut Ctl, p: usize, f: usize) {
    c.w.global::<Grab>().set_prog(ss(tf("{p} sayfa tarandı · {n} öğe", &[("p", p.to_string()), ("n", f.to_string())])));
}

fn grab_download(c: &mut Ctl) {
    let s = c.settings.clone();
    let opts = json!({"mode": "video", "height": s.default_height, "container": s.default_container, "codec": s.default_codec, "bitrate": s.default_bitrate, "subs": [], "chapters": true, "sponsorblock": false});
    let purl = c.dlg.page["url"].as_str().unwrap_or("").to_string();
    let list: Vec<crate::AddIn> = c.dlg.page["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| i["url"].as_str().is_some_and(|u| c.dlg.gpicked.contains(u)))
        .filter_map(|i| {
            let page = i["page"].as_str().filter(|p| !p.is_empty()).map(String::from).unwrap_or(purl.clone());
            // panodan gelenlerin sayfası yok, boş Referer yollama
            let mut h: serde_json::Map<String, Value> = serde_json::Map::new();
            if !page.is_empty() {
                h.insert("Referer".into(), json!(page));
            }
            for (k, v) in &c.dlg.gheaders {
                h.insert(k.clone(), json!(v));
            }
            if let Some(o) = i["headers"].as_object() {
                for (k, v) in o {
                    h.insert(k.clone(), v.clone());
                }
            }
            let k = i["kind"].as_str().unwrap_or("");
            let p = if k == "embed" || k == "stream" {
                let title = i["title"].as_str().filter(|x| !x.is_empty()).or(i["name"].as_str()).unwrap_or("");
                json!({"kind": "media", "url": i["url"], "title": title, "headers": h, "opts": opts})
            } else {
                json!({"kind": "http", "url": i["url"], "name": i["name"], "page": page, "headers": h})
            };
            serde_json::from_value(p).ok()
        })
        .collect();
    if list.is_empty() {
        return;
    }
    let n = crate::add_many(&c.m, list);
    let title = c.dlg.page["title"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| fmt::host(&purl));
    c.toast("ok", &tf("{n} indirme sıraya eklendi", &[("n", n.to_string())]), &title, 5000, vec![]);
    c.close_modal();
}

// ayarlar
pub(super) fn open_settings(c: &mut Ctl, tab: &str) {
    let f = c.w.global::<Cfg>();
    f.set_q("".into());
    f.set_tab(ss(if tab.is_empty() { "genel" } else { tab }));
    f.set_win(cfg!(windows));
    f.set_version(ss(env!("CARGO_PKG_VERSION")));
    search(c, "");
    fill(c);
    super::refresh_tools();
    c.open_modal("settings");
}

fn search(c: &mut Ctl, q: &str) {
    let q = q.trim().to_lowercase();
    let shown: Vec<TabItem> = TABS
        .iter()
        .filter(|(_, l, k)| q.is_empty() || format!("{l} {} {k}", t(l)).to_lowercase().contains(&q))
        .map(|(k, l, _)| TabItem { key: ss(*k), label: ss(t(l)) })
        .collect();
    let f = c.w.global::<Cfg>();
    if !shown.is_empty() && !shown.iter().any(|x| x.key == f.get_tab()) {
        f.set_tab(shown[0].key.clone());
    }
    f.set_tabs(model(shown));
}

fn kb(v: u64) -> String {
    if v > 0 { fmt::speed(v as f64 * 1024.0) } else { t("Sınırsız") }
}

fn fill(c: &mut Ctl) {
    let s = c.settings.clone();
    let f = c.w.global::<Cfg>();
    f.set_folder(ss(&s.folder));
    f.set_categorize(s.categorize);
    f.set_clipboard(s.clipboard);
    f.set_tray(s.tray);
    f.set_autostart(s.autostart);
    f.set_auto_resume(s.auto_resume);
    f.set_notify(s.notify);
    f.set_sound(s.sound);
    f.set_scan(s.scan);
    f.set_extract(s.extract);
    f.set_extract_delete(s.extract_delete);
    f.set_auto_hash(s.auto_hash);
    f.set_open_done(s.open_done);
    f.set_run_cmd(ss(&s.run_cmd));
    f.set_after_all(idx(&AFTER, &s.after_all.as_str()));
    f.set_connections(s.connections as i32);
    f.set_concurrent(s.concurrent as i32);
    f.set_limit_i(idx(&SET_LIMITS, &s.speed_limit));
    f.set_limit_text(ss(kb(s.speed_limit)));
    f.set_hostc_i(idx(&HOSTC, &s.host_conns));
    f.set_hostc_text(ss(if s.host_conns > 0 { s.host_conns.to_string() } else { t("Sınırsız") }));
    f.set_alt_limit(s.alt_limit);
    f.set_alt_start(ss(&s.alt_start));
    f.set_alt_stop(ss(&s.alt_stop));
    f.set_alt_i(idx(&SET_LIMITS, &s.alt_speed));
    f.set_alt_text(ss(kb(s.alt_speed)));
    f.set_schedule(s.schedule);
    f.set_sched_start(ss(&s.schedule_start));
    f.set_sched_stop(ss(&s.schedule_stop));
    f.set_days(model((0..7u8).map(|d| s.schedule_days.contains(&d)).collect()));
    f.set_proxy(ss(&s.proxy));
    f.set_height_i(idx(&HEIGHTS, &s.default_height));
    f.set_container_i(idx(&CONTAINERS, &s.default_container.as_str()));
    f.set_codec_i(idx(&CODECS, &s.default_codec.as_str()));
    f.set_bitrate_i(idx(&BITRATES, &s.default_bitrate));
    f.set_cookies_i(idx(&COOKIES, &s.cookies_from.as_str()));
    f.set_theme_i(idx(&THEMES, &(if s.theme.is_empty() { "system" } else { s.theme.as_str() })));
    f.set_accent_i(idx(&ACCENTS, &(if s.accent.is_empty() { "cobalt" } else { s.accent.as_str() })));
    f.set_density_i(idx(&DENSITY, &(if s.density.is_empty() { "default" } else { s.density.as_str() })));
    f.set_motion_i(idx(&MOTION, &(if s.motion_mode.is_empty() { "system" } else { s.motion_mode.as_str() })));
    f.set_lang_i(if s.lang == "en" { 1 } else { 0 });
    f.set_intercept(s.intercept);
    f.set_focus_on_add(s.focus_on_add);
    f.set_min_kb(s.min_intercept_kb as i32);
    f.set_min_kb_text(ss(fmt::bytes(s.min_intercept_kb as f64 * 1024.0)));
    f.set_ask_i(idx(&ASK, &s.intercept_ask_mb));
    f.set_ask_text(ss(if s.intercept_ask_mb > 0 { tf("{n} MB üstü", &[("n", s.intercept_ask_mb.to_string())]) } else { t("Hiç sorma") }));
    f.set_exts(ss(&s.intercept_exts));
    f.set_skip(model(s.intercept_skip.iter().map(ss).collect()));
    f.set_rules(model(s.rules.iter().map(|r| super::Rule { a: ss(&r.exts), b: ss(&r.host), c: ss(&r.folder) }).collect()));
    f.set_logins(model(s.logins.iter().map(|l| super::Rule { a: ss(&l.host), b: ss(&l.user), c: ss(&l.pass) }).collect()));
    f.set_tools_auto(s.tools_auto_update);
    tools_rows(c);
}

fn tools_rows(c: &mut Ctl) {
    let ts = c.tools.clone().unwrap_or_default();
    let rows = [
        ("ytdlp", "yt-dlp", "1800'den fazla siteden video ve ses", ts.ytdlp.clone(), ts.ytdlp_version.clone()),
        ("ffmpeg", "ffmpeg", "Birleştirme, dönüştürme, kapak gömme (LGPL derlemesi)", ts.ffmpeg.clone(), String::new()),
        ("deno", "deno", "YouTube'un yüksek kalitelerini açar", ts.deno.clone(), String::new()),
    ];
    let v: Vec<ToolRow> = rows
        .iter()
        .map(|(k, n, d, path, ver)| {
            let p = c.dlg.prog.get(*n);
            let (prog, text) = match p {
                Some(p) => {
                    let done = p["done"].as_f64().unwrap_or(0.0);
                    let total = p["total"].as_f64().unwrap_or(0.0);
                    let stage = p["stage"].as_str().unwrap_or("");
                    (if total > 0.0 { (done / total) as f32 } else { 1.0 }, if stage.is_empty() { format!("{} / {}", fmt::bytes(done), fmt::bytes(total)) } else { t(stage) })
                }
                None => (0.0, String::new()),
            };
            ToolRow { key: ss(*k), name: ss(*n), desc: ss(if path.is_empty() { t(d) } else { path.clone() }), installed: !path.is_empty(), ver: ss(ver), prog, prog_text: ss(text) }
        })
        .collect();
    c.w.global::<Cfg>().set_tools(model(v));
}

pub(super) fn tools_changed(c: &mut Ctl) {
    tools_rows(c);
}

pub(super) fn tools_progress(c: &mut Ctl, v: Value) {
    if let Some(n) = v["name"].as_str() {
        c.dlg.prog.insert(n.to_string(), v.clone());
    }
    tools_rows(c);
}

fn install(c: &mut Ctl, which: String) {
    c.dlg.prog.clear();
    c.w.global::<Cfg>().set_busy(ss(&which));
    let app = c.m.app.clone();
    app::spawn(async move {
        let r = crate::tools_install(app, which).await;
        later(move |c| {
            c.w.global::<Cfg>().set_busy("".into());
            match r {
                Ok(()) => {
                    c.toast("ok", &t("Bileşenler hazır"), "", 5000, vec![]);
                }
                Err(e) => {
                    c.toast("error", &t("Kurulamadı"), &t(&e), 8000, vec![]);
                }
            }
            super::refresh_tools();
        });
    });
}

pub(super) fn settings_changed(c: &mut Ctl) {
    if c.s().get_modal() == "settings" {
        fill(c);
    }
}

/// kaydet, "Kaydedildi" işaretini kısa süre yak
fn saved(c: &mut Ctl, f: impl FnOnce(&mut Settings)) {
    c.save(f);
    fill(c);
    let cf = c.w.global::<Cfg>();
    cf.set_saved(true);
    let tm = slint::Timer::default();
    tm.start(slint::TimerMode::SingleShot, Duration::from_millis(1600), || {
        with(|c| c.w.global::<Cfg>().set_saved(false));
    });
    c.dlg.saved_timer = Some(tm);
}

fn set_bool(c: &mut Ctl, k: &str, v: bool) {
    if k == "autostart" {
        if let Err(e) = autostart(v) {
            c.toast("error", &t("Ayarlanamadı"), &e, 5000, vec![]);
            return;
        }
    }
    saved(c, |s| match k {
        "categorize" => s.categorize = v,
        "clipboard" => s.clipboard = v,
        "tray" => s.tray = v,
        "autostart" => s.autostart = v,
        "auto_resume" => s.auto_resume = v,
        "notify" => s.notify = v,
        "sound" => s.sound = v,
        "scan" => s.scan = v,
        "extract" => s.extract = v,
        "extract_delete" => s.extract_delete = v,
        "auto_hash" => s.auto_hash = v,
        "open_done" => s.open_done = v,
        "alt_limit" => s.alt_limit = v,
        "schedule" => s.schedule = v,
        "intercept" => s.intercept = v,
        "focus_on_add" => s.focus_on_add = v,
        "tools_auto_update" => s.tools_auto_update = v,
        _ => eprintln!("bilinmeyen ayar {k}"),
    });
}

fn set_int(c: &mut Ctl, k: &str, v: i32) {
    let u = v.max(0) as usize;
    if k == "min_kb_live" {
        let f = c.w.global::<Cfg>();
        f.set_min_kb(v);
        f.set_min_kb_text(ss(fmt::bytes(v as f64 * 1024.0)));
        return;
    }
    let lang_before = c.settings.lang.clone();
    saved(c, |s| match k {
        "after_all" => s.after_all = AFTER.get(u).unwrap_or(&"none").to_string(),
        "connections" => s.connections = v.clamp(1, 32) as u32,
        "concurrent" => s.concurrent = v.clamp(1, 10) as u32,
        "limit_i" => s.speed_limit = *SET_LIMITS.get(u).unwrap_or(&0),
        "hostc_i" => s.host_conns = *HOSTC.get(u).unwrap_or(&8),
        "alt_i" => s.alt_speed = *SET_LIMITS.get(u).unwrap_or(&0),
        "height_i" => s.default_height = *HEIGHTS.get(u).unwrap_or(&1080),
        "container_i" => s.default_container = CONTAINERS.get(u).unwrap_or(&"mp4").to_string(),
        "codec_i" => s.default_codec = CODECS.get(u).unwrap_or(&"mp3").to_string(),
        "bitrate_i" => s.default_bitrate = *BITRATES.get(u).unwrap_or(&320),
        "cookies_i" => s.cookies_from = COOKIES.get(u).unwrap_or(&"").to_string(),
        "theme_i" => s.theme = THEMES.get(u).unwrap_or(&"system").to_string(),
        "accent_i" => s.accent = ACCENTS.get(u).unwrap_or(&"cobalt").to_string(),
        "density_i" => s.density = DENSITY.get(u).unwrap_or(&"default").to_string(),
        "motion_i" => s.motion_mode = MOTION.get(u).unwrap_or(&"system").to_string(),
        "lang_i" => s.lang = LANGS.get(u).unwrap_or(&"tr").to_string(),
        "min_intercept_kb" => s.min_intercept_kb = v.clamp(0, 10240) as u64,
        "ask_i" => s.intercept_ask_mb = *ASK.get(u).unwrap_or(&0),
        _ => eprintln!("bilinmeyen ayar {k}"),
    });
    if c.settings.lang != lang_before {
        super::apply_lang(&c.settings.lang);
        search(c, &c.w.global::<Cfg>().get_q());
        fill(c);
        c.refresh();
    }
}

fn valid_time(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 5 && b[2] == b':' && v[..2].parse::<u8>().is_ok_and(|h| h < 24) && v[3..].parse::<u8>().is_ok_and(|m| m < 60)
}

fn set_str(c: &mut Ctl, k: &str, v: String) {
    let v = v.trim().to_string();
    if matches!(k, "alt_start" | "alt_stop" | "schedule_start" | "schedule_stop") && !valid_time(&v) {
        c.toast("error", &t("Saat 14:30 biçiminde olmalı"), "", 4000, vec![]);
        fill(c);
        return;
    }
    saved(c, |s| match k {
        "run_cmd" => s.run_cmd = v,
        "alt_start" => s.alt_start = v,
        "alt_stop" => s.alt_stop = v,
        "schedule_start" => s.schedule_start = v,
        "schedule_stop" => s.schedule_stop = v,
        "proxy" => s.proxy = v,
        "intercept_exts" => s.intercept_exts = v.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => eprintln!("bilinmeyen ayar {k}"),
    });
}

fn autostart(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let a = auto_launch::AutoLaunchBuilder::new().set_app_name("Trawl").set_app_path(&exe.to_string_lossy()).set_args(&["--tray"]).build().map_err(|e| e.to_string())?;
    if on { a.enable() } else { a.disable() }.map_err(|e| e.to_string())
}

// eklenti
pub(super) fn open_ext(c: &mut Ctl) {
    ext_tick(c);
    let tm = slint::Timer::default();
    tm.start(slint::TimerMode::Repeated, Duration::from_secs(2), || {
        with(ext_tick);
    });
    c.dlg.ext_timer = Some(tm);
}

fn ext_tick(c: &mut Ctl) {
    let st = crate::ext_status(&c.m);
    let ago = st["ago"].as_i64().unwrap_or(-1);
    let live = (0..120).contains(&ago);
    let ago_s = |s: i64| if s < 10 { t("az önce") } else if s < 60 { tf("{n} sn önce", &[("n", s.to_string())]) } else { tf("{n} dk önce", &[("n", ((s as f64) / 60.0).round().to_string())]) };
    let be = st["bridge_error"].as_str().unwrap_or("");
    let (head, rest) = if !be.is_empty() {
        (t("Köprü kapalı"), t(be))
    } else if live {
        let b = st["browser"].as_str().unwrap_or("");
        let name = match b {
            "chrome" => "Chrome",
            "edge" => "Edge",
            "brave" => "Brave",
            "opera" => "Opera",
            "vivaldi" => "Vivaldi",
            "firefox" => "Firefox",
            x => x,
        };
        (t("Bağlı"), format!("{name} · {} · {}", tf("eklenti {v}", &[("v", st["version"].as_str().unwrap_or("").to_string())]), ago_s(ago)))
    } else if ago >= 0 {
        (t("Bağlantı yok"), tf("son görülme {ago}. Tarayıcı açıksa eklentiyi yeniden yükleyin.", &[("ago", ago_s(ago))]))
    } else {
        (t("Henüz bağlanmadı"), t("aşağıdaki adımlarla kurun."))
    };
    let e = c.w.global::<Ext>();
    e.set_live(live);
    e.set_head(ss(head));
    e.set_rest(ss(format!("· {rest}")));
}

#[cfg(windows)]
pub(super) fn win_taskbar(_w: &MainWindow, _n: u32, _pct: u64, _unknown: bool) {
    // shortcut: görev çubuğu ilerlemesi henüz yok; ITaskbarList3 ile eklenecek
}
