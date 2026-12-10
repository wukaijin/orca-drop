mod orca;
mod payload;
mod share;

use orca::{DiscoveryReport, OrcaClient, SessionEntry};
use payload::{load_attachment_from_path, process_and_persist, RawAttachment, RawPayload};
use share::{capture_share_target, log_line, ShareCaptureOutcome};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Default)]
struct CliOptions {
    show_help: bool,
    list_sessions: bool,
    json_output: bool,
    simulate_texts: Vec<String>,
    simulate_files: Vec<PathBuf>,
    simulate_zips: Vec<PathBuf>,
    user_note: Option<String>,
    output_dir: Option<PathBuf>,
}

impl CliOptions {
    fn has_simulation(&self) -> bool {
        !self.simulate_texts.is_empty()
            || !self.simulate_files.is_empty()
            || !self.simulate_zips.is_empty()
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = match parse_args(&args) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("error: {}\n", err);
            print_usage();
            return ExitCode::from(2);
        }
    };

    if opts.show_help {
        print_usage();
        return ExitCode::SUCCESS;
    }

    if opts.list_sessions {
        let client = OrcaClient::detect();
        let report = client.discover_sessions();
        if opts.json_output {
            match serde_json::to_string_pretty(&report) {
                Ok(json) => println!("{}", json),
                Err(err) => {
                    eprintln!("error: failed to serialize sessions JSON: {}", err);
                    return ExitCode::FAILURE;
                }
            }
        } else {
            print_discovery_report(&client, &report);
        }
        return ExitCode::SUCCESS;
    }

    if opts.has_simulation() {
        return match run_simulation(opts) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {}", err);
                ExitCode::FAILURE
            }
        };
    }

    // Default entry: WinRT ShareTarget activation flow
    match run_share_target(opts.output_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            log_line(&format!("fatal: {}", err));
            eprintln!("error: {}", err);
            ExitCode::FAILURE
        }
    }
}

fn run_simulation(opts: CliOptions) -> Result<(), String> {
    let mut attachments: Vec<RawAttachment> = Vec::new();
    for path in &opts.simulate_files {
        attachments.push(load_attachment_from_path(path)?);
    }
    for zip_path in &opts.simulate_zips {
        attachments.push(load_attachment_from_path(zip_path)?);
    }

    let source = if !opts.simulate_zips.is_empty() {
        "simulate-zip"
    } else if !opts.simulate_files.is_empty() {
        "simulate-file"
    } else {
        "simulate-text"
    };

    let raw = RawPayload {
        source: source.to_string(),
        user_note: opts.user_note,
        texts: opts.simulate_texts,
        attachments,
    };

    let persisted = process_and_persist(raw, opts.output_dir.as_deref())?;
    if opts.json_output {
        let json = serde_json::to_string_pretty(&persisted.manifest)
            .map_err(|e| format!("failed to serialize manifest JSON: {}", e))?;
        println!("{}", json);
    } else {
        println!("Inbox persisted: {}", persisted.inbox_dir.display());
        println!("  message.md   : {}", persisted.message_md_path.display());
        println!("  manifest.json: {}", persisted.manifest_path.display());
        println!("  texts        : {}", persisted.manifest.texts.len());
        println!("  images       : {}", persisted.manifest.images.len());
        for img in &persisted.manifest.images {
            println!(
                "    - {} (from '{}', format={:?}, repaired={}, {} bytes)",
                img.saved_name,
                img.original_name,
                img.detected_format,
                img.extension_repaired,
                img.size_bytes
            );
        }
        if !persisted.manifest.warnings.is_empty() {
            println!("  warnings     : {}", persisted.manifest.warnings.len());
            for w in &persisted.manifest.warnings {
                println!("    ! {}", w);
            }
        }
    }

    Ok(())
}

fn run_share_target(output_dir: Option<PathBuf>) -> Result<(), String> {
    match capture_share_target()? {
        ShareCaptureOutcome::Captured(raw) => {
            let persisted = process_and_persist(raw, output_dir.as_deref())?;
            log_line(&format!(
                "persisted ShareTarget payload to '{}' ({} texts, {} images)",
                persisted.inbox_dir.display(),
                persisted.manifest.texts.len(),
                persisted.manifest.images.len()
            ));
            println!("Captured to {}", persisted.inbox_dir.display());
            Ok(())
        }
        ShareCaptureOutcome::NotShareTarget(reason) => {
            println!(
                "Orca Drop was not launched via Windows ShareTarget ({}).",
                reason
            );
            println!(
                "Run with --help to inspect local CLI simulation and session discovery flags."
            );
            Ok(())
        }
    }
}

fn parse_args(args: &[String]) -> Result<CliOptions, String> {
    let mut opts = CliOptions::default();
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = args[idx].as_str();
        match arg {
            "-h" | "--help" => {
                opts.show_help = true;
                idx += 1;
            }
            "--list-sessions" => {
                opts.list_sessions = true;
                idx += 1;
            }
            "--json" => {
                opts.json_output = true;
                idx += 1;
            }
            "--simulate-text" => {
                let val = next_value(args, &mut idx, "--simulate-text")?;
                opts.simulate_texts.push(val);
            }
            "--simulate-file" => {
                let val = next_value(args, &mut idx, "--simulate-file")?;
                opts.simulate_files.push(PathBuf::from(val));
            }
            "--simulate-zip" => {
                let val = next_value(args, &mut idx, "--simulate-zip")?;
                opts.simulate_zips.push(PathBuf::from(val));
            }
            "--note" => {
                let val = next_value(args, &mut idx, "--note")?;
                opts.user_note = Some(val);
            }
            "--output-dir" => {
                let val = next_value(args, &mut idx, "--output-dir")?;
                opts.output_dir = Some(PathBuf::from(val));
            }
            other => {
                return Err(format!("unknown argument: {}", other));
            }
        }
    }
    Ok(opts)
}

fn next_value(args: &[String], idx: &mut usize, flag: &str) -> Result<String, String> {
    *idx += 1;
    args.get(*idx)
        .cloned()
        .ok_or_else(|| format!("missing value for {}", flag))
        .inspect(|_| {
            *idx += 1;
        })
}

fn print_discovery_report(client: &OrcaClient, report: &DiscoveryReport) {
    println!("Orca CLI: {}", client.bin().display());
    print_group("新建 Bot 会话", &report.new_bot_sessions);
    print_group("Bot 会话", &report.bot_sessions);
    print_group("Worktree Agent 会话", &report.worktree_agents);

    if !report.warnings.is_empty() {
        println!("\nWarnings:");
        for w in &report.warnings {
            println!("  ! {}", w);
        }
    }
}

fn print_group(title: &str, entries: &[SessionEntry]) {
    println!("\n[{}] ({})", title, entries.len());
    if entries.is_empty() {
        println!("  (none)");
        return;
    }
    for entry in entries {
        let state = entry
            .state
            .as_deref()
            .map(|s| format!(" [{}]", s))
            .unwrap_or_default();
        println!("  - {}{}  (id={})", entry.label, state, entry.id);
        if let Some(detail) = &entry.detail {
            println!("      {}", detail);
        }
    }
}

fn print_usage() {
    println!(
        "orca-drop {}\n\
         \n\
         Usage:\n\
           orca-drop                         Handle Windows ShareTarget activation\n\
           orca-drop --list-sessions [--json]\n\
                                             Discover Orca Bot & Worktree Agent sessions\n\
           orca-drop --simulate-text <text> [--simulate-file <path>]... [--simulate-zip <zip>]...\n\
                     [--note <note>] [--output-dir <dir>] [--json]\n\
                                             Simulate payload extraction & inbox persistence locally",
        env!("CARGO_PKG_VERSION")
    );
}
