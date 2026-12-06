//! Command-line maintenance for the Pirsa index.
//!
//! These commands live in the main GUI binary so there is no second executable
//! to build, install, or keep in sync.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use pirsa_config::search_scope::SearchScope;
use pirsa_config::util;
use pirsa_rank::frecency::{self, FrecencyConfig};

/// Runs a maintenance command when the process was started with one.
///
/// Returns the exit code for a handled command, or None to start the GUI.
#[must_use]
pub fn run_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first()?;

    if !is_cli_command(command) {
        return None;
    }

    pirsa_platform::attach_console();

    let code = match run(&args) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("pirsa: {error:#}");
            1
        }
    };

    let _ = std::io::stdout().flush();
    Some(code)
}

fn is_cli_command(command: &str) -> bool {
    matches!(
        command,
        "--reindex"
            | "--top-usage"
            | "--reset-usage"
            | "--add-root"
            | "--remove-root"
            | "--list-roots"
            | "--help"
            | "-h"
    )
}

fn run(args: &[String]) -> Result<()> {
    let Some(command) = args.first().map(String::as_str) else {
        print_help();
        return Ok(());
    };

    match command {
        "--reindex" => reindex(),
        "--top-usage" => {
            let limit = args
                .get(1)
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(20);
            top_usage(limit)
        }
        "--reset-usage" => reset_usage(args.iter().any(|arg| arg == "--yes")),
        "--add-root" => {
            let path = args.get(1).context("--add-root needs a path")?;
            add_root(Path::new(path))
        }
        "--remove-root" => {
            let path = args.get(1).context("--remove-root needs a path")?;
            remove_root(Path::new(path))
        }
        "--list-roots" => list_roots(),
        "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => {
            print_help();
            anyhow::bail!("unknown command {other}")
        }
    }
}

fn print_help() {
    println!(
        "pirsa.exe <command>\n\
         \n\
         --reindex             rebuild the file index (Pirsa must be closed)\n\
         --top-usage [N]       show the N most frecency-ranked items\n\
         --reset-usage [--yes] clear all launch history\n\
         --add-root <PATH>     add an extra search root\n\
         --remove-root <PATH>  remove an extra search root\n\
         --list-roots          show the effective roots\n\
         \n\
         The same maintenance actions are available in Settings.\n"
    );
}

fn database_path() -> Result<PathBuf> {
    let directory = util::data_directory()
        .context("LOCALAPPDATA is not set; the Pirsa data directory is unknown")?;
    Ok(directory.join("index.redb"))
}

fn scope_and_roots() -> (SearchScope, Vec<PathBuf>) {
    let scope = SearchScope::load();
    let profile = std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let drives: Vec<pirsa_config::DriveInfo> = pirsa_platform::drives::list()
        .iter()
        .map(|drive| drive.info.clone())
        .collect();
    let roots = scope.roots(&profile, &drives);
    (scope, roots)
}

fn reindex() -> Result<()> {
    let (scope, _) = scope_and_roots();
    let profile = std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let drives: Vec<pirsa_config::DriveInfo> = pirsa_platform::drives::list()
        .iter()
        .map(|drive| drive.info.clone())
        .collect();
    let config = pirsa_index::IndexConfig::from_scope(&scope, &profile, &drives);

    pirsa_index::reindex(database_path()?, config)
        .context("rebuilding the index; close Pirsa first if it is running")?;

    println!("Index rebuilt. Start Pirsa to use it.");
    Ok(())
}

fn top_usage(limit: usize) -> Result<()> {
    let db = pirsa_index::open_database(&database_path()?)
        .context("opening the index; close Pirsa first if it is running")?;
    let usage = pirsa_index::load_usage(&db)?;
    let entries = pirsa_index::load_entries(&db)?;
    let config = FrecencyConfig::from_scope(&SearchScope::load());
    let now = now_secs();

    let names: std::collections::HashMap<String, String> = entries
        .into_iter()
        .map(|entry| (entry.item_id.to_string(), entry.display))
        .collect();

    let mut rows: Vec<(f64, String, u32, i64)> = usage
        .iter()
        .map(|(item_id, stats)| {
            (
                frecency::raw(stats, now, &config),
                item_id.clone(),
                stats.launch_count,
                stats.last_used,
            )
        })
        .collect();

    rows.sort_by(|left, right| right.0.total_cmp(&left.0));
    rows.truncate(limit);

    if rows.is_empty() {
        println!("No usage recorded.");
        return Ok(());
    }

    for (raw, item_id, count, last_used) in rows {
        let label = names
            .get(item_id.as_str())
            .map_or(item_id.as_str(), String::as_str);
        println!("{raw:8.3}  {count:>6}  {last_used:>10}  {label}");
    }

    Ok(())
}

fn reset_usage(confirmed: bool) -> Result<()> {
    if !confirmed && !confirm("Clear all launch history?") {
        println!("Cancelled.");
        return Ok(());
    }

    let db = pirsa_index::open_database(&database_path()?)
        .context("opening the index; close Pirsa first if it is running")?;
    pirsa_index::clear_usage(&db)?;
    println!("Launch history cleared.");
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn add_root(path: &Path) -> Result<()> {
    let mut scope = SearchScope::load();
    scope.add_include(path.to_path_buf());
    scope.save().context("saving settings.toml")?;
    println!(
        "Added {}. Restart Pirsa to rebuild the file index.",
        path.display()
    );
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn remove_root(path: &Path) -> Result<()> {
    let mut scope = SearchScope::load();
    scope.remove_include(path);
    scope.save().context("saving settings.toml")?;
    println!(
        "Removed {}. Restart Pirsa to rebuild the file index.",
        path.display()
    );
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn list_roots() -> Result<()> {
    let (_, roots) = scope_and_roots();

    for root in roots {
        println!("{}", root.display());
    }

    Ok(())
}

fn confirm(question: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        eprintln!("{question} Re-run with --yes in a non-interactive session.");
        return false;
    }

    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();

    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("y")
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_maintenance_commands() {
        assert!(is_cli_command("--reindex"));
        assert!(is_cli_command("--top-usage"));
        assert!(is_cli_command("--reset-usage"));
        assert!(is_cli_command("--add-root"));
        assert!(is_cli_command("--remove-root"));
        assert!(is_cli_command("--list-roots"));
        assert!(is_cli_command("--help"));
        assert!(!is_cli_command("--show"));
        assert!(!is_cli_command("--unknown"));
    }
}
