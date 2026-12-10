use crate::config::AppConfig;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const DEFAULT_SENDER_HANDLE: &str = "orca-drop";

#[derive(Debug, Clone, Deserialize)]
pub struct OrcaEnvelope<T> {
    #[allow(dead_code)]
    pub id: Option<String>,
    pub ok: bool,
    pub result: Option<T>,
    pub error: Option<OrcaCliError>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrcaCliError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BotListResult {
    #[serde(default)]
    pub bots: Vec<BotInfo>,
    #[serde(default)]
    pub unreachable: Vec<UnreachableHost>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UnreachableHost {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct BotInfo {
    pub id: String,
    pub name: String,
    pub agent: Option<String>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub linked: Vec<String>,
    pub specialty: Option<String>,
    pub chats: Option<BotChatSummary>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct BotChatSummary {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub home: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct BotChatsResult {
    pub bot: String,
    #[serde(default)]
    pub chats: Vec<BotChatInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct BotChatInfo {
    pub id: String,
    pub title: String,
    pub last_activity_at: Option<u64>,
    pub last_asked: Option<String>,
    pub last_said: Option<String>,
    #[serde(default)]
    pub home: bool,
    pub home_of: Option<String>,
    #[serde(default)]
    pub closed: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct BotItemListResult {
    pub bot_id: Option<String>,
    pub bot_name: String,
    #[serde(default)]
    pub items: Vec<BotItemInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct BotItemInfo {
    pub uid: Option<String>,
    pub number: u64,
    pub title: String,
    pub description: Option<String>,
    pub status: Option<String>,
    pub chat: Option<BotItemChatRef>,
    pub last_activity_at: Option<u64>,
    pub closed_at: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct BotItemChatRef {
    pub id: String,
    pub kind: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct WorktreePsResult {
    #[serde(default)]
    pub worktrees: Vec<WorktreeInfo>,
    pub total_count: Option<u64>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct WorktreeInfo {
    pub workspace_kind: Option<String>,
    pub worktree_id: String,
    pub repo: String,
    pub path: String,
    #[serde(default)]
    pub branch: String,
    pub display_name: Option<String>,
    #[serde(default)]
    pub is_archived: bool,
    pub bot: Option<String>,
    #[serde(default)]
    pub bot_home: bool,
    pub status: Option<String>,
    #[serde(default)]
    pub agents: Vec<WorktreeAgentInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct WorktreeAgentInfo {
    pub pane_key: Option<String>,
    pub address: String,
    pub orca_session_id: Option<String>,
    pub state: Option<String>,
    pub agent_type: Option<String>,
    pub prompt: Option<String>,
    pub task_title: Option<String>,
    pub display_name: Option<String>,
    pub conversation_name: Option<String>,
    pub updated_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeliveryTarget {
    BotNewChat {
        bot_name: String,
    },
    BotHomeChat {
        bot_name: String,
    },
    BotExistingChat {
        bot_name: String,
        chat_id: String,
    },
    BotItemAttachment {
        bot_name: String,
        item_number: u64,
        files: Vec<PathBuf>,
    },
    WorktreeAgent {
        address: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEntry {
    pub id: String,
    pub group: SessionGroup,
    pub label: String,
    pub detail: Option<String>,
    pub state: Option<String>,
    pub target: DeliveryTarget,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionGroup {
    NewBotChat,
    BotChat,
    BotItem,
    WorktreeAgent,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiscoveryReport {
    pub new_bot_sessions: Vec<SessionEntry>,
    pub bot_sessions: Vec<SessionEntry>,
    pub bot_items: Vec<SessionEntry>,
    pub worktree_agents: Vec<SessionEntry>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DeliveryRequest {
    pub target: DeliveryTarget,
    pub subject: String,
    pub body_file: PathBuf,
    pub sender: String,
}

#[derive(Debug, Clone)]
pub struct OrcaClient {
    bin: PathBuf,
}

impl OrcaClient {
    pub fn detect() -> Self {
        let cfg = crate::config::load_config(None);
        Self::detect_with_config(&cfg)
    }

    pub fn detect_with_config(cfg: &AppConfig) -> Self {
        if let Ok(explicit) = std::env::var("ORCA_DROP_ORCA_BIN") {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                return Self {
                    bin: PathBuf::from(trimmed),
                };
            }
        }

        if let Some(ref configured) = cfg.orca_bin {
            let trimmed = configured.trim();
            if !trimmed.is_empty() {
                return Self {
                    bin: PathBuf::from(trimmed),
                };
            }
        }

        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let candidate = PathBuf::from(local_app_data)
                .join("Programs")
                .join("orca")
                .join("resources")
                .join("bin")
                .join("orca.exe");
            if candidate.exists() && !is_orca_in_path() {
                return Self { bin: candidate };
            }
        }

        Self {
            bin: PathBuf::from("orca"),
        }
    }

    #[allow(dead_code)]
    pub fn with_bin(bin: PathBuf) -> Self {
        Self { bin }
    }

    pub fn bin(&self) -> &Path {
        &self.bin
    }

    pub fn discover_sessions(&self) -> DiscoveryReport {
        let mut report = DiscoveryReport::default();

        let (bots_res, wt_res) = std::thread::scope(|s| {
            let bots_handle = s.spawn(|| self.list_bots());
            let wt_handle = s.spawn(|| self.list_worktrees());
            (
                bots_handle
                    .join()
                    .unwrap_or_else(|_| Err("bot list worker thread panicked".to_string())),
                wt_handle
                    .join()
                    .unwrap_or_else(|_| Err("worktree ps worker thread panicked".to_string())),
            )
        });

        match bots_res {
            Ok(bot_list) => {
                for unreachable in bot_list.unreachable {
                    report.warnings.push(format!(
                        "unreachable paired host ignored: {}",
                        unreachable.name
                    ));
                }

                let active_bots: Vec<BotInfo> =
                    bot_list.bots.into_iter().filter(|b| !b.paused).collect();

                type BotDetailRow = (
                    BotInfo,
                    Result<BotChatsResult, String>,
                    Result<BotItemListResult, String>,
                );
                let bot_details: Vec<BotDetailRow> = std::thread::scope(|s| {
                    let handles: Vec<_> = active_bots
                        .into_iter()
                        .map(|bot| {
                            s.spawn(move || {
                                let (chats_res, items_res) = std::thread::scope(|inner| {
                                    let chats_h = inner.spawn(|| self.list_bot_chats(&bot.name));
                                    let items_h = inner.spawn(|| self.list_bot_items(&bot.name));
                                    (
                                        chats_h.join().unwrap_or_else(|_| {
                                            Err("bot chats thread panicked".to_string())
                                        }),
                                        items_h.join().unwrap_or_else(|_| {
                                            Err("bot items thread panicked".to_string())
                                        }),
                                    )
                                });
                                (bot, chats_res, items_res)
                            })
                        })
                        .collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect()
                });

                for (bot, chats_res, items_res) in bot_details {
                    let bot_name = bot.name.clone();
                    report.new_bot_sessions.push(SessionEntry {
                        id: format!("bot:new:{}", bot_name),
                        group: SessionGroup::NewBotChat,
                        label: format!("新建会话 · {}", bot_name),
                        detail: bot.agent.clone(),
                        state: Some("ready".to_string()),
                        target: DeliveryTarget::BotNewChat {
                            bot_name: bot_name.clone(),
                        },
                    });

                    match chats_res {
                        Ok(chats) => {
                            let mut has_home_entry = false;
                            for chat in chats.chats {
                                if chat.closed {
                                    continue;
                                }
                                if chat.home {
                                    has_home_entry = true;
                                    report.bot_sessions.push(SessionEntry {
                                        id: format!("bot:home:{}", bot_name),
                                        group: SessionGroup::BotChat,
                                        label: format!("{} / Home Chat", bot_name),
                                        detail: chat
                                            .last_asked
                                            .as_deref()
                                            .map(|s| truncate_chars(s, 60)),
                                        state: Some("home".to_string()),
                                        target: DeliveryTarget::BotHomeChat {
                                            bot_name: bot_name.clone(),
                                        },
                                    });
                                } else {
                                    report.bot_sessions.push(SessionEntry {
                                        id: format!("bot:chat:{}:{}", bot_name, chat.id),
                                        group: SessionGroup::BotChat,
                                        label: format!("{} / {}", bot_name, chat.title),
                                        detail: chat
                                            .last_asked
                                            .as_deref()
                                            .map(|s| truncate_chars(s, 60)),
                                        state: None,
                                        target: DeliveryTarget::BotExistingChat {
                                            bot_name: bot_name.clone(),
                                            chat_id: chat.id,
                                        },
                                    });
                                }
                            }
                            if !has_home_entry {
                                report.bot_sessions.push(SessionEntry {
                                    id: format!("bot:home:{}", bot_name),
                                    group: SessionGroup::BotChat,
                                    label: format!("{} / Home Chat", bot_name),
                                    detail: None,
                                    state: Some("home".to_string()),
                                    target: DeliveryTarget::BotHomeChat {
                                        bot_name: bot_name.clone(),
                                    },
                                });
                            }
                        }
                        Err(err) => {
                            report.warnings.push(format!(
                                "failed to fetch chats for bot '{}': {}",
                                bot_name, err
                            ));
                            report.bot_sessions.push(SessionEntry {
                                id: format!("bot:home:{}", bot_name),
                                group: SessionGroup::BotChat,
                                label: format!("{} / Home Chat", bot_name),
                                detail: None,
                                state: Some("home".to_string()),
                                target: DeliveryTarget::BotHomeChat {
                                    bot_name: bot_name.clone(),
                                },
                            });
                        }
                    }

                    match items_res {
                        Ok(item_list) => {
                            report
                                .bot_items
                                .extend(extract_bot_item_entries(&item_list));
                        }
                        Err(err) => {
                            report.warnings.push(format!(
                                "failed to fetch items for bot '{}': {}",
                                bot_name, err
                            ));
                        }
                    }
                }
            }
            Err(err) => {
                report
                    .warnings
                    .push(format!("failed to list Orca bots: {}", err));
            }
        }

        match wt_res {
            Ok(wt_ps) => {
                report
                    .worktree_agents
                    .extend(extract_worktree_agent_entries(&wt_ps));
            }
            Err(err) => {
                report
                    .warnings
                    .push(format!("failed to list Orca worktree agents: {}", err));
            }
        }

        report
    }

    pub fn list_bots(&self) -> Result<BotListResult, String> {
        let stdout = self.run_orca(&["bot", "list", "--json"])?;
        parse_envelope(&stdout, "orca bot list --json")
    }

    pub fn list_bot_chats(&self, bot_name: &str) -> Result<BotChatsResult, String> {
        let stdout = self.run_orca(&["bot", "chats", "--bot", bot_name, "--json"])?;
        parse_envelope(&stdout, "orca bot chats --json")
    }

    pub fn list_bot_items(&self, bot_name: &str) -> Result<BotItemListResult, String> {
        let stdout = self.run_orca(&["bot", "item", "list", "--bot", bot_name, "--json"])?;
        parse_envelope(&stdout, "orca bot item list --json")
    }

    pub fn list_worktrees(&self) -> Result<WorktreePsResult, String> {
        let stdout = self.run_orca(&["worktree", "ps", "--json"])?;
        parse_envelope(&stdout, "orca worktree ps --json")
    }

    pub fn deliver(&self, request: &DeliveryRequest) -> Result<serde_json::Value, String> {
        let args = build_delivery_args(request);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let stdout = self.run_orca(&arg_refs)?;
        let value: serde_json::Value = serde_json::from_str(&stdout)
            .map_err(|e| format!("failed to parse delivery response JSON: {}", e))?;
        if value.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            let msg = value
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown Orca delivery error");
            return Err(msg.to_string());
        }
        Ok(value)
    }

    fn run_orca(&self, args: &[&str]) -> Result<String, String> {
        let mut cmd = Command::new(&self.bin);
        cmd.args(args);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let output = cmd.output().map_err(|e| {
            format!(
                "failed to execute '{}' ({}): {}",
                self.bin.display(),
                args.join(" "),
                e
            )
        })?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

        if !output.status.success() {
            if !stdout.is_empty() {
                if let Ok(env) = serde_json::from_str::<OrcaEnvelope<serde_json::Value>>(&stdout) {
                    if let Some(err) = env.error {
                        return Err(format!("{}: {}", err.code, err.message));
                    }
                }
            }
            return Err(format!(
                "orca command failed (exit {:?}): {}",
                output.status.code(),
                if !stderr.is_empty() { stderr } else { stdout }
            ));
        }

        Ok(stdout)
    }
}

pub fn parse_envelope<T: for<'de> Deserialize<'de>>(
    raw_json: &str,
    context: &str,
) -> Result<T, String> {
    let env: OrcaEnvelope<T> = serde_json::from_str(raw_json)
        .map_err(|e| format!("failed to parse {} JSON: {}", context, e))?;
    if !env.ok {
        let detail = env
            .error
            .map(|e| format!("{}: {}", e.code, e.message))
            .unwrap_or_else(|| "unknown error".to_string());
        return Err(format!("{} returned ok=false ({})", context, detail));
    }
    env.result
        .ok_or_else(|| format!("{} returned ok=true with missing result", context))
}

/// Extract open Bot Items discovered via `orca bot item list --bot <name> --json`.
/// When selected, delivery attaches all retained screenshots via `--item <n> --file <path>`.
pub fn extract_bot_item_entries(item_list: &BotItemListResult) -> Vec<SessionEntry> {
    let mut entries = Vec::new();
    for item in &item_list.items {
        if item.closed_at.is_some() {
            continue;
        }
        let chat_hint = item
            .chat
            .as_ref()
            .and_then(|c| c.title.as_deref())
            .map(|t| format!("所属会话: {}", t));
        let desc_hint = item
            .description
            .as_deref()
            .map(|d| truncate_chars(&collapse_whitespace(d), 64));
        let detail = match (chat_hint, desc_hint) {
            (Some(c), Some(d)) => Some(format!("{} · {}", c, d)),
            (Some(c), None) => Some(c),
            (None, Some(d)) => Some(d),
            (None, None) => None,
        };

        entries.push(SessionEntry {
            id: format!("bot:item:{}:{}", item_list.bot_name, item.number),
            group: SessionGroup::BotItem,
            label: format!(
                "{} / Item #{} · {}",
                item_list.bot_name,
                item.number,
                truncate_chars(&item.title, 44)
            ),
            detail,
            state: item.status.clone(),
            target: DeliveryTarget::BotItemAttachment {
                bot_name: item_list.bot_name.clone(),
                item_number: item.number,
                files: Vec::new(),
            },
        });
    }
    entries
}

/// Extract non-Bot active worktree agent sessions, filtering out Bot home workspaces
/// to avoid duplicating Bot sessions discovered via `orca bot list`.
pub fn extract_worktree_agent_entries(ps: &WorktreePsResult) -> Vec<SessionEntry> {
    let mut entries = Vec::new();
    for wt in &ps.worktrees {
        if wt.is_archived || wt.bot.is_some() || wt.bot_home {
            continue;
        }
        let branch_short = strip_git_ref_prefix(&wt.branch);
        let wt_label = if !branch_short.is_empty() {
            format!("{}/{}", wt.repo, branch_short)
        } else if let Some(ref dn) = wt.display_name {
            format!("{}/{}", wt.repo, dn)
        } else {
            wt.repo.clone()
        };

        for agent in &wt.agents {
            if agent.address.trim().is_empty() {
                continue;
            }
            let agent_type = agent.agent_type.as_deref().unwrap_or("agent");
            let conv = agent
                .task_title
                .as_deref()
                .or(agent.display_name.as_deref())
                .or(agent.conversation_name.as_deref())
                .map(|s| truncate_chars(s, 48))
                .unwrap_or_else(|| agent.address.clone());

            entries.push(SessionEntry {
                id: format!("wt:{}", agent.address),
                group: SessionGroup::WorktreeAgent,
                label: format!("[{}] {} · {}", wt_label, agent_type, conv),
                detail: agent
                    .prompt
                    .as_deref()
                    .map(|p| truncate_chars(&collapse_whitespace(p), 72)),
                state: agent.state.clone(),
                target: DeliveryTarget::WorktreeAgent {
                    address: agent.address.clone(),
                },
            });
        }
    }
    entries
}

/// Construct the exact `orca` CLI arguments for a given delivery request.
///
/// Locked M0 constraints:
/// - External standalone callers MUST pass `--from <sender>` (defaults to `orca-drop`),
///   otherwise Orca rejects with `no_active_sender_terminal`.
/// - Bot targets require explicit `--type handoff` (or `question`).
/// - `--file` requires `--to bot:<name> --item <n>` pointing to an existing item number.
/// - `orca_session_id:...` worktree agents must use `orca orchestration send` (not `orca terminal send`).
pub fn build_delivery_args(request: &DeliveryRequest) -> Vec<String> {
    let sender = if request.sender.trim().is_empty() {
        DEFAULT_SENDER_HANDLE
    } else {
        request.sender.trim()
    };

    let mut args = vec!["orchestration".to_string(), "send".to_string()];

    match &request.target {
        DeliveryTarget::BotNewChat { bot_name } => {
            args.push("--to".to_string());
            args.push(format!("bot:{}", bot_name));
            args.push("--chat".to_string());
            args.push("new".to_string());
        }
        DeliveryTarget::BotHomeChat { bot_name } => {
            args.push("--to".to_string());
            args.push(format!("bot:{}", bot_name));
        }
        DeliveryTarget::BotExistingChat { bot_name, chat_id } => {
            args.push("--to".to_string());
            args.push(format!("bot:{}", bot_name));
            args.push("--chat".to_string());
            args.push(chat_id.clone());
        }
        DeliveryTarget::BotItemAttachment {
            bot_name,
            item_number,
            files,
        } => {
            args.push("--to".to_string());
            args.push(format!("bot:{}", bot_name));
            args.push("--item".to_string());
            args.push(item_number.to_string());
            for file in files {
                args.push("--file".to_string());
                args.push(file.to_string_lossy().into_owned());
            }
        }
        DeliveryTarget::WorktreeAgent { address } => {
            args.push("--to".to_string());
            args.push(address.clone());
        }
    }

    args.extend([
        "--type".to_string(),
        "handoff".to_string(),
        "--from".to_string(),
        sender.to_string(),
        "--subject".to_string(),
        request.subject.clone(),
        "--body-file".to_string(),
        request.body_file.to_string_lossy().into_owned(),
        "--json".to_string(),
    ]);

    args
}

/// Derive a concise delivery subject (up to 32 chars) from user note, WeChat texts, or image count.
pub fn derive_subject(user_note: Option<&str>, texts: &[String], image_count: usize) -> String {
    if let Some(note) = user_note {
        if let Some(line) = first_non_empty_line(note) {
            return truncate_chars(line, 32);
        }
    }
    for text in texts {
        if let Some(line) = first_non_empty_line(text) {
            return truncate_chars(line, 32);
        }
    }
    if image_count > 0 {
        return format!("微信截图 ({} 张)", image_count);
    }
    "来自 Orca Drop 的消息".to_string()
}

fn first_non_empty_line(s: &str) -> Option<&str> {
    s.lines().map(str::trim).find(|l| !l.is_empty())
}

fn strip_git_ref_prefix(branch: &str) -> &str {
    branch.strip_prefix("refs/heads/").unwrap_or(branch)
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", collected)
    } else {
        collected
    }
}

fn is_orca_in_path() -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        if dir.join("orca.exe").exists() || dir.join("orca").exists() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_m0_bot_list_and_chats_json() {
        let bot_list_json = r#"{
          "id": "d2c6b557-2162-4902-9370-b143da2dc43d",
          "ok": true,
          "result": {
            "bots": [
              {
                "id": "c2b51be7-16bf-42e6-88db-80917cf380ee",
                "name": "Lucid",
                "agent": "antigravity",
                "paused": false,
                "linked": ["GitHub"],
                "specialty": "assistant",
                "chats": { "count": 1, "home": true }
              }
            ],
            "unreachable": [{ "name": "Ubuntu-22.04 (WSL)" }]
          },
          "_meta": { "runtimeId": "d5fb1faa-ab4a-4c66-9e9e-31fb2e86a566" }
        }"#;

        let list: BotListResult = parse_envelope(bot_list_json, "bot list").unwrap();
        assert_eq!(list.bots.len(), 1);
        assert_eq!(list.bots[0].name, "Lucid");
        assert_eq!(list.bots[0].agent.as_deref(), Some("antigravity"));
        assert!(!list.bots[0].paused);
        assert_eq!(list.unreachable.len(), 1);

        let chats_json = r#"{
          "id": "a85e6d1e-006d-4f03-99cb-a37a02985467",
          "ok": true,
          "result": {
            "bot": "Lucid",
            "chats": [
              {
                "id": "ceb06ebb-f70a-4c22-b084-69515918c671",
                "title": "Home",
                "lastActivityAt": 1796879827568,
                "lastAsked": "Hello",
                "lastSaid": "World",
                "home": true,
                "homeOf": "owner",
                "self": false,
                "closed": false
              },
              {
                "id": "old-closed-chat",
                "title": "Closed",
                "home": false,
                "closed": true
              }
            ]
          }
        }"#;

        let chats: BotChatsResult = parse_envelope(chats_json, "bot chats").unwrap();
        assert_eq!(chats.bot, "Lucid");
        assert_eq!(chats.chats.len(), 2);
        assert!(chats.chats[0].home);
        assert!(chats.chats[1].closed);
    }

    #[test]
    fn parses_real_m0_worktree_ps_and_excludes_bot_workspaces() {
        let ps_json = r#"{
          "id": "8a01c8c3-c4ae-47da-948c-1d66bb05f617",
          "ok": true,
          "result": {
            "worktrees": [
              {
                "workspaceKind": "folder-workspace",
                "worktreeId": "folder:18a65b96",
                "repo": "Bots",
                "path": "C:\\Users\\zhulei\\.orca\\bots\\lucid",
                "branch": "",
                "bot": "Lucid",
                "botHome": true,
                "displayName": "Lucid",
                "isArchived": false,
                "agents": [
                  {
                    "address": "orca_session_id:ceb06ebb-f70a-4c22-b084-69515918c671",
                    "state": "done",
                    "agentType": "antigravity",
                    "conversationName": "Lucid"
                  }
                ]
              },
              {
                "workspaceKind": "git",
                "worktreeId": "731b5fa0::D:/code/my/orca-drop",
                "repo": "orca-drop",
                "path": "D:/code/my/orca-drop",
                "branch": "refs/heads/feat/m0-m1-core",
                "displayName": "feat/m0-m1-core",
                "isArchived": false,
                "status": "working",
                "agents": [
                  {
                    "paneKey": "structured-agent-session-65d5c929",
                    "address": "orca_session_id:65d5c929-08f3-4241-ac2c-06ae6af7c30a",
                    "orcaSessionId": "65d5c929-08f3-4241-ac2c-06ae6af7c30a",
                    "state": "working",
                    "agentType": "antigravity",
                    "taskTitle": "M0 + M1 实现",
                    "prompt": "推进 M0 和 M1 开发"
                  }
                ]
              }
            ],
            "totalCount": 2,
            "truncated": false
          }
        }"#;

        let ps: WorktreePsResult = parse_envelope(ps_json, "worktree ps").unwrap();
        let entries = extract_worktree_agent_entries(&ps);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].group, SessionGroup::WorktreeAgent);
        assert!(entries[0].label.contains("[orca-drop/feat/m0-m1-core]"));
        assert!(entries[0].label.contains("antigravity"));
        assert_eq!(
            entries[0].target,
            DeliveryTarget::WorktreeAgent {
                address: "orca_session_id:65d5c929-08f3-4241-ac2c-06ae6af7c30a".to_string()
            }
        );
    }

    #[test]
    fn builds_all_locked_delivery_commands() {
        let body = PathBuf::from(r"C:\Users\demo\AppData\Local\OrcaDrop\inbox\ts\message.md");

        let new_chat = build_delivery_args(&DeliveryRequest {
            target: DeliveryTarget::BotNewChat {
                bot_name: "Lucid".to_string(),
            },
            subject: "微信截图".to_string(),
            body_file: body.clone(),
            sender: DEFAULT_SENDER_HANDLE.to_string(),
        });
        assert_eq!(
            new_chat,
            vec![
                "orchestration",
                "send",
                "--to",
                "bot:Lucid",
                "--chat",
                "new",
                "--type",
                "handoff",
                "--from",
                "orca-drop",
                "--subject",
                "微信截图",
                "--body-file",
                r"C:\Users\demo\AppData\Local\OrcaDrop\inbox\ts\message.md",
                "--json"
            ]
        );

        let home_chat = build_delivery_args(&DeliveryRequest {
            target: DeliveryTarget::BotHomeChat {
                bot_name: "Lucid".to_string(),
            },
            subject: "首页".to_string(),
            body_file: body.clone(),
            sender: String::new(),
        });
        assert!(!home_chat.contains(&"--chat".to_string()));
        assert!(home_chat.contains(&"--from".to_string()));
        assert!(home_chat.contains(&"orca-drop".to_string()));

        let existing = build_delivery_args(&DeliveryRequest {
            target: DeliveryTarget::BotExistingChat {
                bot_name: "Lucid".to_string(),
                chat_id: "chat-123".to_string(),
            },
            subject: "续聊".to_string(),
            body_file: body.clone(),
            sender: DEFAULT_SENDER_HANDLE.to_string(),
        });
        assert!(existing
            .windows(2)
            .any(|w| w[0] == "--chat" && w[1] == "chat-123"));

        let item_att = build_delivery_args(&DeliveryRequest {
            target: DeliveryTarget::BotItemAttachment {
                bot_name: "Lucid".to_string(),
                item_number: 3,
                files: vec![PathBuf::from(r"C:\tmp\img-01.png")],
            },
            subject: "附件".to_string(),
            body_file: body.clone(),
            sender: DEFAULT_SENDER_HANDLE.to_string(),
        });
        assert!(item_att.windows(2).any(|w| w[0] == "--item" && w[1] == "3"));
        assert!(item_att
            .windows(2)
            .any(|w| w[0] == "--file" && w[1] == r"C:\tmp\img-01.png"));

        let wt_agent = build_delivery_args(&DeliveryRequest {
            target: DeliveryTarget::WorktreeAgent {
                address: "orca_session_id:abc".to_string(),
            },
            subject: "排查".to_string(),
            body_file: body,
            sender: DEFAULT_SENDER_HANDLE.to_string(),
        });
        assert!(wt_agent
            .windows(2)
            .any(|w| w[0] == "--to" && w[1] == "orca_session_id:abc"));
    }

    #[test]
    fn parses_real_m2_bot_item_list_and_extracts_open_items() {
        let items_json = r#"{
          "id": "14597344-67aa-48c2-b71b-4369253fd096",
          "ok": true,
          "result": {
            "botId": "c2b51be7-16bf-42e6-88db-80917cf380ee",
            "botName": "Lucid",
            "items": [
              {
                "uid": "ab0f7f69-d009-444b-88f4-8cf40a6cb99f",
                "number": 3,
                "title": "开发 Windows 微信转发到 Orca 小工具",
                "description": "技术路线已定型：Rust + wry + Sparse Package",
                "status": "in_progress",
                "chat": {
                  "id": "ceb06ebb-f70a-4c22-b084-69515918c671",
                  "kind": "home",
                  "title": "Home"
                },
                "lastActivityAt": 1796880504734,
                "closedAt": null
              },
              {
                "uid": "closed-item",
                "number": 1,
                "title": "已关闭任务",
                "status": "done",
                "closedAt": 1796800000000
              }
            ]
          }
        }"#;

        let parsed: BotItemListResult = parse_envelope(items_json, "bot item list").unwrap();
        let entries = extract_bot_item_entries(&parsed);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].group, SessionGroup::BotItem);
        assert_eq!(entries[0].id, "bot:item:Lucid:3");
        assert!(entries[0].label.contains("Lucid / Item #3"));
        assert_eq!(entries[0].state.as_deref(), Some("in_progress"));
        assert_eq!(
            entries[0].target,
            DeliveryTarget::BotItemAttachment {
                bot_name: "Lucid".to_string(),
                item_number: 3,
                files: Vec::new(),
            }
        );
    }

    #[test]
    fn derives_subject_with_fallback_order() {
        assert_eq!(
            derive_subject(Some("  请修复按钮对齐\n细节"), &["微信内容".into()], 2),
            "请修复按钮对齐"
        );
        assert_eq!(
            derive_subject(None, &["第一行微信文本\n第二行".into()], 2),
            "第一行微信文本"
        );
        assert_eq!(derive_subject(None, &[], 3), "微信截图 (3 张)");
        assert_eq!(derive_subject(None, &[], 0), "来自 Orca Drop 的消息");
    }
}
