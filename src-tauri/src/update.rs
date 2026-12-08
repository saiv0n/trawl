//! github'daki son sürüme bakıp kendini günceller
use serde_json::Value;
use std::path::PathBuf;

const API: &str = "https://api.github.com/repos/saiv0n/trawl/releases/latest";

pub struct Release {
    pub version: String,
    pub page: String,
    /// bu kurulum kendini değiştirebiliyorsa indirilecek dosya
    pub asset: Option<String>,
}

fn parse(v: &str) -> Vec<u32> {
    v.trim_start_matches('v').split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

pub fn newer(remote: &str, local: &str) -> bool {
    parse(remote) > parse(local)
}

fn pick(assets: &[Value]) -> Option<String> {
    let want = if cfg!(windows) {
        "-setup.exe"
    } else if std::env::var_os("APPIMAGE").is_some() {
        ".AppImage"
    } else {
        // deb ve rpm sistem dizininde, kökü olmadan değiştirilemez
        return None;
    };
    assets.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(want))).and_then(|a| a["browser_download_url"].as_str().map(String::from))
}

pub async fn check() -> Option<Release> {
    let r: Value = crate::util::client().get(API).header("Accept", "application/vnd.github+json").send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    let tag = r["tag_name"].as_str()?;
    if !newer(tag, env!("CARGO_PKG_VERSION")) {
        return None;
    }
    Some(Release {
        version: tag.trim_start_matches('v').to_string(),
        page: r["html_url"].as_str().unwrap_or("").to_string(),
        asset: pick(r["assets"].as_array().map(|a| a.as_slice()).unwrap_or(&[])),
    })
}

// shortcut: imza yok, yalnızca github https'ine güveniliyor; cargo-packager imzalama anahtarı CI'ya eklenince doğrulanmalı
/// dosyayı indirip yerine koyar; windows'ta kurucunun yolunu, appimage'da yeni dosyanın yolunu döner
pub async fn fetch(url: &str) -> Result<PathBuf, String> {
    let bytes = crate::util::client().get(url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
    if cfg!(windows) {
        let p = std::env::temp_dir().join("trawl-setup.exe");
        std::fs::write(&p, &bytes).map_err(|e| e.to_string())?;
        return Ok(p);
    }
    let dst = PathBuf::from(std::env::var_os("APPIMAGE").ok_or("AppImage değil")?);
    let tmp = dst.with_extension("new");
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    // çalışan dosyanın üstüne rename linux'ta güvenli, açık kopya eskisi olarak kalır
    std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())?;
    Ok(dst)
}

/// çıkarken: windows'ta kurucu sessizce çalışır, appimage zaten yerine kondu
pub fn install_quiet(p: &std::path::Path) {
    if cfg!(windows) {
        let _ = std::process::Command::new(p).arg("/S").spawn();
    }
}

/// yeni sürümü başlatır; çağıran sonra çıkmalı
pub fn relaunch(p: &PathBuf) -> Result<(), String> {
    let mut c = if cfg!(windows) {
        // sessiz kurulum bitince yeni sürüm açılsın
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", &format!("\"{}\" /S && start \"\" \"{}\"", p.display(), exe.display())]);
        c
    } else {
        std::process::Command::new(p)
    };
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() {
        assert!(super::newer("v1.0.1", "1.0.0"));
        assert!(super::newer("1.10.0", "1.9.9"));
        assert!(!super::newer("v1.0.0", "1.0.0"));
        assert!(!super::newer("v0.9.0", "1.0.0"));
    }
}
