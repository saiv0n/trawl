//! sayfa çekme. önce Safari'nin TLS ve HTTP/2 parmak iziyle (Cloudflare gibi korumalar düz istemciyi
//! bot sayıyor), engellenirse eski istemciyle, en son bağlantı önizleme botlarının kimliğiyle
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

/// AWS WAF 202 ve 405 ile, ötekiler 401/403/429 ile geri çeviriyor
const REFUSED: [u16; 5] = [202, 401, 403, 405, 429];
/// 200 dönen engel sayfaları: Anubis, Akamai, Cloudflare
const MARKS: [&str; 3] = ["id=\"anubis_version\"", "id=\"sec-if-cpt-container\"", "window._cf_chl_opt"];
/// Slack ve iMessage önizlemeleri, çoğu site bunlara sayfayı veriyor
const AGENTS: [&str; 2] = [
    "Slackbot-LinkExpanding 1.0 (+https://api.slack.com/robots)",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_11_1) AppleWebKit/601.2.4 (KHTML, like Gecko) Version/9.0.1 Safari/601.2.4 facebookexternalhit/1.1 Facebot Twitterbot/1.0",
];
const MAX: u64 = 16 << 20;

struct Page {
    url: String,
    ctype: String,
    code: u16,
    body: String,
}

impl Page {
    fn blocked(&self) -> bool {
        REFUSED.contains(&self.code) || MARKS.iter().any(|m| self.body.contains(m))
    }
}

fn wclient(emulate: bool) -> wreq::Client {
    static C: OnceLock<parking_lot::Mutex<Vec<(String, bool, wreq::Client)>>> = OnceLock::new();
    let p = crate::util::proxy();
    let mut g = C.get_or_init(Default::default).lock();
    if let Some(c) = g.iter().find(|(k, e, _)| *k == p && *e == emulate) {
        return c.2.clone();
    }
    let mut b = wreq::Client::builder().cookie_store(true).connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(25));
    if emulate {
        b = b.emulation(wreq_util::Emulation::Safari26);
    }
    if !p.is_empty() {
        if let Ok(x) = wreq::Proxy::all(&p) {
            b = b.proxy(x);
        }
    }
    let c = b.build().expect("http istemcisi");
    g.retain(|(k, _, _)| *k == p);
    g.push((p, emulate, c.clone()));
    c
}

/// ua None: Safari taklidi, Some: o kimlikle düz istek
async fn wget(url: &str, h: &BTreeMap<String, String>, ua: Option<&str>) -> Result<Page> {
    let mut rb = wclient(ua.is_none()).get(url).header("Accept-Language", "tr-TR,tr;q=0.9,en;q=0.8");
    if let Some(ua) = ua {
        rb = rb.header("User-Agent", ua).header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8");
    }
    for (k, v) in h {
        // taklitte kimlik Safari'nin kendisi kalmalı, yoksa parmak iziyle çelişiyor
        if !crate::util::hop_header(k) && !k.eq_ignore_ascii_case("user-agent") {
            rb = rb.header(k.as_str(), v.as_str());
        }
    }
    let r = rb.send().await?;
    let code = r.status().as_u16();
    let url = r.uri().to_string();
    let ctype = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !html(&ctype) || r.content_length().unwrap_or(0) > MAX {
        return Ok(Page { url, ctype, code, body: String::new() });
    }
    Ok(Page { url, ctype, code, body: r.text().await? })
}

async fn rget(url: &str, h: &BTreeMap<String, String>) -> Result<Page> {
    let rb = crate::http::hdrs(crate::util::client().get(url), h)
        .timeout(Duration::from_secs(25))
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .header("Accept-Language", "tr-TR,tr;q=0.9,en;q=0.8");
    let r = rb.send().await?;
    let code = r.status().as_u16();
    let url = r.url().to_string();
    let ctype = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    if !html(&ctype) || r.content_length().unwrap_or(0) > MAX {
        return Ok(Page { url, ctype, code, body: String::new() });
    }
    Ok(Page { url, ctype, code, body: r.text().await? })
}

/// yerelde FlareSolverr uyumlu çözücü (germondai/trawl, FlareSolverr, Byparr) açıksa son çare, gerçek tarayıcıyla açıyor
// shortcut: adres sabit 127.0.0.1:8191, başka makinedeki çözücü istenirse ayarlara taşınır
async fn solver(url: &str) -> Result<Page> {
    let r: serde_json::Value = reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(1))
        .timeout(Duration::from_secs(90))
        .build()?
        .post("http://127.0.0.1:8191/v1")
        .json(&serde_json::json!({"cmd": "request.get", "url": url, "maxTimeout": 60000}))
        .send()
        .await?
        .json()
        .await?;
    let s = &r["solution"];
    if r["status"] != "ok" {
        bail!("çözücü: {}", r["message"]);
    }
    Ok(Page {
        url: s["url"].as_str().unwrap_or(url).into(),
        ctype: "text/html".into(),
        code: s["status"].as_u64().unwrap_or(200) as u16,
        body: s["response"].as_str().unwrap_or("").into(),
    })
}

fn html(ct: &str) -> bool {
    ct.is_empty() || ct.contains("html") || ct.contains("xml") || ct.contains("text")
}

/// (son adres, gövde). html olmayan yanıt NOTHTML:<tür> hatası
// shortcut: sayfanın kendi JS bot sınamasını çalıştırmıyor (sharp-search bunu Deno ile yapıyor), taklit yetmeyen sitede tarayıcı + eklenti kalıyor
pub async fn page(url: &str, h: &BTreeMap<String, String>) -> Result<(String, String)> {
    let mut best: Option<Page> = None;
    let mut last_err = None;
    for step in 0..3 + AGENTS.len() {
        let got = match step {
            0 => wget(url, h, None).await,
            // tarayıcıdan gelen çerez kendi kimliğiyle geçerli
            1 => rget(url, h).await,
            n if n < 2 + AGENTS.len() => wget(url, &BTreeMap::new(), Some(AGENTS[n - 2])).await,
            _ => solver(url).await,
        };
        let p = match got {
            Ok(p) => p,
            Err(e) => {
                last_err = Some(e);
                continue;
            }
        };
        if !html(&p.ctype) || p.body.is_empty() && p.code < 400 {
            bail!("NOTHTML:{}", p.ctype);
        }
        if !p.blocked() && p.code < 400 {
            return Ok((p.url, p.body));
        }
        if best.as_ref().is_none_or(|b| p.body.len() > b.body.len()) {
            best = Some(p);
        }
    }
    match best {
        Some(p) => bail!("Site sayfayı açmamıza izin vermedi ({}). Sayfayı tarayıcıda açıp eklentiyle indirmeyi deneyin", p.code),
        None => Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Sayfa açılamadı"))),
    }
}

#[cfg(test)]
mod tests {
    /// düz istemciye "Just a moment" dönen sayfa, ağ ister
    #[tokio::test]
    #[ignore]
    async fn cloudflare_page() {
        let (_, b) = super::page("https://fuckingfast.co/6fp96dor75f1", &Default::default()).await.unwrap();
        assert!(!b.contains("Just a moment") && b.contains("fuckingfast"), "{}", &b[..b.len().min(300)]);
    }

    /// cozucu servisi açıkken
    #[tokio::test]
    #[ignore]
    async fn solver() {
        let p = super::solver("https://nopecha.com/demo/cloudflare").await.unwrap();
        assert!(p.body.contains("NopeCHA"), "{}", p.code);
    }
}
