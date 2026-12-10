#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod notify;
mod orca;
mod payload;
mod share;
mod ui;

use orca::{DiscoveryReport, OrcaClient, SessionEntry};
use payload::{load_attachment_from_path, process_and_persist, RawAttachment, RawPayload};
use share::{capture_share_target, log_line, ShareCaptureOutcome};
use std::path::PathBuf;
use std::process::ExitCode;
use ui::{run_overlay, OverlayLaunchOptions};

#[derive(Debug, Default)]
struct CliOptions {
    show_help: bool,
    list_sessions: bool,
    preview_ui: bool,
    smoke_ui_ms: Option<u64>,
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

#[cfg(windows)]
fn attach_parent_console_if_cli(has_args: bool) {
    if !has_args {
        return;
    }
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console_if_cli(_has_args: bool) {}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    attach_parent_console_if_cli(!args.is_empty());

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

    if opts.preview_ui {
        return match run_preview_ui(opts) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {}", err);
                ExitCode::FAILURE
            }
        };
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

    // Default entry: WinRT ShareTarget activation -> persist -> overlay UI
    match run_share_target(opts.output_dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            log_line(&format!("fatal: {}", err));
            eprintln!("error: {}", err);
            ExitCode::FAILURE
        }
    }
}

fn run_preview_ui(opts: CliOptions) -> Result<(), String> {
    let temp_root = if opts.output_dir.is_none() {
        let dir = std::env::temp_dir().join(format!("orca-drop-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Some(dir)
    } else {
        None
    };

    let base_dir = opts.output_dir.as_deref().or(temp_root.as_deref());

    let raw = if opts.has_simulation() {
        build_simulation_payload(&opts)?
    } else {
        RawPayload {
            source: "preview-ui".to_string(),
            user_note: opts.user_note.clone(),
            texts: vec![
                "【模拟微信文本】登录页在 125% 缩放下底部按钮略微截断，附上两张示例截图方便排查。"
                    .to_string(),
            ],
            attachments: vec![
                RawAttachment {
                    name: "preview-blue.bmp".to_string(),
                    bytes: generate_sample_bmp(32, 32, 0x3b, 0x82, 0xf6),
                },
                RawAttachment {
                    name: "preview-teal.bmp".to_string(),
                    bytes: generate_sample_bmp(32, 32, 0x14, 0xb8, 0xa6),
                },
            ],
        }
    };

    let persisted = process_and_persist(raw, base_dir)?;
    let smoke_ms = opts.smoke_ui_ms;
    run_overlay(
        persisted,
        OverlayLaunchOptions {
            smoke_ui_ms: smoke_ms,
            cleanup_dir: temp_root,
        },
    )
}

fn build_simulation_payload(opts: &CliOptions) -> Result<RawPayload, String> {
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

    Ok(RawPayload {
        source: source.to_string(),
        user_note: opts.user_note.clone(),
        texts: opts.simulate_texts.clone(),
        attachments,
    })
}

fn run_simulation(opts: CliOptions) -> Result<(), String> {
    let raw = build_simulation_payload(&opts)?;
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
                "persisted ShareTarget payload to '{}' ({} texts, {} images); opening overlay UI",
                persisted.inbox_dir.display(),
                persisted.manifest.texts.len(),
                persisted.manifest.images.len()
            ));
            run_overlay(
                persisted,
                OverlayLaunchOptions {
                    smoke_ui_ms: None,
                    cleanup_dir: None,
                },
            )
        }
        ShareCaptureOutcome::NotShareTarget(reason) => {
            log_line(&format!("launched outside ShareTarget: {}", reason));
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
            "--preview-ui" => {
                opts.preview_ui = true;
                idx += 1;
            }
            "--smoke-ui-ms" => {
                let val = next_value(args, &mut idx, "--smoke-ui-ms")?;
                let ms = val
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --smoke-ui-ms integer: {}", val))?;
                opts.smoke_ui_ms = Some(ms);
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
    print_group("已有 Item（支持挂原图附件）", &report.bot_items);
    print_group("Worktree 活跃 Agent", &report.worktree_agents);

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

fn generate_sample_bmp(width: u32, height: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
    let row_stride = (width * 3).div_ceil(4) * 4;
    let pixel_bytes = row_stride * height;
    let file_size = 54 + pixel_bytes;
    let mut out = Vec::with_capacity(file_size as usize);

    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&pixel_bytes.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    let pad = (row_stride - width * 3) as usize;
    for _ in 0..height {
        for _ in 0..width {
            out.extend_from_slice(&[b, g, r]);
        }
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    out
}

fn print_usage() {
    println!(
        "orca-drop {}\n\
         \n\
         Usage:\n\
           orca-drop                         Handle Windows ShareTarget activation and open overlay UI\n\
           orca-drop --list-sessions [--json]\n\
                                             Discover Orca Bots, Chats, open Items, and Worktree Agents\n\
           orca-drop --preview-ui [--smoke-ui-ms <ms>] [--simulate-text <text>]...\n\
                                             Open the overlay UI with mock or simulated payload\n\
           orca-drop --simulate-text <text> [--simulate-file <path>]... [--simulate-zip <zip>]...\n\
                     [--note <note>] [--output-dir <dir>] [--json]\n\
                                             Simulate payload extraction & inbox persistence locally",
        env!("CARGO_PKG_VERSION")
    );
}
