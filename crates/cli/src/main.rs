//! buildr-clean on the command line. It previews by default: nothing is removed without `--yes`.

use buildr_clean_core::env::now;
use buildr_clean_core::measure::Progress;
use buildr_clean_core::remove::{How, Report};
use buildr_clean_core::report::{save, size};
use buildr_clean_core::rules::{Pick, Safety};
use buildr_clean_core::{advice, ai, api, finder, remove, rules, updates, worktrees, Env};
use clap::{Args, Parser, Subcommand};
use serde_json::Value;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "buildr-clean", version, about = "Find and clear what is filling your disk.", after_help = "Nothing is removed unless you add --yes.")]
struct Cli {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Remove {
    /// Really do it. Without this you get a preview
    #[arg(long, short)]
    yes: bool,
    /// Delete now instead of holding files so they can be put back
    #[arg(long)]
    delete: bool,
}

#[derive(Subcommand)]
enum Command {
    /// List what can be cleaned
    Scan,
    /// Clean the safe items, or the ones you name
    Clean {
        /// Ids from `scan`. Leave empty for the same set as easy mode
        ids: Vec<String>,
        #[command(flatten)]
        remove: Remove,
    },
    /// Plan the gentlest way to free this many GB, or do it with --yes
    Free {
        gb: f64,
        #[command(flatten)]
        remove: Remove,
    },
    /// Show AI models and tools, or remove models by id
    Ai {
        /// Model ids to remove
        ids: Vec<String>,
        #[command(flatten)]
        remove: Remove,
    },
    /// List the largest files
    Large {
        folder: Option<PathBuf>,
        /// Smallest size to list, in MB
        #[arg(long, default_value_t = 100)]
        min_mb: u64,
    },
    /// List files that are exact copies of each other
    Duplicates {
        folder: Option<PathBuf>,
        #[arg(long, default_value_t = 1)]
        min_mb: u64,
    },
    /// List rebuildable folders in code projects, such as node_modules, or remove the old ones
    Projects {
        folder: Option<PathBuf>,
        /// Only projects that have not changed for this many days. Needed with --yes
        #[arg(long, value_name = "DAYS")]
        untouched: Option<u64>,
        #[command(flatten)]
        remove: Remove,
    },
    /// Save a page that says what is using this disk
    Report {
        /// Where to put it
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// List git worktrees, such as those left by coding agents, or remove the ones you name
    Worktrees {
        /// Worktrees to remove. One with unsaved work is always refused
        paths: Vec<PathBuf>,
        #[command(flatten)]
        remove: Remove,
    },
    /// Show apps with a newer version in Homebrew, Chocolatey, winget or npm. Goes online
    Updates,
    /// Show past cleanups and what can still be put back
    History,
    /// Put back everything from one cleanup
    Undo {
        id: String,
        /// Put back only these
        paths: Vec<PathBuf>,
    },
    /// Delete for good what one cleanup is still holding
    Purge {
        id: String,
        #[arg(long, short)]
        yes: bool,
    },
    /// Check a rule file before sharing it
    CheckRules { file: PathBuf },
    /// Run one engine command. Used by the development server
    #[command(hide = true)]
    Rpc { name: String, args: String },
}

fn how(r: &Remove) -> Option<How> {
    r.delete.then_some(How::Delete)
}

fn show(report: &Report) {
    let verb = if report.dry_run { "Would clean" } else { "Cleaned" };
    for l in &report.items {
        println!("{:>9}  {}{}", size(l.bytes), l.label, if l.held { "  (held, can be undone)" } else { "" });
    }
    println!("\n{verb} {} in {} files.", size(report.freed + report.held), report.files);
    if report.held > 0 && !report.dry_run {
        println!("{} is held and leaves your disk later. To put it back: buildr-clean undo {}", size(report.held), report.id);
    }
    if report.problem_count > 0 {
        println!("\n{} left alone:", report.problem_count);
        report.problems.iter().for_each(|p| println!("  {p}"));
    }
    if report.dry_run {
        println!("\nThis was a preview. Add --yes to do it.");
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let env = Env::real();
    let progress = Progress::default();
    let json = |v: &dyn Fn() -> Result<Value, serde_json::Error>| -> Result<(), String> {
        println!("{}", serde_json::to_string_pretty(&v().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?);
        Ok(())
    };
    let report = |r: Report| if cli.json { json(&|| serde_json::to_value(&r)) } else { show(&r); Ok(()) };
    match cli.command {
        Command::Scan => {
            let found = rules::scan(&env, &progress, None);
            if cli.json {
                return json(&|| serde_json::to_value(&found));
            }
            for f in &found {
                let safety = match f.rule.safety {
                    Safety::Safe => "safe",
                    Safety::Check => "check",
                    Safety::Careful => "careful",
                };
                println!("{:>9}  {safety:<8} {:<28} {}", size(f.bytes), f.rule.id, f.rule.name);
            }
            println!("\n{} found.", size(found.iter().map(|f| f.bytes).sum()));
        }
        Command::Clean { ids, remove } if ids.is_empty() => {
            if remove.delete {
                return Err("--delete needs the ids of what to clean".into());
            }
            return report(api::easy_clean(&env, !remove.yes, "Command line"));
        }
        Command::Clean { ids, remove } => {
            let known = rules::load(&env).0;
            if let Some(id) = ids.iter().find(|i| !known.iter().any(|r| r.id == **i)) {
                return Err(format!("There is no rule called {id}. Run: buildr-clean scan"));
            }
            let picks: Vec<Pick> = ids.into_iter().map(|id| Pick { id, paths: None }).collect();
            return report(rules::clean(&env, &picks, how(&remove), !remove.yes, "Command line"));
        }
        Command::Free { gb, remove } => {
            if !(gb > 0.0 && gb < 1e6) {
                return Err("Give a number of GB, such as 20".into());
            }
            let plan = advice::plan(&rules::scan(&env, &progress, None).iter().map(Into::into).collect::<Vec<_>>(), (gb * 1e9) as u64);
            if plan.short > 0 && !cli.json {
                println!("Only {} can go without touching your own files. For the rest, try: buildr-clean large\n", size(plan.bytes));
            }
            let picks: Vec<Pick> = plan.ids.into_iter().map(|id| Pick { id, paths: None }).collect();
            return report(rules::clean(&env, &picks, how(&remove), !remove.yes, "Free up space"));
        }
        Command::Ai { ids, remove } if ids.is_empty() => {
            let _ = remove;
            let ai = ai::overview(&env, &progress);
            if cli.json {
                return json(&|| serde_json::to_value(&ai));
            }
            println!("Tools");
            ai.tools.iter().for_each(|t| println!("{:>9}  {}", size(t.bytes), t.name));
            println!("\nModels");
            for m in &ai.models {
                println!("{:>9}  {}  ({})  {}", size(m.bytes), m.name, m.tool, m.id);
                if let Some(t) = &m.twin {
                    println!("           same file as {t}");
                }
                if m.too_big {
                    println!("           probably too big for this computer's memory");
                }
            }
        }
        Command::Ai { ids, remove } => return report(ai::remove_models(&env, &ids, how(&remove), !remove.yes)),
        Command::Large { folder, min_mb } => {
            let rows = finder::large(&env, folder, min_mb * 1_000_000, &progress)?;
            if cli.json {
                return json(&|| serde_json::to_value(&rows));
            }
            rows.iter().for_each(|r| println!("{:>9}  {}", size(r.bytes), r.path.display()));
        }
        Command::Duplicates { folder, min_mb } => {
            let groups = finder::duplicates(&env, folder, min_mb * 1_000_000, &progress)?;
            if cli.json {
                return json(&|| serde_json::to_value(&groups));
            }
            for g in &groups {
                println!("{} could be freed", size(g.bytes));
                g.files.iter().for_each(|f| println!("  {}", f.path.display()));
            }
        }
        Command::Projects { folder, untouched, remove } => {
            if remove.yes && untouched.is_none() {
                return Err("Say how old a project has to be, such as: buildr-clean projects --untouched 90 --yes".into());
            }
            let folder = folder.map(|f| std::path::absolute(f).map_err(|e| e.to_string())).transpose()?;
            let mut rows = finder::projects(&env, folder, &progress)?;
            if let Some(days) = untouched {
                let line = now().saturating_sub(days * 86400);
                rows.retain(|r| r.touched > 0 && r.touched < line);
                if remove.yes {
                    let paths: Vec<PathBuf> = rows.into_iter().filter(|r| r.keep.is_none() && r.caution.is_none()).map(|r| r.path).collect();
                    return report(finder::clean_projects(&env, &paths, how(&remove), false));
                }
            }
            if cli.json {
                return json(&|| serde_json::to_value(&rows));
            }
            for r in &rows {
                println!("{:>9}  {}  ({})", size(r.bytes), r.path.display(), r.rebuild);
                if let Some(why) = r.keep.as_ref().or(r.caution.as_ref()) {
                    println!("           left alone: {why}");
                }
            }
            if untouched.is_some() && !rows.is_empty() {
                println!("\nThis was a preview. Add --yes to do it.");
            }
        }
        Command::Worktrees { paths, remove } if paths.is_empty() => {
            let _ = remove;
            let trees = worktrees::list(&env, None, &progress)?;
            if cli.json {
                return json(&|| serde_json::to_value(&trees));
            }
            for t in &trees {
                println!("{:>9}  {}\n           {}", size(t.bytes), t.path.display(), t.keep.as_deref().unwrap_or("Everything in it is saved elsewhere"));
            }
        }
        Command::Worktrees { paths, remove } => {
            let paths: Vec<PathBuf> = paths.iter().map(|p| std::path::absolute(p).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
            return report(worktrees::clean(&env, &paths, how(&remove), !remove.yes));
        }
        Command::Updates => {
            let managers = updates::list(&env, &progress);
            if cli.json {
                return json(&|| serde_json::to_value(&managers));
            }
            for m in &managers {
                println!("{}: {}", m.name, m.problem.clone().unwrap_or(if m.updates.is_empty() { "up to date".into() } else { m.all.into() }));
                for u in &m.updates {
                    println!("  {}  {} -> {}{}", u.name, u.from, u.to, if u.pinned { "  (pinned)" } else { "" });
                }
            }
        }
        Command::History => {
            let (runs, held) = (remove::history(&env), remove::held(&env));
            if cli.json {
                return json(&|| Ok(serde_json::json!({ "runs": runs, "held": held })));
            }
            for r in &runs {
                let undo = if held.iter().any(|h| h.id == r.id) { "  can be undone" } else { "" };
                println!("{}  {:>9}  {}{undo}", r.id, size(r.freed + r.held), r.title);
            }
        }
        Command::Report { folder } => {
            let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
            let path = save(&folder, &api::disk_report(&env, &progress)?)?;
            println!("Saved {}", path.display());
        }
        Command::Purge { id, yes } => {
            let held = remove::held(&env).into_iter().find(|h| h.id == id).ok_or("Nothing from that cleanup is held any more")?;
            if !yes {
                println!("This would delete {} for good. Add --yes to do it.", size(held.bytes));
                return Ok(());
            }
            println!("{} is free again.", size(remove::purge(&env, &id)?));
        }
        Command::Undo { id, paths } => {
            let paths: Vec<PathBuf> = paths.iter().map(|p| std::path::absolute(p).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
            let r = remove::restore(&env, &id, if paths.is_empty() { None } else { Some(&paths) })?;
            println!("Put back {} items.", r.restored);
            r.problems.iter().for_each(|p| println!("  {p}"));
        }
        Command::CheckRules { file } => {
            let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
            println!("{} rules, all fine.", rules::parse(&text)?.len());
        }
        Command::Rpc { name, args } => {
            let args = serde_json::from_str(&args).map_err(|e| e.to_string())?;
            println!("{}", api::call(&env, &name, args)?);
        }
    }
    Ok(())
}
