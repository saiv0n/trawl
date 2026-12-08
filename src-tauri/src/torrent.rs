//! magnet ve .torrent, librqbit ile. biten torrent paylaşmaya devam etmiyor, gelen bağlantı da dinlenmiyor
use crate::manager::{Manager, STOPPED};
use crate::model::{Status, Task};
use anyhow::{anyhow, bail, Result};
use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::{AddTorrent, AddTorrentOptions, Session, SessionOptions};
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::OnceCell;

pub fn is_torrent(u: &str) -> bool {
    u.starts_with("magnet:?") || crate::util::url_ext(u) == "torrent" || local(u).is_some()
}

/// dosya yöneticisi .torrent'i file:// adresiyle veriyor
fn local(u: &str) -> Option<std::path::PathBuf> {
    let p = if u.starts_with("file://") { url::Url::parse(u).ok()?.to_file_path().ok()? } else { Path::new(u).to_path_buf() };
    (p.extension().is_some_and(|e| e.eq_ignore_ascii_case("torrent")) && p.is_file()).then_some(p)
}

fn magnet_param(u: &str, key: &str) -> Option<String> {
    let q = u.strip_prefix("magnet:?")?;
    q.split('&').find_map(|kv| kv.strip_prefix(key).and_then(|v| v.strip_prefix('='))).map(|v| percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().trim().to_string())
}

/// magnet'teki dn, yoksa dosya adı
pub fn name_of(u: &str) -> String {
    magnet_param(u, "dn").unwrap_or_else(|| if u.starts_with("magnet:") { String::new() } else { crate::util::name_from_url(u).trim_end_matches(".torrent").to_string() })
}

pub fn size_of(u: &str) -> u64 {
    magnet_param(u, "xl").and_then(|x| x.parse().ok()).unwrap_or(0)
}

async fn session() -> Result<Arc<Session>> {
    static S: OnceCell<Arc<Session>> = OnceCell::const_new();
    S.get_or_try_init(|| async {
        let dir = crate::util::data_dir().join("torrent");
        std::fs::create_dir_all(&dir)?;
        Session::new_with_opts(dir, SessionOptions { listen: None, ..Default::default() }).await
    })
    .await
    .cloned()
}

pub async fn run(t: Arc<Task>, m: Arc<Manager>) -> Result<()> {
    let (url, folder, own) = {
        let mut d = t.d.lock();
        // üst veri gelene kadar boyut belli değil, yoklama gibi göster
        d.status = Status::Probing;
        d.stage = "Eşler aranıyor".into();
        (d.url.clone(), d.folder.clone(), d.speed_limit)
    };
    std::fs::create_dir_all(&folder)?;
    let s = session().await?;
    let add = match local(&url) {
        Some(p) => AddTorrent::from_local_filename(&p.to_string_lossy())?,
        None => AddTorrent::from_url(url.clone()),
    };
    // shortcut: hız sınırı torrent başlarken alınıyor, sonradan değişirse duraklat-sürdür gerekiyor
    let global = m.limiter.rate.load(Ordering::Relaxed);
    let lim = match (global, own * 1024) {
        (0, o) => o,
        (g, 0) => g,
        (g, o) => g.min(o),
    };
    let opts = AddTorrentOptions {
        // yarım kalan dosyanın parçaları denetlenip kaldığı yerden sürüyor
        overwrite: true,
        output_folder: Some(folder.clone()),
        ratelimits: LimitsConfig { download_bps: NonZeroU32::new(lim.min(u32::MAX as u64) as u32), upload_bps: None },
        ..Default::default()
    };
    let tok = t.token();
    let h = tokio::select! {
        r = s.add_torrent(add, Some(opts)) => r?.into_handle().ok_or_else(|| anyhow!("Torrent eklenemedi"))?,
        _ = tok.cancelled() => bail!(STOPPED),
    };
    let id = h.id();
    let res = loop {
        tokio::select! {
            _ = tok.cancelled() => break Err(anyhow!(STOPPED)),
            _ = tokio::time::sleep(Duration::from_millis(700)) => {}
        }
        let st = h.stats();
        if let Some(e) = st.error {
            break Err(anyhow!("Torrent hatası: {e}"));
        }
        {
            let mut d = t.d.lock();
            if let Some(n) = h.name() {
                if d.name != n {
                    d.path = Path::new(&folder).join(&n).to_string_lossy().into();
                    d.name = n;
                }
            }
            if st.total_bytes > 0 {
                d.size = st.total_bytes;
                d.stage.clear();
                d.status = Status::Downloading;
            }
        }
        t.set_done(st.progress_bytes);
        if st.finished {
            break Ok(());
        }
    };
    // bitince de durunca da oturumdan çıkar, dosyalar kalır
    let _ = s.delete(TorrentIdOrHash::Id(id), false).await;
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet() {
        let u = "magnet:?xt=urn:btih:abc&dn=Debian+13.2+netinst&xl=754974720&tr=udp%3A%2F%2Ft.test";
        assert!(is_torrent(u));
        assert_eq!(name_of(u), "Debian 13.2 netinst");
        assert_eq!(size_of(u), 754974720);
        assert!(is_torrent("https://cdimage.debian.org/x/debian-13.2.0-amd64-netinst.iso.torrent"));
        assert!(!is_torrent("https://example.com/a.iso"));
        assert_eq!(name_of("https://x.test/ubuntu.iso.torrent"), "ubuntu.iso");
        let f = std::env::temp_dir().join(format!("trawl-t-{}.torrent", std::process::id()));
        std::fs::write(&f, b"d4:infode").unwrap();
        assert!(is_torrent(url::Url::from_file_path(&f).unwrap().as_str()));
        std::fs::remove_file(f).unwrap();
    }
}
