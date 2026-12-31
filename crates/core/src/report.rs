//! One page that says what is using the disk, to keep, print or send to whoever is helping you.
//! It is a plain file with no scripts and nothing loaded from the internet.

use crate::advice::Advice;
use crate::ai::Overview;
use crate::env::now;
use crate::finder::FileRow;
use crate::guard::plain;
use crate::remove::Disk;
use crate::rules::{Found, Safety};
use crate::{Env, Result};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Parts<'a> {
    pub disks: &'a [Disk],
    pub found: &'a [Found],
    pub ai: &'a Overview,
    pub advice: &'a [Advice],
    pub large: &'a [FileRow],
}

const STYLE: &str = "\
:root{color-scheme:light dark;--ink:light-dark(#0f1524,#e9ecf5);--dim:light-dark(#566076,#9ba5bb);--line:light-dark(#dfe3eb,#262e46);--bg:light-dark(#fff,#0a0d18)}\
body{margin:0 auto;max-width:960px;padding:40px 24px;background:var(--bg);color:var(--ink);font:15px/1.5 system-ui,sans-serif}\
h1{font-size:28px;margin:0}h2{font-size:18px;margin:36px 0 8px}p{margin:6px 0;max-width:75ch}.dim,small{color:var(--dim)}small{display:block;font-size:13px}\
table{width:100%;border-collapse:collapse}td,th{padding:8px 12px 8px 0;border-bottom:1px solid var(--line);text-align:left;vertical-align:top;overflow-wrap:anywhere}\
td:last-child,th:last-child{text-align:right;white-space:nowrap;padding-right:0;font-variant-numeric:tabular-nums}code{font:13px ui-monospace,Consolas,monospace}";

pub fn html(env: &Env, p: &Parts) -> String {
    let short = |path: &Path| match path.strip_prefix(&env.home) {
        Ok(rest) => escape(&format!("~/{}", rest.display())),
        Err(_) => escape(&path.display().to_string()),
    };
    let table = |title: &str, note: &str, heads: [&str; 3], rows: Vec<[String; 3]>| {
        if rows.is_empty() {
            return String::new();
        }
        let head: String = heads.iter().map(|h| format!("<th>{h}</th>")).collect();
        let body: String = rows.iter().map(|r| format!("<tr>{}</tr>", r.iter().map(|c| format!("<td>{c}</td>")).collect::<String>())).collect();
        format!("<h2>{title}</h2><p class=dim>{note}</p><table><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table>")
    };
    let disks = p.disks.iter().map(|d| [escape(&d.mount.display().to_string()), format!("{} in all", size(d.total)), format!("{} free", size(d.free))]).collect();
    let advice: String = p
        .advice
        .iter()
        .map(|a| {
            let extra = |t: &Option<String>, tag: &str| t.as_ref().map(|t| format!("<p><{tag}>{}</{tag}></p>", escape(t))).unwrap_or_default();
            format!("<p><b>{}</b><br>{}</p>{}{}", escape(&a.title), escape(&a.why), extra(&a.command, "code"), extra(&a.warn, "small"))
        })
        .collect();
    let found = p
        .found
        .iter()
        .map(|f| {
            let safety = match f.rule.safety {
                Safety::Safe => "Safe",
                Safety::Check => "Worth a check",
                Safety::Careful => "Yours to decide",
            };
            [format!("{}<small>{} {}</small>", escape(&f.rule.name), escape(&f.rule.what), escape(&f.rule.after)), safety.into(), size(f.bytes)]
        })
        .collect();
    let models = p.ai.models.iter().map(|m| [escape(&m.name), escape(&m.tool), size(m.bytes)]).collect();
    let large = p.large.iter().take(100).map(|r| [short(&r.path), format!("{}{}", r.kind, if r.app_data { ", belongs to an app" } else { "" }), size(r.bytes)]).collect();
    let total: u64 = p.found.iter().map(|f| f.bytes).sum();
    format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <meta http-equiv=Content-Security-Policy content=\"default-src 'none'; style-src 'unsafe-inline'\"><title>What is using this disk</title><style>{STYLE}</style>\
         <h1>What is using this disk</h1><p class=dim>Made by buildr-clean on {}. It lists names of your files and folders, so think before you share it.</p>{}{}{}{}{}</html>",
        date(now()),
        table("Disks", "", ["Disk", "Size", "Free"], disks),
        if advice.is_empty() { advice } else { format!("<h2>Advice</h2>{advice}") },
        table("What could be cleared", &format!("{} in all. Nothing was removed to make this report.", size(total)), ["What", "How safe", "Size"], found),
        table("AI models", "", ["Model", "Kept by", "Size"], models),
        table("Largest files", "", ["File", "Kind", "Size"], large),
    )
}

/// Writes the page to `folder` under a new name, never over another file.
pub fn save(folder: &Path, html: &str) -> Result<PathBuf> {
    let day = date(now());
    for n in 1..100 {
        let path = folder.join(if n == 1 { format!("Disk report {day}.html") } else { format!("Disk report {day} ({n}).html") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => return f.write_all(html.as_bytes()).map(|_| path).map_err(|e| plain(&e)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("The report could not be saved in {}: {}", folder.display(), plain(&e))),
        }
    }
    Err("There are already many reports from today".into())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn size(b: u64) -> String {
    match b {
        0..=999_999 => format!("{} KB", b / 1000),
        1_000_000..=999_999_999 => format!("{:.0} MB", b as f64 / 1e6),
        _ => format!("{:.1} GB", b as f64 / 1e9),
    }
}

/// 2026-12-31, in UTC. From Howard Hinnant's days-to-date method.
fn date(secs: u64) -> String {
    let z = secs / 86400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{}-{month:02}-{:02}", yoe + era * 400 + u64::from(month <= 2), doy - (153 * mp + 2) / 5 + 1)
}

#[test]
fn dates_are_right() {
    assert_eq!([0, 951_782_400, 1_798_761_599, 1_798_761_600].map(date), ["1970-01-01", "2000-02-29", "2026-12-31", "2027-01-01"]);
}
