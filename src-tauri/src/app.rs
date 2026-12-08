//! arka ucun arayüze giden tek kapısı. eskiden tauri'nin AppHandle'ı vardı
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

// tick saniyede bir geliyor, kutulamaya değmez
#[allow(clippy::large_enum_variant)]
pub enum Ev {
    Tick(crate::manager::Snapshot),
    Notice(Value),
    Settings(crate::model::Settings),
    Tools(Value),
    Scrape(usize, usize),
    Show,
    Exit,
    /// görev çubuğu: (etkin sayısı, yüzde, boyut bilinmiyor mu)
    Taskbar(u32, u64, bool),
}

type Sink = Box<dyn Fn(Ev) + Send + Sync>;

#[derive(Clone, Default)]
pub struct App(Arc<Inner>);

#[derive(Default)]
struct Inner {
    sink: Mutex<Option<Sink>>,
    focused: AtomicBool,
}

impl App {
    pub fn set_sink(&self, f: impl Fn(Ev) + Send + Sync + 'static) {
        *self.0.sink.lock() = Some(Box::new(f));
    }
    pub fn send(&self, ev: Ev) {
        if let Some(f) = &*self.0.sink.lock() {
            f(ev);
        }
    }
    pub fn set_focused(&self, v: bool) {
        self.0.focused.store(v, Ordering::Relaxed);
    }
    /// pencere görünür ve odakta mı, bildirim gerekmesin diye
    pub fn focused(&self) -> bool {
        self.0.focused.load(Ordering::Relaxed)
    }
}

pub fn rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("trawl").build().expect("tokio"))
}

pub fn spawn<F: std::future::Future<Output = ()> + Send + 'static>(f: F) {
    rt().spawn(f);
}

pub fn open_path(p: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    open::that_detached(p).map_err(|e| e.to_string())
}

pub fn notify(title: &str, body: &str) {
    let (t, b) = (title.to_string(), body.to_string());
    // dbus ve winrt çağrıları bekletebiliyor, arayüzü tutmasın
    std::thread::spawn(move || {
        let mut n = notify_rust::Notification::new();
        n.summary(&t).body(&b).appname("Trawl");
        #[cfg(windows)]
        n.app_id(crate::APP_ID);
        let _ = n.show();
    });
}
