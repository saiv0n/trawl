// arayüz slint'ten derleniyor; ingilizce çeviri lang/en.json'dan .po olarak üretiliyor
use std::collections::BTreeMap;
use std::fmt::Write;

fn main() {
    println!("cargo:rerun-if-changed=lang/en.json");
    let en: BTreeMap<String, String> = serde_json::from_str(&std::fs::read_to_string("lang/en.json").unwrap()).unwrap();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("tr");
    let dir = out.join("en").join("LC_MESSAGES");
    std::fs::create_dir_all(&dir).unwrap();
    let mut po = String::from("msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\n");
    for (k, v) in &en {
        let (ctx, k) = split_ctx(k);
        if let Some(c) = ctx {
            writeln!(po, "msgctxt {}", q(c)).unwrap();
        }
        writeln!(po, "msgid {}\nmsgstr {}\n", q(&indexed(k, k)), q(&indexed(k, v))).unwrap();
    }
    std::fs::write(dir.join("trawl.po"), po).unwrap();

    let cfg = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations(out)
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/main.slint", cfg).unwrap();

    #[cfg(windows)]
    embed_resource::compile("icons/trawl.rc", embed_resource::NONE).manifest_optional().unwrap();
}

/// "bağlam|metin" biçimi
fn split_ctx(k: &str) -> (Option<&str>, &str) {
    match k.split_once('|') {
        Some((c, t)) if !c.is_empty() && c.chars().all(|x| x.is_lowercase()) => (Some(c), t),
        _ => (None, k),
    }
}

/// {ad} yer tutucuları anahtardaki sıraya göre {0}, {1} olur; slint @tr adlı yer tutucu bilmiyor
fn indexed(key: &str, s: &str) -> String {
    let names: Vec<&str> = key.split('{').skip(1).filter_map(|p| p.split_once('}').map(|x| x.0)).collect();
    let mut s = s.to_string();
    for (i, n) in names.iter().enumerate() {
        s = s.replace(&format!("{{{n}}}"), &format!("{{{i}}}"));
    }
    s
}

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}
