//! dosya barındırma sitelerinin sayfa linkinden gerçek dosya linkine.
//! linkler kısa ömürlü, her başlatmada yeniden çözülüyor.
use anyhow::{bail, Result};
use url::Url;

/// tanınan sayfa linki mi, dosyanın kendisi değil
pub fn is_page(u: &str) -> bool {
    kind(u).is_some()
}

#[derive(PartialEq, Debug)]
enum H {
    FuckingFast(String),
    Pixeldrain(String),
    /// captcha istiyor, ancak tarayıcıda iner
    Datanodes,
}

fn kind(u: &str) -> Option<H> {
    let x = Url::parse(u).ok()?;
    let host = x.host_str()?.trim_start_matches("www.").to_lowercase();
    let seg: Vec<&str> = x.path_segments()?.filter(|s| !s.is_empty()).collect();
    match (host.as_str(), seg.as_slice()) {
        ("fuckingfast.co", [id]) if id.len() >= 8 && id.chars().all(|c| c.is_ascii_alphanumeric()) => Some(H::FuckingFast(id.to_string())),
        ("pixeldrain.com", ["u", id]) => Some(H::Pixeldrain(id.to_string())),
        ("datanodes.to", [_id, ..]) if seg[0] != "download" => Some(H::Datanodes),
        _ => None,
    }
}

/// tarayıcı istemeden çözülebilen
pub fn resolvable(u: &str) -> bool {
    matches!(kind(u), Some(H::FuckingFast(_)) | Some(H::Pixeldrain(_)))
}

/// link adından dosya adı: fuckingfast'ta #ad, datanodes'ta yolun sonu
pub fn name_of(u: &str) -> String {
    let Ok(x) = Url::parse(u) else { return String::new() };
    let raw = match kind(u) {
        Some(H::FuckingFast(_)) => x.fragment().unwrap_or("").to_string(),
        Some(H::Datanodes) => x.path_segments().and_then(|mut s| s.nth(1)).unwrap_or("").to_string(),
        _ => String::new(),
    };
    percent_encoding::percent_decode_str(&raw).decode_utf8_lossy().trim().to_string()
}

pub async fn resolve(u: &str) -> Result<String> {
    match kind(u) {
        Some(H::FuckingFast(id)) => {
            let page = format!("https://fuckingfast.co/{id}");
            // indirme düğmesi htmx ile bu adrese POST atıyor, gerçek link hx-redirect başlığında
            let r = crate::util::client()
                .post(format!("https://fuckingfast.co/f/{id}/go"))
                .header("HX-Request", "true")
                .header("HX-Current-URL", &page)
                .header("Referer", &page)
                .header("Origin", "https://fuckingfast.co")
                .send()
                .await?;
            if r.status() == reqwest::StatusCode::NOT_FOUND {
                bail!("Dosya fuckingfast'ta silinmiş");
            }
            match r.headers().get("hx-redirect").and_then(|v| v.to_str().ok()) {
                Some(l) if l.starts_with("https://") => Ok(l.to_string()),
                _ => bail!("fuckingfast indirme linki vermedi ({})", r.status()),
            }
        }
        Some(H::Pixeldrain(id)) => Ok(format!("https://pixeldrain.com/api/file/{id}?download")),
        Some(H::Datanodes) => bail!("datanodes captcha istiyor. Linki tarayıcıda açın, eklenti indirmeyi Trawl'a devreder; ya da aynı dosyanın fuckingfast linkini kullanın."),
        None => Ok(u.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognize() {
        let ff = "https://fuckingfast.co/6fp96dor75f1#Attack_on_Titan_3_--_fitgirl-repacks.site_--_.part01.rar";
        assert_eq!(kind(ff), Some(H::FuckingFast("6fp96dor75f1".into())));
        assert_eq!(name_of(ff), "Attack_on_Titan_3_--_fitgirl-repacks.site_--_.part01.rar");
        let dn = "https://datanodes.to/6kq3vkcok5e7/The_Outer_Worlds_2_--_fitgirl-repacks.site_--_.part01.rar";
        assert!(is_page(dn) && !resolvable(dn));
        assert_eq!(name_of(dn), "The_Outer_Worlds_2_--_fitgirl-repacks.site_--_.part01.rar");
        assert!(resolvable("https://pixeldrain.com/u/abc123"));
        for u in ["https://fuckingfast.co/help", "https://fuckingfast.co/", "https://datanodes.to/download", "https://dl.fuckingfast.co/dl/xyz", "https://example.com/a.rar"] {
            assert!(!is_page(u), "{u}");
        }
    }

    /// gerçek site, ağ ister
    #[tokio::test]
    #[ignore]
    async fn fuckingfast_live() {
        let l = resolve("https://fuckingfast.co/6fp96dor75f1#x.part01.rar").await.unwrap();
        assert!(l.starts_with("https://dl.fuckingfast.co/"), "{l}");
        let p = crate::http::probe(&l, &Default::default()).await.unwrap();
        assert!(p.size > 1 << 30 && p.resumable, "{p:?}");
    }
}
