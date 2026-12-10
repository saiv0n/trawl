//! slint arayüzünün denetleyicisi; eskiden svelte'teki store ve App.svelte'in işi
slint::include_modules!();

mod fmt;

use crate::app::{self, Ev};
use crate::manager::{Manager, Snapshot};
use crate::model::{Kind, Settings, Status, TaskView};
use fmt::{t, tf};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

thread_local! {
    static CTL: RefCell<Option<Ctl>> = const { RefCell::new(None) };
}

/// denetleyiciye ui iş parçacığından eriş; iç içe çağrıda (yeniden giriş) sessizce atlar
pub(crate) fn with<R>(f: impl FnOnce(&mut Ctl) -> R) -> Option<R> {
    CTL.with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.as_mut().map(f)))
}

/// başka iş parçacığından ui'ye
pub(crate) fn later(f: impl FnOnce(&mut Ctl) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with(f);
    });
}

const ACTIVE: [Status; 3] = [Status::Probing, Status::Downloading, Status::Processing];
const CATS: [(&str, &str, &str); 7] = [
    ("video", "Video", "video"),
    ("muzik", "Müzik", "music"),
    ("belge", "Belgeler", "doc"),
    ("program", "Programlar", "app"),
    ("arsiv", "Arşivler", "archive"),
    ("resim", "Resimler", "image"),
    ("diger", "Diğer", "file"),
];
const LIMITS: [u64; 9] = [0, 128, 256, 512, 1024, 2048, 5120, 10240, 25600];

fn active(s: Status) -> bool {
    ACTIVE.contains(&s)
}

fn matches(t: &TaskView, f: &str) -> bool {
    match f {
        "all" => true,
        "active" => active(t.status),
        "queued" => t.status == Status::Queued || t.status == Status::Paused,
        "done" => t.status == Status::Done,
        "error" => t.status == Status::Error,
        c => t.category == c,
    }
}

fn ss(s: impl Into<SharedString>) -> SharedString {
    s.into()
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn pending_path() -> std::path::PathBuf {
    crate::util::data_dir().join("pending-remove.json")
}

type Action = Box<dyn FnOnce(&mut Ctl)>;

struct ToastRec {
    item: ToastItem,
    acts: Vec<Option<Action>>,
    timer: slint::Timer,
    left: Duration,
    started: Instant,
}

pub(crate) struct Ctl {
    m: Arc<Manager>,
    w: MainWindow,
    // tutulmazsa tepsi simgesi kaybolur
    _tray: Tray,
    tasks: HashMap<String, TaskView>,
    order: Vec<String>,
    rows: Rc<VecModel<TaskItem>>,
    shown: Vec<String>,
    settings: Settings,
    filter: String,
    query: String,
    sel: HashSet<String>,
    anchor: Option<String>,
    hidden: HashSet<String>,
    just_done: HashSet<String>,
    just_added: HashSet<String>,
    seen: Option<HashSet<String>>,
    toasts: Vec<ToastRec>,
    toast_n: i32,
    menu_for: String,
    del_ids: Vec<String>,
    uu_id: String,
    tools: Option<crate::tools::ToolStatus>,
    free: u64,
    last_done: Option<Instant>,
    speed: f64,
    history: Vec<f64>,
    session: u64,
    eta_total: f64,
    detail_id: String,
    thumbs: HashMap<String, Option<slint::Image>>,
    pub(crate) dlg: dialogs::Dialogs,
    /// inmiş güncelleme
    update: Option<std::path::PathBuf>,
    timers: Vec<slint::Timer>,
}


pub fn run(m: Arc<Manager>) {
    let s = m.settings.lock().clone();
    let _ = slint::set_xdg_app_id("trawl");
    let w = MainWindow::new().expect("pencere açılamadı");
    // çeviri ancak ilk bileşenden sonra seçilebiliyor
    apply_lang(&s.lang);
    let tray = Tray::new().expect("tepsi");
    let rows = Rc::new(VecModel::<TaskItem>::default());
    w.global::<S>().set_rows(ModelRc::from(rows.clone()));
    let ctl = Ctl {
        m: m.clone(),
        w: w.clone_strong(),
        _tray: tray.clone_strong(),
        tasks: HashMap::new(),
        order: vec![],
        rows,
        shown: vec![],
        settings: s.clone(),
        filter: "all".into(),
        query: String::new(),
        sel: HashSet::new(),
        anchor: None,
        hidden: HashSet::new(),
        just_done: HashSet::new(),
        just_added: HashSet::new(),
        seen: None,
        toasts: vec![],
        toast_n: 0,
        menu_for: String::new(),
        del_ids: vec![],
        uu_id: String::new(),
        tools: None,
        free: 0,
        last_done: None,
        speed: 0.0,
        history: vec![],
        session: 0,
        eta_total: -1.0,
        detail_id: String::new(),
        thumbs: HashMap::new(),
        dlg: Default::default(),
        update: None,
        timers: vec![],
    };
    CTL.with(|c| *c.borrow_mut() = Some(ctl));
    wire(&w, &tray);
    with(|c| {
        c.apply_look();
        c.ingest(m.snapshot());
    });
    let sink_m = m.clone();
    m.app.set_sink(move |ev| {
        let _ = &sink_m;
        let _ = slint::invoke_from_event_loop(move || {
            with(|c| c.on_ev(ev));
        });
    });
    // otomatik başlatmada tepside sessiz aç
    let hidden = std::env::args().any(|a| a == "--tray") && s.tray;
    if !hidden {
        let _ = w.show();
        w.invoke_focus_list();
    }
    let ready = m.clone();
    slint::Timer::single_shot(Duration::from_millis(50), move || ready.ui_ready());
    refresh_tools();
    refresh_free(m.clone());
    app::spawn(check_updates());
    let free_timer = slint::Timer::default();
    let fm = m.clone();
    free_timer.start(slint::TimerMode::Repeated, Duration::from_secs(30), move || refresh_free(fm.clone()));
    #[cfg(debug_assertions)]
    let _demo = demo();
    let _ = slint::run_event_loop_until_quit();
    drop(free_timer);
    CTL.with(|c| c.borrow_mut().take());
}

fn apply_lang(lang: &str) {
    let en = lang == "en";
    fmt::set_en(en);
    let _ = slint::select_bundled_translation(if en { "en" } else { "" });
}

fn refresh_tools() {
    app::spawn(async {
        let s = crate::tools_status().await;
        later(move |c| {
            c.tools = Some(s);
            c.refresh_top();
            c.after_tools();
        });
    });
}

fn refresh_free(m: Arc<Manager>) {
    std::thread::spawn(move || {
        let f = crate::free_space(&m);
        later(move |c| {
            c.free = f;
            c.status_bar();
        });
    });
}

fn wire(w: &MainWindow, tray: &Tray) {
    let api = w.global::<Api>();
    api.on_act(|a, v| {
        with(|c| c.act(&a, &v));
    });
    api.on_key(|k, ctrl, shift, alt| with(|c| c.key(&k, ctrl, shift, alt)).unwrap_or(false));
    api.on_row_click(|id, ctrl, shift| {
        with(|c| {
            c.select(&id, ctrl, shift);
            c.refresh();
            c.w.invoke_focus_list();
        });
    });
    api.on_row_dbl(|id| {
        with(|c| {
            if c.tasks.get(id.as_str()).is_some_and(|t| t.status == Status::Done) {
                c.open_task(&id);
            } else {
                c.w.global::<S>().set_detail_open(true);
                c.refresh();
            }
        });
    });
    api.on_row_menu(|id, x, y| {
        with(|c| c.row_menu(&id, x, y));
    });
    api.on_row_primary(|id| {
        with(|c| c.primary(&id));
    });
    api.on_menu_pick(|k| {
        with(|c| c.menu_pick(&k));
    });
    api.on_toast_act(|id, i| {
        with(|c| c.toast_act(id, i));
    });
    api.on_toast_hold(|id, on| {
        with(|c| c.toast_hold(id, on));
    });
    api.on_set_query(|q| {
        with(|c| {
            c.query = q.to_string();
            c.refresh();
        });
    });
    api.on_set_filter(|f| {
        with(|c| {
            c.filter = f.to_string();
            c.refresh();
        });
    });
    api.on_omni(|v| {
        with(|c| {
            let v = v.trim().to_string();
            if !v.is_empty() {
                c.w.global::<S>().set_omni("".into());
                c.open_add(&v, Default::default(), "");
            }
        });
    });
    api.on_paste(|| ss(crate::read_clipboard().trim()));
    api.on_verify(|v| {
        with(|c| c.verify(&v));
    });
    api.on_set_limit(|i| {
        with(|c| c.set_limit(i));
    });
    api.on_update_url(|v| {
        with(|c| c.update_url(&v));
    });
    api.on_close_modal(|| {
        with(|c| c.close_modal());
    });
    tray.on_act(|a| {
        with(|c| c.tray_act(&a));
    });
    w.window().on_close_requested(|| {
        let keep = with(|c| crate::close_window(&c.m)).unwrap_or(false);
        if !keep {
            with(|c| c.quit());
        }
        slint::CloseRequestResponse::HideWindow
    });
    use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
    w.window().on_winit_window_event(|_, ev| {
        match ev {
            winit::event::WindowEvent::Focused(f) => {
                let f = *f;
                with(|c| c.m.app.set_focused(f));
            }
            winit::event::WindowEvent::DroppedFile(p) => {
                // .txt sürüklenirse içindeki bağlantılar eklenir
                let p = p.to_string_lossy().to_string();
                with(|c| c.import_file(p));
            }
            _ => {}
        }
        EventResult::Propagate
    });
    crate::ui::dialogs::wire(w);
}

mod dialogs;

impl Ctl {
    fn s(&self) -> S<'_> {
        self.w.global::<S>()
    }

    fn on_ev(&mut self, ev: Ev) {
        match ev {
            Ev::Tick(s) => self.ingest(s),
            Ev::Notice(v) => self.notice(v),
            Ev::Settings(s) => {
                let lang = s.lang != self.settings.lang;
                self.settings = s;
                if lang {
                    apply_lang(&self.settings.lang);
                }
                self.apply_look();
                self.status_bar();
                dialogs::settings_changed(self);
            }
            Ev::Tools(v) => dialogs::tools_progress(self, v),
            Ev::Scrape(p, f) => dialogs::scrape_progress(self, p, f),
            Ev::Show => self.show(),
            Ev::Exit => self.quit(),
            Ev::Taskbar(n, pct, unknown) => taskbar(&self.w, n, pct, unknown),
        }
    }

    pub(crate) fn show(&mut self) {
        let _ = self.w.show();
        self.w.invoke_focus_list();
        use slint::winit_030::WinitWindowAccessor;
        self.w.window().with_winit_window(|w| {
            w.set_minimized(false);
            w.focus_window();
        });
    }

    pub(crate) fn quit(&mut self) {
        // indirilmiş güncelleme varsa çıkarken kur
        if let Some(p) = self.update.take() {
            crate::update::install_quiet(&p);
        }
        let _ = self.w.hide();
        crate::quit(&self.m);
        let _ = slint::quit_event_loop();
    }

    fn tray_act(&mut self, a: &str) {
        match a {
            "show" => self.show(),
            "pause-all" => crate::pause_all(&self.m),
            "resume-all" => crate::resume_all(&self.m),
            "quit" => self.quit(),
            _ => {}
        }
    }

    pub(crate) fn apply_look(&mut self) {
        let st = &self.settings;
        let theme = self.w.global::<Theme>();
        theme.set_mode(match st.theme.as_str() {
            "light" => 1,
            "dark" => 2,
            _ => 0,
        });
        theme.set_accent_name(ss(if st.accent.is_empty() { "cobalt" } else { st.accent.as_str() }));
        theme.set_motion(match st.motion_mode.as_str() {
            "reduced" => 1,
            "off" => 2,
            _ => 0,
        });
        let (h, compact) = match st.density.as_str() {
            "compact" => (36, true),
            "comfortable" => (52, false),
            _ => (44, false),
        };
        self.s().set_row_h(h);
        self.s().set_compact(compact);
        use slint::winit_030::WinitWindowAccessor;
        let want = match st.theme.as_str() {
            "dark" => Some(slint::winit_030::winit::window::Theme::Dark),
            "light" => Some(slint::winit_030::winit::window::Theme::Light),
            _ => None,
        };
        self.w.window().with_winit_window(|w| w.set_theme(want));
    }

    // anlık görüntü
    fn ingest(&mut self, s: Snapshot) {
        match s.ids {
            Some(ids) => {
                for t in s.tasks {
                    self.tasks.insert(t.id.clone(), t);
                }
                let keep: HashSet<&String> = ids.iter().collect();
                self.tasks.retain(|k, _| keep.contains(k));
                self.order = ids;
            }
            None => {
                self.order = s.tasks.iter().map(|t| t.id.clone()).collect();
                self.tasks = s.tasks.into_iter().map(|t| (t.id.clone(), t)).collect();
            }
        }
        match &self.seen {
            None => self.flush_pending(),
            Some(seen) => {
                let added: Vec<String> = self.order.iter().filter(|i| !seen.contains(*i)).cloned().collect();
                if !added.is_empty() && added.len() <= 5 && self.settings.motion_mode != "off" {
                    self.just_added.extend(added.iter().cloned());
                    self.after(900, move |c| {
                        for i in &added {
                            c.just_added.remove(i);
                        }
                        c.refresh();
                    });
                }
            }
        }
        self.seen = Some(self.order.iter().cloned().collect());
        self.speed = s.speed;
        self.history = s.history;
        self.session = s.session;
        self.eta_total = s.eta_total;
        self.refresh();
    }

    fn after(&mut self, ms: u64, f: impl FnOnce(&mut Ctl) + 'static) {
        let tm = slint::Timer::default();
        let mut f = Some(f);
        tm.start(slint::TimerMode::SingleShot, Duration::from_millis(ms), move || {
            if let Some(f) = f.take() {
                with(f);
            }
        });
        self.timers.retain(|t| t.running());
        self.timers.push(tm);
    }

    fn list(&self) -> Vec<&TaskView> {
        let q = self.query.trim().to_lowercase();
        self.order
            .iter()
            .filter_map(|i| self.tasks.get(i))
            .filter(|t| !self.hidden.contains(&t.id))
            .filter(|t| q.is_empty() || format!("{} {} {}", t.name, t.title, t.url).to_lowercase().contains(&q))
            .filter(|t| matches(t, &self.filter))
            .collect()
    }

    fn sel_ids(&self) -> Vec<String> {
        self.order.iter().filter(|i| self.sel.contains(*i) && !self.hidden.contains(*i)).cloned().collect()
    }

    fn focused(&self) -> Option<&TaskView> {
        if self.sel.len() != 1 {
            return None;
        }
        self.sel.iter().next().and_then(|i| self.tasks.get(i))
    }

    pub(crate) fn refresh(&mut self) {
        let items: Vec<TaskItem> = self.list().iter().map(|t| self.item(t)).collect();
        let ids: Vec<String> = items.iter().map(|i| i.id.to_string()).collect();
        if ids == self.shown {
            for (i, it) in items.into_iter().enumerate() {
                if self.rows.row_data(i).as_ref() != Some(&it) {
                    self.rows.set_row_data(i, it);
                }
            }
        } else {
            self.rows.set_vec(items);
            self.shown = ids;
        }
        self.sel.retain(|i| self.tasks.contains_key(i));
        let s = self.s();
        let mut counts = vec![0i32; 12];
        let keys = ["all", "active", "queued", "done", "error", "video", "muzik", "belge", "program", "arsiv", "resim", "diger"];
        for t in self.tasks.values().filter(|t| !self.hidden.contains(&t.id)) {
            for (k, key) in keys.iter().enumerate() {
                if matches(t, key) {
                    counts[k] += 1;
                }
            }
        }
        s.set_counts(model(counts));
        s.set_filter(ss(&self.filter));
        let title = match self.filter.as_str() {
            "all" => t("Tüm indirmeler"),
            "active" => t("İndiriliyor"),
            "queued" => t("Sırada"),
            "done" => t("Tamamlanan"),
            "error" => t("İndirilemeyen"),
            f => CATS.iter().find(|c| c.0 == f).map(|c| t(c.1)).unwrap_or_default(),
        };
        s.set_title(ss(title));
        s.set_shown(self.shown.len() as i32);
        s.set_has_tasks(self.tasks.values().any(|t| !self.hidden.contains(&t.id)));
        s.set_sel_count(self.sel_ids().len() as i32);
        let vis = || self.tasks.values().filter(|t| !self.hidden.contains(&t.id));
        s.set_any_active(vis().any(|t| active(t.status)));
        s.set_any_paused(vis().any(|t| t.status == Status::Paused));
        s.set_any_done(vis().any(|t| t.status == Status::Done));
        self.status_bar();
        self.detail();
    }

    pub(crate) fn refresh_top(&mut self) {
        let miss = self.tools.as_ref().is_some_and(|x| x.ytdlp.is_empty() || x.ffmpeg.is_empty());
        self.s().set_missing_tools(miss);
    }

    fn item(&self, tk: &TaskView) -> TaskItem {
        let act = active(tk.status);
        let pct = if tk.size > 0 { (tk.done as f64 / tk.size as f64).min(1.0) } else { 0.0 };
        let stalled = tk.status == Status::Downloading && tk.eta == -2.0;
        let (st_text, st_icon) = if stalled {
            (t("Bekleniyor"), "offline")
        } else if matches!(tk.status, Status::Processing | Status::Probing) && !tk.stage.is_empty() {
            (t(&tk.stage), "spin")
        } else if tk.status == Status::Queued && !tk.stage.is_empty() {
            (t(&tk.stage), "offline")
        } else {
            match tk.status {
                Status::Queued => (t("Sırada"), "clock"),
                Status::Probing => (t("Bağlanıyor"), "spin"),
                Status::Downloading => (t("İndiriliyor"), "down"),
                Status::Processing => (t("İşleniyor"), "spin"),
                Status::Paused => (t("Duraklatıldı"), "pause"),
                Status::Done => (t("Tamamlandı"), "ok"),
                Status::Error => (t("İndirilemedi"), "warn"),
            }
        };
        let st_kind = if stalled {
            4
        } else {
            match tk.status {
                Status::Downloading | Status::Probing | Status::Processing => 1,
                Status::Done => 2,
                Status::Error => 3,
                _ => 0,
            }
        };
        let bar = bar_state(tk);
        let total = if tk.size > 0 { tk.size } else { tk.done };
        let (sa, su) = fmt::bytes_parts(total as f64);
        let (da, du) = fmt::bytes_parts(tk.done as f64);
        let (size_a, size_u, size_rest) = if tk.status == Status::Done || tk.size == 0 {
            if total > 0 {
                (sa.clone(), su.clone(), String::new())
            } else {
                ("—".into(), String::new(), String::new())
            }
        } else {
            (da.clone(), du.clone(), format!(" / {sa} {su}"))
        };
        let meta = if tk.status == Status::Error {
            t(&tk.error)
        } else {
            let h = fmt::host(&tk.url);
            if tk.quality.is_empty() { h } else { format!("{h} · {}", tk.quality) }
        };
        let lv_size = if tk.status != Status::Done && tk.status != Status::Error && tk.size > 0 { format!("{da} {du} / {sa} {su}") } else { String::new() };
        let lv_speed = if act && tk.speed > 0.0 {
            let mut s = fmt::speed(tk.speed);
            if tk.status == Status::Downloading && tk.eta != -2.0 {
                let e = fmt::eta(tk.eta);
                if !e.is_empty() {
                    s = format!("{s} · {e}");
                }
            }
            s
        } else {
            String::new()
        };
        let (pri_icon, pri_tip, has_pri) = match tk.status {
            Status::Done => ("external", t("Aç"), true),
            Status::Processing => ("", String::new(), false),
            _ if act => ("pause", t("Duraklat"), true),
            Status::Error => ("retry", t("Yeniden dene"), true),
            _ => ("play", t("Sürdür"), true),
        };
        let name = [&tk.name, &tk.title].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_else(|| {
            let h = fmt::host(&tk.url);
            if h.is_empty() { t("Hazırlanıyor") } else { h }
        });
        TaskItem {
            id: ss(&tk.id),
            tip: ss(if tk.name.is_empty() { &tk.title } else { &tk.name }),
            name: ss(name),
            meta_err: tk.status == Status::Error,
            meta: ss(meta),
            lv_size: ss(lv_size),
            lv_speed: ss(lv_speed),
            cat: ss(CATS.iter().find(|c| c.0 == tk.category).map(|c| c.2).unwrap_or("file")),
            st_text: ss(st_text),
            st_icon: ss(st_icon),
            st_kind,
            st_spin: st_icon == "spin",
            is_done: tk.status == Status::Done,
            ago: ss(fmt::ago(tk.finished)),
            pct: pct as f32,
            bar,
            notches: if tk.kind == Kind::Http { tk.segs.len() as i32 } else { 0 },
            pct_text: ss(if tk.size > 0 && tk.status != Status::Processing { fmt::pct((pct * 100.0).floor()) } else { String::new() }),
            size_a: ss(size_a),
            size_u: ss(size_u),
            size_rest: ss(size_rest),
            speed: ss(if act && tk.speed > 0.0 { fmt::speed(tk.speed) } else { String::new() }),
            eta: ss(if tk.status == Status::Downloading && tk.eta != -2.0 { fmt::eta(tk.eta) } else { String::new() }),
            pri_icon: ss(pri_icon),
            pri_tip: ss(pri_tip),
            has_pri,
            sel: self.sel.contains(&tk.id),
            settle: self.just_done.contains(&tk.id),
            arrive: self.just_added.contains(&tk.id),
        }
    }

    pub(crate) fn status_bar(&mut self) {
        let s = self.s();
        let n = |f: fn(Status) -> bool| self.tasks.values().filter(|t| f(t.status)).count();
        let act = n(active);
        let queued = n(|s| s == Status::Queued);
        s.set_live(self.speed > 0.0);
        s.set_speed(ss(if self.speed > 0.0 { fmt::speed(self.speed) } else { t("0 B/sn") }));
        let src: Vec<f64> = self.history.iter().rev().take(40).rev().copied().collect();
        let mut src = src;
        while src.len() < 40 {
            src.insert(0, 0.0);
        }
        let max = src.iter().copied().fold(256.0 * 1024.0, f64::max);
        s.set_hist(model(src.iter().map(|v| (v / max) as f32).collect()));
        s.set_st_active(ss(tf("{n} indiriliyor", &[("n", act.to_string())])));
        s.set_st_queued(ss(if queued > 0 { tf("{n} sırada", &[("n", queued.to_string())]) } else { String::new() }));
        s.set_st_eta(ss(if self.eta_total > 0.0 { tf("tümü için {eta}", &[("eta", fmt::eta(self.eta_total))]) } else { String::new() }));
        let lim = self.settings.speed_limit;
        s.set_st_limit(ss(if lim > 0 { tf("Hız sınırı {v}", &[("v", fmt::speed(lim as f64 * 1024.0))]) } else { String::new() }));
        s.set_st_session(ss(if self.session > 0 { tf("Bu oturumda {v}", &[("v", fmt::bytes(self.session as f64))]) } else { String::new() }));
        s.set_st_free(ss(if self.free > 0 { tf("{v} boş", &[("v", fmt::bytes(self.free as f64))]) } else { String::new() }));
        s.set_st_free_low(self.free > 0 && self.free < 2 << 30);
    }

    fn detail(&mut self) {
        let Some(tk) = self.focused().cloned() else {
            self.s().set_has_detail(false);
            self.detail_id.clear();
            return;
        };
        if self.detail_id != tk.id {
            self.detail_id = tk.id.clone();
            self.s().set_sum("".into());
            self.s().set_sum_res("".into());
        }
        let act = active(tk.status);
        let pct = if tk.size > 0 { (tk.done as f64 / tk.size as f64).min(1.0) } else { 0.0 };
        let mut kv = vec![Kv { k: ss(t("Boyut")), v: ss(if tk.size > 0 { fmt::bytes(tk.size as f64) } else { t("Bilinmiyor") }), ok: false }];
        if tk.status != Status::Done {
            kv.push(Kv { k: ss(t("İnen")), v: ss(fmt::bytes(tk.done as f64)), ok: false });
        }
        if tk.kind == Kind::Http && !tk.segs.is_empty() {
            kv.push(Kv { k: ss(t("Bağlantı")), v: ss(tf("{c} açık · {s} parça", &[("c", tk.conns.to_string()), ("s", tk.segs.len().to_string())])), ok: false });
        }
        kv.push(Kv { k: ss(t("Devam")), v: ss(t(if tk.kind == Kind::Media || tk.resumable { "Kaldığı yerden sürer" } else { "Desteklenmiyor, baştan iner" })), ok: false });
        if !tk.verified.is_empty() {
            kv.push(Kv { k: ss(t("Sağlama")), v: ss(tf("{algo} sunucudakiyle aynı", &[("algo", tk.verified.clone())])), ok: true });
        }
        if !tk.quality.is_empty() {
            kv.push(Kv { k: ss(t("Biçim")), v: ss(&tk.quality), ok: false });
        }
        kv.push(Kv { k: ss(t("Eklendi")), v: ss(fmt::abs_time(tk.created)), ok: false });
        if tk.finished > 0 {
            kv.push(Kv { k: ss(t("Bitti")), v: ss(fmt::abs_time(tk.finished)), ok: false });
        }
        let mut lims: Vec<u64> = LIMITS.to_vec();
        if tk.speed_limit > 0 && !lims.contains(&tk.speed_limit) {
            lims.push(tk.speed_limit);
        }
        let limit = lims.iter().position(|l| *l == tk.speed_limit).unwrap_or(0) as i32;
        let sub = if act && tk.speed > 0.0 { fmt::speed(tk.speed) } else { String::new() }
            + &if act && tk.eta >= 0.0 {
                format!(" · {}", tf("{eta} kaldı", &[("eta", fmt::eta(tk.eta))]))
            } else if act && tk.eta == -2.0 {
                format!(" · {}", t("Bekleniyor"))
            } else {
                String::new()
            };
        let segs: Vec<Seg3> = tk.segs.iter().map(|g| Seg3 { a: g[0], b: g[1], f: g[2] }).collect();
        let thumb = if tk.thumb.is_empty() { None } else { self.thumb(&tk.thumb) };
        let d = Detail {
            id: ss(&tk.id),
            title: ss([&tk.name, &tk.title].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_else(|| fmt::host(&tk.url))),
            has_thumb: thumb.is_some(),
            thumb: thumb.unwrap_or_default(),
            err: ss(if tk.status == Status::Error { t(&tk.error) } else { String::new() }),
            show_prog: tk.status != Status::Done,
            big: ss(if tk.size > 0 { fmt::pct1(pct * 100.0) } else { fmt::bytes(tk.done as f64) }),
            sub: ss(sub.trim_start_matches(" · ")),
            pct: pct as f32,
            bar: bar_state(&tk),
            segs: model(segs),
            phase: ss(if tk.status == Status::Processing && !tk.stage.is_empty() { t(&tk.stage) } else { String::new() }),
            kv: model(kv),
            has_limit: tk.status != Status::Done,
            limit,
            limits: model(lims.iter().map(|l| ss(if *l > 0 { fmt::speed(*l as f64 * 1024.0) } else { t("Sınırsız") })).collect()),
            url: ss(&tk.url),
            page: ss(if tk.page != tk.url { tk.page.as_str() } else { "" }),
            loc: ss(if tk.path.is_empty() { &tk.folder } else { &tk.path }),
            done: tk.status == Status::Done,
            has_path: !tk.path.is_empty(),
            can_pause: act && tk.status != Status::Processing,
            can_resume: !act && tk.status != Status::Done && tk.status != Status::Processing,
            resume_label: ss(t(if tk.status == Status::Error { "Yeniden dene" } else { "Sürdür" })),
            resume_icon: ss(if tk.status == Status::Error { "retry" } else { "play" }),
            can_update: !act && tk.status != Status::Done,
            can_restart: !act,
        };
        self.s().set_detail(d);
        self.s().set_has_detail(true);
    }

    fn thumb(&mut self, url: &str) -> Option<slint::Image> {
        if let Some(i) = self.thumbs.get(url) {
            return i.clone();
        }
        self.thumbs.insert(url.to_string(), None);
        let u = url.to_string();
        app::spawn(async move {
            let buf = fetch_thumb(&u).await;
            later(move |c| {
                if let Some(b) = buf {
                    c.thumbs.insert(u, Some(slint::Image::from_rgba8(b)));
                    c.detail();
                }
            });
        });
        None
    }

    fn set_limit(&mut self, i: i32) {
        let Some(t) = self.focused().cloned() else { return };
        let mut lims: Vec<u64> = LIMITS.to_vec();
        if t.speed_limit > 0 && !lims.contains(&t.speed_limit) {
            lims.push(t.speed_limit);
        }
        if let Some(kb) = lims.get(i as usize) {
            crate::set_task_limit(&self.m, t.id.clone(), *kb);
        }
    }

    fn verify(&mut self, v: &str) {
        let Some(id) = self.focused().map(|t| t.id.clone()) else { return };
        if v.trim().is_empty() {
            return;
        }
        self.s().set_sum_busy(true);
        self.s().set_sum_res("".into());
        let (m, v) = (self.m.clone(), v.to_string());
        app::spawn(async move {
            let r = crate::verify_hash(&m, id, v).await;
            later(move |c| {
                c.s().set_sum_busy(false);
                match r {
                    Ok(x) => {
                        let ok = x["ok"].as_bool().unwrap_or(false);
                        let algo = x["algo"].as_str().unwrap_or("").to_string();
                        c.s().set_sum_ok(ok);
                        c.s().set_sum_res(ss(tf(if ok { "{algo} tutuyor, dosya sağlam" } else { "{algo} tutmuyor. Dosya bozuk ya da değiştirilmiş olabilir" }, &[("algo", algo)])));
                    }
                    Err(e) => {
                        c.toast("error", &t("Doğrulanamadı"), &t(&e), 5000, vec![]);
                    }
                }
            });
        });
    }

    // seçim
    fn select(&mut self, id: &str, ctrl: bool, shift: bool) {
        if shift {
            if let Some(a) = self.anchor.clone() {
                let v: Vec<String> = self.list().iter().map(|t| t.id.clone()).collect();
                if let (Some(x), Some(y)) = (v.iter().position(|i| *i == a), v.iter().position(|i| i == id)) {
                    let (lo, hi) = if x < y { (x, y) } else { (y, x) };
                    self.sel = v[lo..=hi].iter().cloned().collect();
                    return;
                }
            }
        }
        if ctrl {
            if !self.sel.remove(id) {
                self.sel.insert(id.to_string());
            }
        } else {
            self.sel = HashSet::from([id.to_string()]);
        }
        self.anchor = Some(id.to_string());
    }

    fn scroll_to(&mut self, id: &str) {
        if let Some(i) = self.shown.iter().position(|x| x == id) {
            self.w.invoke_scroll_to(i as i32);
        }
    }

    fn show_task(&mut self, id: &str) {
        self.filter = "all".into();
        self.select(id, false, false);
        self.s().set_detail_open(true);
        self.refresh();
        self.scroll_to(id);
    }

    fn move_sel(&mut self, d: i32, extend: bool) {
        let v: Vec<String> = self.list().iter().map(|t| t.id.clone()).collect();
        if v.is_empty() {
            return;
        }
        let cur = self.anchor.as_ref().and_then(|a| v.iter().position(|x| x == a));
        let i = match cur {
            None => 0,
            Some(c) => (c as i32 + d).clamp(0, v.len() as i32 - 1) as usize,
        };
        let id = v[i].clone();
        if extend {
            let a = self.anchor.clone();
            self.select(&id, false, true);
            self.anchor = a;
        } else {
            self.select(&id, false, false);
        }
        self.refresh();
        self.scroll_to(&id);
    }

    fn key(&mut self, k: &str, ctrl: bool, shift: bool, _alt: bool) -> bool {
        use slint::platform::Key;
        let is = |key: Key| k == SharedString::from(key).as_str();
        let kl = k.to_lowercase();
        if ctrl && kl == "n" {
            self.open_add("", Default::default(), "");
            return true;
        }
        if ctrl && kl == "f" {
            self.w.invoke_focus_search();
            return true;
        }
        if ctrl && k == "," {
            self.open_modal("settings");
            return true;
        }
        if !self.s().get_modal().is_empty() {
            return false;
        }
        let sel = self.sel_ids();
        if ctrl && kl == "v" {
            self.paste_add();
        } else if ctrl && kl == "a" {
            self.sel = self.list().iter().map(|t| t.id.clone()).collect();
            self.refresh();
        } else if is(Key::DownArrow) || is(Key::UpArrow) {
            self.move_sel(if is(Key::DownArrow) { 1 } else { -1 }, shift);
        } else if is(Key::Home) || is(Key::End) {
            let v: Vec<String> = self.list().iter().map(|t| t.id.clone()).collect();
            if let Some(id) = if is(Key::Home) { v.first() } else { v.last() }.cloned() {
                self.select(&id, false, false);
                self.refresh();
                self.scroll_to(&id);
            }
        } else if is(Key::Escape) {
            self.sel.clear();
            self.refresh();
        } else if sel.is_empty() {
            return false;
        } else if is(Key::Delete) {
            if shift {
                self.ask_delete(sel);
            } else {
                self.remove(sel);
            }
        } else if k == " " || (ctrl && kl == "p") {
            let any = sel.iter().any(|i| self.tasks.get(i).is_some_and(|t| active(t.status)));
            for id in sel {
                if any {
                    crate::pause(&self.m, id)
                } else {
                    crate::resume(&self.m, id)
                }
            }
        } else if is(Key::Return) {
            match self.focused().map(|t| (t.id.clone(), t.status)) {
                Some((id, Status::Done)) => self.open_task(&id),
                _ => {
                    let o = !self.s().get_detail_open();
                    self.s().set_detail_open(o);
                }
            }
        } else {
            return false;
        }
        true
    }

    fn paste_add(&mut self) {
        let c = crate::read_clipboard();
        let c = c.trim();
        if !(c.starts_with("http://") || c.starts_with("https://")) {
            return;
        }
        self.open_add(c, Default::default(), "");
        if !self.settings.clipboard && !self.settings.clipboard_asked {
            self.save(|s| s.clipboard_asked = true);
            self.toast(
                "info",
                &t("Kopyaladığınız bağlantıları otomatik algılayalım mı?"),
                &t("Panoyu yalnızca bağlantı için izler, istediğiniz an kapatırsınız."),
                12000,
                vec![(t("Aç"), Box::new(|c: &mut Ctl| c.save(|s| s.clipboard = true))), (t("Hayır"), Box::new(|_: &mut Ctl| {}))],
            );
        }
    }

    pub(crate) fn save(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        crate::set_settings(&self.m, self.settings.clone());
        self.apply_look();
        self.status_bar();
    }

    // eylemler
    fn act(&mut self, a: &str, v: &str) {
        let m = self.m.clone();
        match a {
            "open" => match v {
                "add" => self.open_add("", Default::default(), ""),
                x if x.starts_with("settings") => {
                    dialogs::open_settings(self, x.strip_prefix("settings:").unwrap_or(""));
                }
                x => self.open_modal(x),
            },
            "reveal" => self.reveal(v),
            "copy-url" => {
                crate::write_clipboard(v.to_string());
                self.toast("ok", &t("Panoya kopyalandı"), "", 1500, vec![]);
            }
            "open-page" => {
                if app::open_path(v).is_err() {
                    crate::write_clipboard(v.to_string());
                }
            }
            "reveal-sel" => {
                if let Some(id) = self.focused().map(|t| t.id.clone()) {
                    self.reveal(&id);
                }
            }
            "open-task" => self.open_task(v),
            "pause" => crate::pause(&m, v.to_string()),
            "resume" => crate::resume(&m, v.to_string()),
            "restart" => crate::restart(&m, v.to_string()),
            "update-url-open" => self.open_update(v),
            "remove" => self.remove(vec![v.to_string()]),
            "delete-ask" => self.ask_delete(vec![v.to_string()]),
            "bulk" => {
                let ids = self.sel_ids();
                match v {
                    "resume" => ids.into_iter().for_each(|i| crate::resume(&m, i)),
                    "pause" => ids.into_iter().for_each(|i| crate::pause(&m, i)),
                    "remove" => self.remove(ids),
                    "delete" => self.ask_delete(ids),
                    _ => {
                        self.sel.clear();
                        self.refresh();
                    }
                }
            }
            "resume-all" => crate::resume_all(&m),
            "pause-all" => crate::pause_all(&m),
            "clear-done" => {
                let ids: Vec<String> = self.order.iter().filter(|i| !self.hidden.contains(*i) && self.tasks.get(*i).is_some_and(|t| t.status == Status::Done)).cloned().collect();
                self.remove(ids);
            }
            "delete-confirm" => self.confirm_delete(),
            _ => eprintln!("bilinmeyen eylem {a}"),
        }
    }

    fn primary(&mut self, id: &str) {
        let Some(st) = self.tasks.get(id).map(|t| t.status) else { return };
        let m = self.m.clone();
        match st {
            Status::Done => self.open_task(id),
            s if active(s) => crate::pause(&m, id.to_string()),
            Status::Queued => crate::start_now(&m, id.to_string()),
            _ => crate::resume(&m, id.to_string()),
        }
    }

    fn reveal(&mut self, id: &str) {
        if let Err(e) = crate::reveal_task(&self.m, id.to_string()) {
            self.toast("error", &t("Açılamadı"), &t(&e), 5000, vec![]);
        }
    }

    fn open_task(&mut self, id: &str) {
        if let Err(e) = crate::open_task(&self.m, id.to_string()) {
            let (a, b) = (id.to_string(), self.tasks.get(id).map(|t| t.folder.clone()).unwrap_or_default());
            self.toast(
                "error",
                &t("Açılamadı"),
                &t(&e),
                8000,
                vec![
                    (t("Yeniden indir"), Box::new(move |c: &mut Ctl| crate::restart(&c.m, a))),
                    (t("Klasörü aç"), Box::new(move |c: &mut Ctl| drop(crate::open_folder(&c.m, Some(b))))),
                ],
            );
        }
    }

    fn row_menu(&mut self, id: &str, x: f32, y: f32) {
        if !self.sel.contains(id) {
            self.select(id, false, false);
            self.refresh();
        }
        let Some(tk) = self.tasks.get(id).cloned() else { return };
        self.menu_for = id.to_string();
        let mi = |key: &str, label: &str, icon: &str, kbd: &str, danger: bool| MenuItem { key: ss(key), label: ss(t(label)), icon: ss(icon), kbd: ss(t(kbd)), danger, sep: false };
        let sep = MenuItem { sep: true, ..Default::default() };
        let mut v = vec![];
        let n = self.sel_ids().len();
        let head = if n > 1 {
            v.push(mi("bulk-resume", "Sürdür", "play", "", false));
            v.push(mi("bulk-pause", "Duraklat", "pause", "", false));
            v.push(sep.clone());
            v.push(mi("bulk-remove", "Listeden kaldır", "x", "Del", false));
            v.push(mi("bulk-delete", "Diskten sil", "trash", "Shift Del", true));
            tf("{n} indirme", &[("n", n.to_string())])
        } else {
            let act = active(tk.status);
            if tk.status == Status::Done {
                v.push(mi("open", "Aç", "external", "Enter", false));
            }
            v.push(mi("reveal", "Klasörde göster", "folder", "", false));
            if act && tk.status != Status::Processing {
                v.push(mi("pause", "Duraklat", "pause", "Boşluk", false));
            }
            if matches!(tk.status, Status::Paused | Status::Error) {
                v.push(mi("resume", "Sürdür", "play", "Boşluk", false));
            }
            if matches!(tk.status, Status::Queued | Status::Paused) {
                v.push(mi("start", "Hemen başlat", "bolt", "", false));
            }
            if !act && tk.status != Status::Done {
                v.push(mi("update", "Bağlantıyı güncelle", "link", "", false));
            }
            v.push(mi("copy", "Bağlantıyı kopyala", "copy", "", false));
            v.push(mi("top", "En üste taşı", "top", "", false));
            if !act {
                v.push(mi("restart", "Baştan indir", "retry", "", false));
            }
            v.push(sep);
            v.push(mi("remove", "Listeden kaldır", "x", "Del", false));
            if !tk.path.is_empty() {
                v.push(mi("delete", "Diskten sil", "trash", "Shift Del", true));
            }
            String::new()
        };
        let s = self.s();
        s.set_menu(model(v));
        s.set_menu_head(ss(head));
        self.w.invoke_show_menu(x, y);
    }

    fn menu_pick(&mut self, k: &str) {
        let id = self.menu_for.clone();
        let m = self.m.clone();
        match k {
            "bulk-resume" => self.act("bulk", "resume"),
            "bulk-pause" => self.act("bulk", "pause"),
            "bulk-remove" => self.act("bulk", "remove"),
            "bulk-delete" => self.act("bulk", "delete"),
            "open" => self.open_task(&id),
            "reveal" => self.reveal(&id),
            "pause" => crate::pause(&m, id),
            "resume" => crate::resume(&m, id),
            "start" => crate::start_now(&m, id),
            "update" => self.open_update(&id),
            "copy" => {
                if let Some(u) = self.tasks.get(&id).map(|t| t.url.clone()) {
                    crate::write_clipboard(u);
                }
            }
            "top" => crate::move_task(&m, id, 0),
            "restart" => crate::restart(&m, id),
            "remove" => self.remove(vec![id]),
            "delete" => self.ask_delete(vec![id]),
            _ => {}
        }
    }

    // kaldır, 6 sn içinde geri alınabilir
    fn remove(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        self.hidden.extend(ids.iter().cloned());
        for i in &ids {
            self.sel.remove(i);
        }
        let running: Vec<String> = ids.iter().filter(|i| self.tasks.get(*i).is_some_and(|t| active(t.status) || t.status == Status::Queued)).cloned().collect();
        for i in &running {
            crate::pause(&self.m, i.clone());
        }
        pending(&ids, true);
        self.refresh();
        let title = if ids.len() == 1 { t("İndirme listeden kaldırıldı") } else { tf("{n} indirme listeden kaldırıldı", &[("n", ids.len().to_string())]) };
        let (ids2, ids3) = (ids.clone(), ids.clone());
        let tid = self.toast(
            "info",
            &title,
            "",
            6000,
            vec![(
                t("Geri al"),
                Box::new(move |c: &mut Ctl| {
                    pending(&ids2, false);
                    for i in &running {
                        crate::resume(&c.m, i.clone());
                    }
                    for i in &ids2 {
                        c.hidden.remove(i);
                    }
                    c.refresh();
                }),
            )],
        );
        // toast kendi süresiyle kapanınca kaldırma kesinleşir
        if let Some(tr) = self.toasts.iter_mut().find(|x| x.item.id == tid) {
            tr.acts.push(Some(Box::new(move |c: &mut Ctl| {
                for i in &ids3 {
                    let (m, i) = (c.m.clone(), i.clone());
                    app::spawn(async move {
                        let _ = crate::remove(&m, i, false).await;
                    });
                }
                pending(&ids3, false);
                let ids4 = ids3.clone();
                c.after(800, move |c| {
                    for i in &ids4 {
                        c.hidden.remove(i);
                    }
                    c.refresh();
                });
            })));
        }
    }

    fn flush_pending(&mut self) {
        let ids: Vec<String> = std::fs::read(pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for i in ids {
            let m = self.m.clone();
            app::spawn(async move {
                let _ = crate::remove(&m, i, false).await;
            });
        }
        let _ = std::fs::remove_file(pending_path());
    }

    fn ask_delete(&mut self, ids: Vec<String>) {
        let ts: Vec<&TaskView> = ids.iter().filter_map(|i| self.tasks.get(i)).collect();
        if ts.is_empty() {
            return;
        }
        let n = ts.len();
        let size: u64 = ts.iter().map(|t| if t.status == Status::Done { t.size } else { t.done }).sum();
        let s = self.s();
        s.set_del_title(ss(if n == 1 { t("Dosya diskten silinsin mi?") } else { tf("{n} dosya diskten silinsin mi?", &[("n", n.to_string())]) }));
        let mut body = String::new();
        if size > 0 {
            body = tf("{size} yer açılacak.", &[("size", fmt::bytes(size as f64))]) + " ";
        }
        body += &t("Dosyalar Geri Dönüşüm Kutusu'na taşınır, oradan geri alabilirsiniz.");
        s.set_del_body(ss(body));
        self.del_ids = ids;
        self.open_modal("confirm-delete");
    }

    fn confirm_delete(&mut self) {
        let ids = std::mem::take(&mut self.del_ids);
        self.close_modal();
        for i in &ids {
            self.sel.remove(i);
        }
        let m = self.m.clone();
        let n = ids.len();
        app::spawn(async move {
            for i in ids {
                let _ = crate::remove(&m, i, true).await;
            }
            later(move |c| {
                let title = if n == 1 { t("Dosya Geri Dönüşüm Kutusu'na taşındı") } else { tf("{n} dosya Geri Dönüşüm Kutusu'na taşındı", &[("n", n.to_string())]) };
                c.toast("ok", &title, "", 5000, vec![]);
            });
        });
    }

    fn open_update(&mut self, id: &str) {
        let Some(tk) = self.tasks.get(id).cloned() else { return };
        self.uu_id = id.to_string();
        let s = self.s();
        s.set_uu_body(ss(tf("Süresi dolan bağlantının yerine yenisini yapıştırın. Aynı dosyaysa inen {size} korunur ve kaldığı yerden sürer.", &[("size", fmt::bytes(tk.done as f64))])));
        s.set_uu_src(ss(format!("{} · {}", fmt::host(&tk.url), tk.name)));
        s.set_uu_url("".into());
        s.set_uu_err("".into());
        s.set_uu_busy(false);
        self.open_modal("update-url");
    }

    fn update_url(&mut self, v: &str) {
        let (m, id, url) = (self.m.clone(), self.uu_id.clone(), v.trim().to_string());
        if url.is_empty() {
            return;
        }
        self.s().set_uu_busy(true);
        self.s().set_uu_err("".into());
        app::spawn(async move {
            let r = crate::update_url(&m, id, url).await;
            later(move |c| {
                c.s().set_uu_busy(false);
                match r {
                    Ok(()) => {
                        c.close_modal();
                        c.toast("ok", &t("Bağlantı güncellendi, indirme kaldığı yerden sürüyor"), "", 5000, vec![]);
                    }
                    Err(e) => c.s().set_uu_err(ss(t(&e))),
                }
            });
        });
    }

    pub(crate) fn open_modal(&mut self, name: &str) {
        if name == "ext" {
            dialogs::open_ext(self);
        }
        self.w.invoke_hide_menu();
        self.s().set_modal(ss(name));
    }

    pub(crate) fn close_modal(&mut self) {
        let was = self.s().get_modal().to_string();
        self.s().set_modal("".into());
        dialogs::closed(self, &was);
        self.w.invoke_focus_list();
    }

    pub(crate) fn open_add(&mut self, url: &str, headers: std::collections::BTreeMap<String, String>, filename: &str) {
        dialogs::open_add(self, url, headers, filename);
        self.s().set_modal("add".into());
    }

    fn import_file(&mut self, p: String) {
        if let Ok(text) = crate::import_list(p) {
            dialogs::open_batch(self, &text);
        }
    }

    // bildirimler
    pub(crate) fn toast(&mut self, kind: &str, title: &str, body: &str, ttl: u64, acts: Vec<(String, Action)>) -> i32 {
        self.toast_n += 1;
        let id = self.toast_n;
        let item = ToastItem {
            id,
            kind: ss(kind),
            title: ss(title),
            body: ss(body),
            a1: acts.first().map(|a| ss(&a.0)).unwrap_or_default(),
            a2: acts.get(1).map(|a| ss(&a.0)).unwrap_or_default(),
        };
        let rec = ToastRec { item, acts: acts.into_iter().map(|a| Some(a.1)).collect(), timer: slint::Timer::default(), left: Duration::from_millis(ttl), started: Instant::now() };
        self.toasts.push(rec);
        while self.toasts.len() > 3 {
            let old = self.toasts.remove(0);
            self.finish(old, None);
        }
        if ttl > 0 {
            self.arm(id);
        }
        self.sync_toasts();
        id
    }

    fn arm(&mut self, id: i32) {
        if let Some(r) = self.toasts.iter_mut().find(|r| r.item.id == id) {
            r.started = Instant::now();
            r.timer.start(slint::TimerMode::SingleShot, r.left, move || {
                with(|c| c.toast_close(id));
            });
        }
    }

    fn toast_hold(&mut self, id: i32, on: bool) {
        let Some(r) = self.toasts.iter_mut().find(|r| r.item.id == id) else { return };
        if r.left.is_zero() {
            return;
        }
        if on {
            r.timer.stop();
            r.left = r.left.saturating_sub(r.started.elapsed()).max(Duration::from_millis(1200));
        } else {
            self.arm(id);
        }
    }

    fn toast_close(&mut self, id: i32) {
        if let Some(i) = self.toasts.iter().position(|r| r.item.id == id) {
            let r = self.toasts.remove(i);
            self.finish(r, None);
            self.sync_toasts();
        }
    }

    fn toast_act(&mut self, id: i32, i: i32) {
        let Some(p) = self.toasts.iter().position(|r| r.item.id == id) else { return };
        let r = self.toasts.remove(p);
        self.finish(r, if i >= 0 { Some(i as usize) } else { None });
        self.sync_toasts();
    }

    /// eylem seçilmediyse (kapatıldı ya da süresi doldu) varsa üçüncü "kapanınca" işi çalışır
    fn finish(&mut self, mut r: ToastRec, pick: Option<usize>) {
        r.timer.stop();
        match pick {
            Some(i) => {
                if let Some(f) = r.acts.get_mut(i).and_then(|a| a.take()) {
                    f(self);
                }
            }
            None => {
                let n = if r.item.a2.is_empty() { if r.item.a1.is_empty() { 0 } else { 1 } } else { 2 };
                if let Some(f) = r.acts.get_mut(n).and_then(|a| a.take()) {
                    f(self);
                }
            }
        }
    }

    fn sync_toasts(&mut self) {
        let v: Vec<ToastItem> = self.toasts.iter().map(|r| r.item.clone()).collect();
        self.s().set_toasts(model(v));
    }

    fn notice(&mut self, n: Value) {
        let s = |k: &str| n[k].as_str().unwrap_or("").to_string();
        let modal_open = !self.s().get_modal().is_empty();
        match n["type"].as_str().unwrap_or("") {
            "ext_old" => {
                self.toast("info", &t("Tarayıcı eklentisi eski"), &tf("Eklenti {have}, güncel {want}. Tarayıcının eklentiler sayfasında Trawl'ı yenile.", &[("have", s("have")), ("want", s("want"))]), 30000, vec![]);
            }
            "done" => {
                let id = s("id");
                if self.last_done.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                    if self.settings.sound {
                        chime();
                    }
                    self.just_done.insert(id.clone());
                    let i2 = id.clone();
                    self.after(1100, move |c| {
                        c.just_done.remove(&i2);
                        c.refresh();
                    });
                }
                self.last_done = Some(Instant::now());
                if !self.m.app.focused() {
                    self.toast("ok", &t("İndirme tamamlandı"), &s("name"), 5000, vec![(t("Aç"), Box::new(move |c: &mut Ctl| c.open_task(&id)))]);
                }
            }
            "error" => {
                let id = s("id");
                let name = s("name");
                let body = format!("{}{}", if name.is_empty() { String::new() } else { format!("{name}: ") }, t(&s("error")));
                let act: (String, Action) = if n["tools"].as_bool().unwrap_or(false) {
                    (t("Bileşenleri kur"), Box::new(|c: &mut Ctl| dialogs::open_settings(c, "bilesen")))
                } else {
                    (t("Göster"), Box::new(move |c: &mut Ctl| c.show_task(&id)))
                };
                self.toast("error", &t("İndirilemedi"), &body, 8000, vec![act]);
            }
            "extracted" => {
                let p = s("path");
                self.toast("ok", &t("Arşiv açıldı"), &s("name"), 6000, vec![(t("Klasörü aç"), Box::new(move |c: &mut Ctl| drop(crate::open_folder(&c.m, Some(p)))))]);
            }
            "refreshed" => {
                self.toast("ok", &t("Bağlantı yenilendi"), &tf("{name}: kaldığı yerden sürüyor", &[("name", s("name"))]), 5000, vec![]);
            }
            "clips" => {
                if modal_open {
                    return;
                }
                let urls: Vec<String> = n["urls"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                let mut hosts: Vec<String> = vec![];
                for u in &urls {
                    let h = fmt::host(u);
                    if !hosts.contains(&h) {
                        hosts.push(h);
                    }
                }
                hosts.truncate(3);
                self.toast(
                    "clip",
                    &tf("Panoda {n} bağlantı var", &[("n", urls.len().to_string())]),
                    &hosts.join(", "),
                    10000,
                    vec![(t("Seç ve indir"), Box::new(move |c: &mut Ctl| dialogs::open_clips(c, urls)))],
                );
            }
            "dup" => {
                let id = s("id");
                let fname = s("filename");
                let body = if fname.is_empty() { fmt::host(&s("url")) } else { fname.clone() };
                let n2 = n.clone();
                let again: Action = Box::new(move |c: &mut Ctl| {
                    let p: crate::AddIn = serde_json::from_value(json!({"kind": "http", "url": n2["url"], "name": n2["filename"], "headers": n2["headers"], "page": n2["page"]})).unwrap_or_default();
                    crate::add(&c.m, p);
                });
                let i2 = id.clone();
                let show: Action = Box::new(move |c: &mut Ctl| c.show_task(&i2));
                if n["done"].as_bool().unwrap_or(false) {
                    self.toast("warn", &t("Bu dosya zaten indirildi"), &body, 10000, vec![(t("Aç"), Box::new(move |c: &mut Ctl| c.open_task(&id))), (t("Yeniden indir"), again)]);
                } else if matches!(n["status"].as_str(), Some("paused") | Some("error")) {
                    self.toast("warn", &t("Bu indirme zaten listede"), &body, 10000, vec![(t("Sürdür"), Box::new(move |c: &mut Ctl| crate::resume(&c.m, id))), (t("Göster"), show)]);
                } else {
                    self.toast("ok", &t("Bu indirme zaten sürüyor"), &body, 5000, vec![(t("Göster"), show)]);
                }
            }
            "clip" => {
                if modal_open {
                    return;
                }
                let u = s("url");
                self.toast("clip", &t("Panoda bağlantı var"), &u.clone(), 8000, vec![(t("İndir"), Box::new(move |c: &mut Ctl| c.open_add(&u, Default::default(), "")))]);
            }
            "external" => {
                let headers: std::collections::BTreeMap<String, String> = serde_json::from_value(n["headers"].clone()).unwrap_or_default();
                // tarayıcı aynı indirmeyi iki kez yollarsa açık pencere zaten onu gösteriyor
                if self.s().get_modal() == "add" && self.w.global::<Add>().get_input().trim() == s("url").trim() {
                    return;
                }
                if modal_open {
                    // açık pencerenin üstüne yazıp kaybolmasın
                    let p: crate::AddIn = serde_json::from_value(json!({"kind": "http", "url": n["url"], "name": n["filename"], "headers": n["headers"], "start": false})).unwrap_or_default();
                    crate::add(&self.m, p);
                    let body = if s("filename").is_empty() { fmt::host(&s("url")) } else { s("filename") };
                    self.toast("ok", &t("Listeye duraklatılmış olarak eklendi"), &body, 5000, vec![]);
                } else {
                    self.open_add(&s("url"), headers, &s("filename"));
                }
            }
            "added" => {
                let id = s("id");
                self.show_task(&id);
            }
            "grab" => dialogs::open_grab(self, n["data"].clone()),
            "schedule" => {
                let start = n["start"].as_bool().unwrap_or(false);
                self.toast("info", &t(if start { "Zamanlayıcı indirmeleri başlattı" } else { "Zamanlayıcı indirmeleri duraklattı" }), "", 8000, vec![]);
            }
            "tools_installed" => {
                let names: Vec<String> = n["names"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                self.toast("ok", &t("Bileşenler kuruldu"), &tf("{names} hazır, video ve ses indirmeleri çalışır", &[("names", names.join(", "))]), 8000, vec![]);
                refresh_tools();
            }
            "tools_updated" => {
                self.toast("ok", &tf("yt-dlp {v} sürümüne güncellendi", &[("v", s("version"))]), "", 6000, vec![]);
                refresh_tools();
            }
            "bridge" => {
                self.toast("warn", &t("Eklenti köprüsü açılamadı"), &t(&s("error")), 20000, vec![]);
            }
            "after_all" => {
                let sd = s("action") == "shutdown";
                let acts: Vec<(String, Action)> = if sd { vec![(t("İptal et"), Box::new(|_: &mut Ctl| crate::cancel_shutdown()))] } else { vec![] };
                self.toast("warn", &t(if sd { "Bilgisayar 60 sn içinde kapanacak" } else { "Tüm indirmeler bitti" }), "", 60000, acts);
            }
            _ => {}
        }
    }

    fn after_tools(&mut self) {
        dialogs::tools_changed(self);
    }
}

fn bar_state(t: &TaskView) -> i32 {
    let act = active(t.status);
    match t.status {
        Status::Processing => 4,
        Status::Probing => 3,
        _ if act && t.size == 0 => 3,
        Status::Downloading => 1,
        Status::Error => 2,
        _ => 0,
    }
}

fn pending(ids: &[String], add: bool) {
    let mut s: Vec<String> = std::fs::read(pending_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    for i in ids {
        if add {
            if !s.contains(i) {
                s.push(i.clone());
            }
        } else {
            s.retain(|x| x != i);
        }
    }
    let _ = std::fs::write(pending_path(), serde_json::to_vec(&s).unwrap_or_default());
}

async fn fetch_thumb(u: &str) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let b = reqwest::Client::new().get(u).timeout(Duration::from_secs(15)).send().await.ok()?.bytes().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&b).ok()?.thumbnail(640, 640).to_rgba8();
        let (w, h) = img.dimensions();
        Some(slint::SharedPixelBuffer::clone_from_slice(img.as_raw(), w, h))
    })
    .await
    .ok()
    .flatten()
}

/// iki notalı kısa tık
fn chime() {
    std::thread::spawn(|| {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(0x40);
        }
        // shortcut: linux'ta sistem sesine yaslanıyor, canberra yoksa sessiz
        #[cfg(not(windows))]
        let _ = std::process::Command::new("canberra-gtk-play").args(["-i", "complete", "-d", "Trawl"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    });
}

#[cfg(windows)]
fn taskbar(w: &MainWindow, n: u32, pct: u64, unknown: bool) {
    dialogs::win_taskbar(w, n, pct, unknown);
}

#[cfg(not(windows))]
fn taskbar(_: &MainWindow, _: u32, _: u64, _: bool) {}

/// yalnızca debug: TRAWL_DEMO="key:Down;menu:1;open:add" adımlarını sırayla oynatıp her adımın görüntüsünü kaydeder
#[cfg(debug_assertions)]
fn demo() -> Option<slint::Timer> {
    use slint::platform::Key;
    let spec = std::env::var("TRAWL_DEMO").ok()?;
    let dir = std::path::PathBuf::from(std::env::var("TRAWL_DEMO_DIR").unwrap_or_else(|_| "/tmp".into()));
    let steps: Vec<String> = spec.split(';').map(String::from).collect();
    let n = std::cell::Cell::new(0usize);
    let tm = slint::Timer::default();
    tm.start(slint::TimerMode::Repeated, Duration::from_millis(1500), move || {
        let i = n.get();
        n.set(i + 1);
        // gerçek olaylar with dışında gönderilmeli, yoksa geri çağrılar iç içe ödünç yüzünden atlanır
        if let Some((a, v)) = steps.get(i).and_then(|s| s.split_once(':')) {
            let w = with(|c| c.w.as_weak());
            if let (Some(Some(w)), true) = (w.map(|w| w.upgrade()), a == "press" || a == "click") {
                use slint::platform::{PointerEventButton, WindowEvent};
                let win = w.window();
                if a == "press" {
                    let text: SharedString = match v {
                        "Down" => Key::DownArrow.into(),
                        "Esc" => Key::Escape.into(),
                        "Enter" => Key::Return.into(),
                        x => x.into(),
                    };
                    win.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                    win.dispatch_event(WindowEvent::KeyReleased { text });
                } else {
                    let (x, y) = v.split_once(',').unwrap_or(("0", "0"));
                    let position = slint::LogicalPosition::new(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                    win.dispatch_event(WindowEvent::PointerMoved { position });
                    win.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
                    win.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
                }
            }
        }
        with(|c| {
            if i > 0 {
                if let Ok(b) = c.w.window().take_snapshot() {
                    let _ = image::RgbaImage::from_raw(b.width(), b.height(), b.as_bytes().to_vec()).map(|im| im.save(dir.join(format!("step-{i}.png"))));
                }
            }
            let Some(s) = steps.get(i) else {
                c.quit();
                return;
            };
            let (a, v) = s.split_once(':').unwrap_or((s, ""));
            let k = |key: Key| SharedString::from(key).to_string();
            match a {
                "key" => {
                    let (ctrl, shift) = (v.contains("ctrl+"), v.contains("shift+"));
                    let name = v.rsplit('+').next().unwrap_or("");
                    let key = match name {
                        "Down" => k(Key::DownArrow),
                        "Up" => k(Key::UpArrow),
                        "Del" => k(Key::Delete),
                        "Esc" => k(Key::Escape),
                        "Enter" => k(Key::Return),
                        "Space" => " ".into(),
                        x => x.into(),
                    };
                    c.key(&key, ctrl, shift, false);
                }
                "menu" => {
                    if let Some(id) = c.shown.get(v.parse::<usize>().unwrap_or(0)).cloned() {
                        c.row_menu(&id, 700.0, 200.0);
                    }
                }
                "url" => c.open_add(v, Default::default(), ""),
                "act" => {
                    let (x, y) = v.split_once(':').unwrap_or((v, ""));
                    c.act(x, y);
                }
                "toast" => {
                    c.toast("ok", "İndirme tamamlandı", "örnek.zip", 5000, vec![("Aç".into(), Box::new(|_: &mut Ctl| {}))]);
                }
                "cfg" => dialogs::open_settings(c, v),
                "modal" => c.open_modal(v),
                "notice" => c.notice(serde_json::from_str(v).unwrap_or_default()),
                "count" => eprintln!("DEMO tasks={} paused={} modal={:?}", c.tasks.len(), c.tasks.values().filter(|t| t.status == Status::Paused).count(), c.s().get_modal()),
                "clips" => dialogs::open_clips(c, v.split(',').map(String::from).collect()),
                "close" => c.close_modal(),
                _ => {}
            }
        });
    });
    Some(tm)
}

/// açılıştan biraz sonra, sonra günde bir
async fn check_updates() {
    tokio::time::sleep(Duration::from_secs(20)).await;
    let mut told = String::new();
    loop {
        if let Some(r) = crate::update::check().await {
            if r.version != told {
                told = r.version.clone();
                match r.asset {
                    Some(url) => match crate::update::fetch(&url).await {
                        Ok(p) => later(move |c| {
                            c.update = Some(p);
                            c.toast("ok", &tf("Trawl {v} hazır", &[("v", r.version)]), &t("Kapatınca kendini günceller"), 15000, vec![(t("Şimdi yeniden başlat"), Box::new(|c: &mut Ctl| c.restart_update()))]);
                        }),
                        Err(e) => eprintln!("güncelleme inmedi: {e}"),
                    },
                    None => later(move |c| {
                        let page = r.page.clone();
                        c.toast("info", &tf("Trawl {v} çıktı", &[("v", r.version)]), "", 15000, vec![(t("İndir"), Box::new(move |_: &mut Ctl| drop(app::open_path(&page))))]);
                    }),
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    }
}

impl Ctl {
    fn restart_update(&mut self) {
        if let Some(p) = self.update.take() {
            if let Err(e) = crate::update::relaunch(&p) {
                self.toast("error", &t("Güncellenemedi"), &e, 8000, vec![]);
                return;
            }
        }
        // relaunch başladı, kurulumu çıkışta ikinci kez tetikleme
        self.quit();
    }
}
