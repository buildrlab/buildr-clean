//! How much room is left, how fast it is going, and when to say something about it.

use crate::env::{now, read_json};
use crate::remove::{disks, purge_expired};
use crate::settings::{write, Settings};
use crate::Env;
use serde::{Deserialize, Serialize};

const DAY: u64 = 86400;
const GB: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Point {
    pub time: u64,
    pub free: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Log {
    points: Vec<Point>,
    warned: u64,
}

fn load(env: &Env) -> Log {
    read_json(&env.data.join("space.json")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

fn save(env: &Env, log: &Log) {
    let _ = write(&env.data.join("space.json"), &serde_json::to_vec(log).unwrap_or_default());
}

/// Remembers how much is free now, once a day, and returns what is known so far.
pub fn record(env: &Env, free: u64) -> Vec<Point> {
    let mut log = load(env);
    let time = now();
    if log.points.last().is_some_and(|p| p.time / DAY == time / DAY) {
        log.points.pop();
    }
    log.points.push(Point { time, free });
    let extra = log.points.len().saturating_sub(120);
    log.points.drain(..extra);
    save(env, &log);
    log.points
}

/// Days until the disk is full at the pace of the last month. None without a clear trend: it
/// takes five days of measurements over at least a week, and a disk that is really filling up.
pub fn days_left(points: &[Point]) -> Option<u64> {
    let last = points.last()?;
    let recent: Vec<&Point> = points.iter().filter(|p| p.time + 30 * DAY >= last.time).collect();
    if recent.len() < 5 || last.time - recent[0].time < 7 * DAY {
        return None;
    }
    // The slope of the straight line that fits best, in bytes a day.
    let n = recent.len() as f64;
    let xy: Vec<(f64, f64)> = recent.iter().map(|p| ((p.time - recent[0].time) as f64 / DAY as f64, p.free as f64)).collect();
    let (mx, my) = (xy.iter().map(|p| p.0).sum::<f64>() / n, xy.iter().map(|p| p.1).sum::<f64>() / n);
    let slope = xy.iter().map(|(x, y)| (x - mx) * (y - my)).sum::<f64>() / xy.iter().map(|(x, _)| (x - mx).powi(2)).sum::<f64>();
    let days = last.free as f64 / -slope;
    (slope < -(GB as f64) / 10.0 && days < 90.0).then_some(days as u64)
}

/// What to tell the person, if anything. Called once a day by the system's scheduler.
pub fn check(env: &Env) -> Option<(String, String)> {
    purge_expired(env);
    let free = disks(&env.home).into_iter().find(|d| d.main)?.free;
    let days = days_left(&record(env, free));
    warning(env, free, days)
}

/// Says the same thing at most every three days, so it stays worth reading.
pub fn warning(env: &Env, free: u64, days: Option<u64>) -> Option<(String, String)> {
    let limit = Settings::load(env).warn_below_gb.saturating_mul(GB);
    let soon = days.filter(|d| *d <= 14);
    let mut log = load(env);
    if limit == 0 || (free >= limit && soon.is_none()) || log.warned + 3 * DAY > now() {
        return None;
    }
    log.warned = now();
    save(env, &log);
    let left = format!("{:.1} GB", free as f64 / GB as f64);
    Some(match soon {
        Some(d) => (format!("Your disk could be full in about {}", in_words(d)), format!("{left} is free. Open buildr-clean to see what can go.")),
        None => (format!("Only {left} is free"), "Open buildr-clean to see what can go.".into()),
    })
}

pub fn in_words(days: u64) -> String {
    match days {
        0 | 1 => "a day".into(),
        2..=13 => format!("{days} days"),
        _ => format!("{} weeks", days / 7),
    }
}
