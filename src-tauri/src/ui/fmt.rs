//! eski fmt.ts ve i18n'in karşılığı
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static EN: AtomicBool = AtomicBool::new(false);

pub fn set_en(v: bool) {
    EN.store(v, Ordering::Relaxed);
}
pub fn en() -> bool {
    EN.load(Ordering::Relaxed)
}

fn table() -> &'static HashMap<String, String> {
    static T: OnceLock<HashMap<String, String>> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("../../lang/en.json")).unwrap_or_default())
}

/// türkçe metin anahtar; "bağlam|metin" biçiminde bağlam türkçede atılır
pub fn t(k: &str) -> String {
    if en() {
        if let Some(v) = table().get(k) {
            return v.clone();
        }
    }
    match k.split_once('|') {
        Some((c, rest)) if !c.is_empty() && c.chars().all(|ch| ch.is_lowercase()) => rest.to_string(),
        _ => k.to_string(),
    }
}

pub fn tf(k: &str, vars: &[(&str, String)]) -> String {
    let mut s = t(k);
    for (n, v) in vars {
        s = s.replace(&format!("{{{n}}}"), v);
    }
    s
}

fn num(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let (int, frac) = s.split_once('.').map(|(a, b)| (a.to_string(), Some(b.to_string()))).unwrap_or((s.clone(), None));
    let (sep, dot) = if en() { (",", ".") } else { (".", ",") };
    let neg = int.starts_with('-');
    let digits = int.trim_start_matches('-');
    let mut g = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            g.push_str(sep);
        }
        g.push(c);
    }
    let mut out = if neg { format!("-{g}") } else { g };
    if let Some(f) = frac {
        out.push_str(dot);
        out.push_str(&f);
    }
    out
}

const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

/// B ve KB tam sayı, MB ve üstü tek ondalık
pub fn bytes_parts(n: f64) -> (String, String) {
    if n.is_nan() || n <= 0.0 {
        return ("0".into(), "B".into());
    }
    let (mut n, mut i) = (n, 0);
    while n >= 1024.0 && i < U.len() - 1 {
        n /= 1024.0;
        i += 1;
    }
    (num(n, if i < 2 { 0 } else { 1 }), U[i].into())
}

pub fn bytes(n: f64) -> String {
    let (a, b) = bytes_parts(n);
    format!("{a} {b}")
}

pub fn speed(n: f64) -> String {
    if n > 0.0 {
        tf("{v}/sn", &[("v", bytes(n))])
    } else {
        String::new()
    }
}

/// -1 hesaplanıyor, -2 bekleniyor
pub fn eta(s: f64) -> String {
    if s == -2.0 {
        return t("Bekleniyor");
    }
    if s < 0.0 || !s.is_finite() {
        return String::new();
    }
    if s < 10.0 {
        return t("Birkaç saniye");
    }
    if s < 60.0 {
        return tf("{n} sn", &[("n", ((s / 5.0).round() * 5.0).max(10.0).to_string())]);
    }
    if s < 3600.0 {
        return tf("{n} dk", &[("n", (s / 60.0).ceil().to_string())]);
    }
    let h = (s / 3600.0).floor() as i64;
    let m = ((s % 3600.0) / 60.0).ceil() as i64;
    if h >= 48 {
        return tf("{n} gün", &[("n", ((h as f64) / 24.0).round().to_string())]);
    }
    if m == 60 {
        tf("{h} sa", &[("h", (h + 1).to_string())])
    } else if m > 0 {
        tf("{h} sa {m} dk", &[("h", h.to_string()), ("m", m.to_string())])
    } else {
        tf("{h} sa", &[("h", h.to_string())])
    }
}

const MONTHS: [&str; 12] = ["Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"];
const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn local(ts: i64) -> chrono::DateTime<chrono::Local> {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(ts, 0).single().unwrap_or_default()
}

pub fn ago(ts: i64) -> String {
    use chrono::{Datelike, Timelike};
    if ts == 0 {
        return String::new();
    }
    let now = chrono::Local::now();
    let d = now.timestamp() - ts;
    if d < 60 {
        return t("Az önce");
    }
    if d < 3600 {
        return tf("{n} dk önce", &[("n", (d / 60).to_string())]);
    }
    if d < 86400 {
        return tf("{n} sa önce", &[("n", (d / 3600).to_string())]);
    }
    let dt = local(ts);
    if d < 86400 * 2 {
        return tf("Dün {time}", &[("time", format!("{:02}:{:02}", dt.hour(), dt.minute()))]);
    }
    let other = dt.year() != now.year();
    let m = dt.month0() as usize;
    let y = if other { format!(" {}", dt.year()) } else { String::new() };
    if en() {
        format!("{} {}{}", MONTHS_EN[m], dt.day(), if other { format!(", {}", dt.year()) } else { String::new() })
    } else {
        format!("{} {}{}", dt.day(), MONTHS[m], y)
    }
}

pub fn abs_time(ts: i64) -> String {
    use chrono::{Datelike, Timelike};
    if ts == 0 {
        return String::new();
    }
    let dt = local(ts);
    let m = dt.month0() as usize;
    if en() {
        format!("{} {}, {} {:02}:{:02}", MONTHS_EN[m], dt.day(), dt.year(), dt.hour(), dt.minute())
    } else {
        format!("{} {} {} {:02}:{:02}", dt.day(), MONTHS[m], dt.year(), dt.hour(), dt.minute())
    }
}

pub fn dur(s: f64) -> String {
    if s.is_nan() || s <= 0.0 {
        return String::new();
    }
    let s = s.round() as i64;
    let (h, m, x) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{x:02}")
    } else {
        format!("{m}:{x:02}")
    }
}

pub fn host(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

pub fn qlabel(h: u32) -> &'static str {
    match h {
        4320.. => "8K",
        2160.. => "4K",
        1440.. => "2K",
        1080.. => "Full HD",
        720.. => "HD",
        _ => "SD",
    }
}

pub fn pct(v: f64) -> String {
    tf("%{n}", &[("n", num(v, 0))])
}

pub fn pct1(v: f64) -> String {
    let r = (v * 10.0).floor() / 10.0;
    tf("%{n}", &[("n", if r.fract() == 0.0 { num(r, 0) } else { num(r, 1) })])
}

/// "dosya[001-100].jpg" aralığını ve yapışık adresleri açar
pub fn expand_batch(s: &str, max: usize) -> Vec<String> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(?i)\[(\d+)-(\d+)\]|\[([a-z])-([a-z])\]").unwrap());
    let mut parts = vec![];
    for w in s.split_whitespace() {
        // magnet'in içindeki izleyici adresleri ayrı bağlantı sayılmasın
        if w.starts_with("magnet:?") {
            parts.push(w);
            continue;
        }
        let lw = w.to_ascii_lowercase();
        let mut idx: Vec<usize> = lw.match_indices("http://").chain(lw.match_indices("https://")).map(|(i, _)| i).collect();
        idx.sort();
        for (k, &i) in idx.iter().enumerate() {
            let end = idx.get(k + 1).copied().unwrap_or(w.len());
            parts.push(&w[i..end]);
        }
    }
    let mut out = vec![];
    for u in parts {
        let Some(c) = re.captures(u) else {
            out.push(u.to_string());
            if out.len() >= max {
                return out;
            }
            continue;
        };
        let m = c.get(0).unwrap();
        let (pre, post) = (&u[..m.start()], &u[m.end()..]);
        let numeric = c.get(1).is_some();
        let (a, b, pad) = if numeric {
            let a = &c[1];
            let pad = if a.len() > 1 && a.starts_with('0') { a.len() } else { 0 };
            (a.parse::<i64>().unwrap_or(0), c[2].parse::<i64>().unwrap_or(0), pad)
        } else {
            (c[3].chars().next().unwrap() as i64, c[4].chars().next().unwrap() as i64, 0)
        };
        let step = if a <= b { 1 } else { -1 };
        let mut i = a;
        loop {
            if out.len() >= max {
                return out;
            }
            let mid = if numeric { format!("{i:0pad$}") } else { char::from_u32(i as u32).map(String::from).unwrap_or_default() };
            out.push(format!("{pre}{mid}{post}"));
            if i == b {
                break;
            }
            i += step;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        set_en(false);
        assert_eq!(bytes(0.0), "0 B");
        assert_eq!(bytes(1536.0), "2 KB");
        assert_eq!(bytes(1.5 * 1048576.0), "1,5 MB");
        assert_eq!(eta(5.0), "Birkaç saniye");
        assert_eq!(eta(-2.0), "Bekleniyor");
        assert_eq!(eta(3600.0 * 2.0 + 60.0), "2 sa 1 dk");
        assert_eq!(dur(65.0), "1:05");
        assert_eq!(t("eylem|Diğer"), "Diğer");
        assert_eq!(host("https://www.ornek.com/a"), "ornek.com");
    }

    #[test]
    fn batch() {
        let v = expand_batch("https://a.com/f[08-10].jpg https://b.com/x", 100);
        assert_eq!(v, ["https://a.com/f08.jpg", "https://a.com/f09.jpg", "https://a.com/f10.jpg", "https://b.com/x"]);
        assert_eq!(expand_batch("https://a.com/1https://b.com/2", 10), ["https://a.com/1", "https://b.com/2"]);
        assert_eq!(expand_batch("https://a.com/[a-c]", 2).len(), 2);
    }
}
