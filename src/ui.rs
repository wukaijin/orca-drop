use crate::config::{load_config, save_config};
use crate::notify::show_delivery_toast;
use crate::orca::{
    derive_subject, DeliveryRequest, DeliveryTarget, DiscoveryReport, OrcaClient, SessionEntry,
    DEFAULT_SENDER_HANDLE,
};
use crate::payload::{rebuild_inbox_for_delivery, ImageFormat, PersistedInbox, SavedImageRecord};
use crate::share::log_line;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::http::{header::CONTENT_TYPE, Response, StatusCode};
use wry::{WebContext, WebViewBuilder};

const INDEX_HTML: &str = include_str!("ui_assets/index.html");
const STYLE_CSS: &str = include_str!("ui_assets/style.css");
const APP_JS: &str = include_str!("ui_assets/app.js");

const WINDOW_WIDTH: f64 = 500.0;
const WINDOW_HEIGHT: f64 = 480.0;

#[derive(Debug, Clone)]
pub struct OverlayLaunchOptions {
    pub smoke_ui_ms: Option<u64>,
    pub cleanup_dir: Option<PathBuf>,
}

#[derive(Debug)]
enum UserEvent {
    UiReady,
    RefreshSessions,
    SessionsReady(DiscoveryReport),
    Submit {
        target_id: String,
        user_note: String,
        kept_images: Vec<String>,
    },
    DeliverySucceeded,
    DeliveryFailed(String),
    Cancel,
    SmokeExit,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IpcMessage {
    Ready,
    RefreshSessions,
    Submit {
        target_id: String,
        user_note: String,
        kept_images: Vec<String>,
    },
    Cancel,
}

#[derive(Debug, Serialize)]
struct InitPayload<'a> {
    source: &'a str,
    user_note: Option<&'a str>,
    texts: &'a [String],
    images: &'a [SavedImageRecord],
    last_target_id: Option<String>,
}

pub fn run_overlay(inbox: PersistedInbox, opts: OverlayLaunchOptions) -> Result<(), String> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Orca Drop")
        .with_inner_size(LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT))
        .with_min_inner_size(LogicalSize::new(420.0, 360.0))
        .with_maximizable(false)
        .with_always_on_top(true)
        .build(&event_loop)
        .map_err(|e| format!("failed to create overlay window: {}", e))?;

    if let Some(monitor) = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
    {
        let scale = monitor.scale_factor();
        let mon_pos = monitor.position();
        let mon_size = monitor.size();
        let win_w = (WINDOW_WIDTH * scale) as i32;
        let win_h = (WINDOW_HEIGHT * scale) as i32;
        let x = mon_pos.x + ((mon_size.width as i32 - win_w) / 2).max(0);
        let y = mon_pos.y + ((mon_size.height as i32 - win_h) / 2).max(0);
        window.set_outer_position(PhysicalPosition::new(x, y));
    }

    let image_map = Arc::new(build_image_lookup(&inbox.manifest.images));
    let image_map_proto = Arc::clone(&image_map);

    let ipc_proxy = proxy.clone();
    let webview_data_dir = default_webview_data_dir();
    let mut web_context = WebContext::new(webview_data_dir);

    let webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_custom_protocol("orcadrop".to_string(), move |_id, request| {
            handle_custom_protocol(request.uri().path(), &image_map_proto)
        })
        .with_ipc_handler(move |req| {
            let body = req.body();
            match serde_json::from_str::<IpcMessage>(body) {
                Ok(IpcMessage::Ready) => {
                    let _ = ipc_proxy.send_event(UserEvent::UiReady);
                }
                Ok(IpcMessage::RefreshSessions) => {
                    let _ = ipc_proxy.send_event(UserEvent::RefreshSessions);
                }
                Ok(IpcMessage::Submit {
                    target_id,
                    user_note,
                    kept_images,
                }) => {
                    let _ = ipc_proxy.send_event(UserEvent::Submit {
                        target_id,
                        user_note,
                        kept_images,
                    });
                }
                Ok(IpcMessage::Cancel) => {
                    let _ = ipc_proxy.send_event(UserEvent::Cancel);
                }
                Err(err) => {
                    log_line(&format!("ignored malformed UI IPC message: {}", err));
                }
            }
        })
        .with_url("http://orcadrop.localhost/")
        .build(&window)
        .map_err(|e| format!("failed to initialize WebView2 overlay: {}", e))?;

    window.set_focus();
    let _ = webview.focus();

    // Start async session discovery immediately without blocking window display.
    spawn_session_discovery(proxy.clone());

    if let Some(ms) = opts.smoke_ui_ms {
        let smoke_proxy = proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            let _ = smoke_proxy.send_event(UserEvent::SmokeExit);
        });
    }

    let mut ui_ready = false;
    let mut cached_sessions: Option<DiscoveryReport> = None;
    let config = load_config(None);
    let cleanup_dir = opts.cleanup_dir;
    let smoke_ms_log = opts.smoke_ui_ms;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if let Some(ref dir) = cleanup_dir {
                    let _ = fs::remove_dir_all(dir);
                }
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(user_event) => match user_event {
                UserEvent::UiReady => {
                    ui_ready = true;
                    let init = InitPayload {
                        source: &inbox.manifest.source,
                        user_note: inbox.manifest.user_note.as_deref(),
                        texts: &inbox.manifest.texts,
                        images: &inbox.manifest.images,
                        last_target_id: config.last_target_id.clone(),
                    };
                    if let Ok(json) = serde_json::to_string(&init) {
                        let script =
                            format!("window.__orcaDrop && window.__orcaDrop.onInit({});", json);
                        let _ = webview.evaluate_script(&script);
                    }
                    if let Some(ref report) = cached_sessions {
                        push_sessions_to_webview(&webview, report);
                    }
                    let _ = webview.focus();
                }
                UserEvent::RefreshSessions => {
                    spawn_session_discovery(proxy.clone());
                }
                UserEvent::SessionsReady(report) => {
                    if ui_ready {
                        push_sessions_to_webview(&webview, &report);
                    }
                    cached_sessions = Some(report);
                }
                UserEvent::Submit {
                    target_id,
                    user_note,
                    kept_images,
                } => {
                    let selected = cached_sessions
                        .as_ref()
                        .and_then(|r| find_entry_by_id(r, &target_id))
                        .cloned();

                    let Some(entry) = selected else {
                        push_error_to_webview(&webview, "选中的目标会话已失效，请刷新列表后重试。");
                        return;
                    };

                    let inbox_clone = inbox.clone();
                    let submit_proxy = proxy.clone();
                    std::thread::spawn(move || {
                        let outcome =
                            execute_delivery(&inbox_clone, &entry, &user_note, &kept_images);
                        match outcome {
                            Ok(()) => {
                                let _ = submit_proxy.send_event(UserEvent::DeliverySucceeded);
                            }
                            Err(err) => {
                                let _ = submit_proxy.send_event(UserEvent::DeliveryFailed(err));
                            }
                        }
                    });
                }
                UserEvent::DeliverySucceeded | UserEvent::Cancel => {
                    if let Some(ref dir) = cleanup_dir {
                        let _ = fs::remove_dir_all(dir);
                    }
                    *control_flow = ControlFlow::Exit;
                }
                UserEvent::SmokeExit => {
                    if let Some(ref dir) = cleanup_dir {
                        let _ = fs::remove_dir_all(dir);
                    }
                    if let Some(ms) = smoke_ms_log {
                        println!(
                            "UI smoke test passed (WebView2 initialized and exited cleanly after {} ms).",
                            ms
                        );
                    }
                    *control_flow = ControlFlow::Exit;
                }
                UserEvent::DeliveryFailed(err) => {
                    push_error_to_webview(&webview, &err);
                }
            },
            _ => {}
        }
    });
}

fn spawn_session_discovery(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let client = OrcaClient::detect();
        let report = client.discover_sessions();
        let _ = proxy.send_event(UserEvent::SessionsReady(report));
    });
}

fn execute_delivery(
    inbox: &PersistedInbox,
    entry: &SessionEntry,
    user_note: &str,
    kept_images: &[String],
) -> Result<(), String> {
    let rebuilt = rebuild_inbox_for_delivery(inbox, Some(user_note), kept_images)?;

    let target = match &entry.target {
        DeliveryTarget::BotItemAttachment {
            bot_name,
            item_number,
            ..
        } => DeliveryTarget::BotItemAttachment {
            bot_name: bot_name.clone(),
            item_number: *item_number,
            files: rebuilt.kept_image_paths.clone(),
        },
        other => other.clone(),
    };

    let subject = derive_subject(
        rebuilt.manifest.user_note.as_deref(),
        &rebuilt.manifest.texts,
        rebuilt.manifest.images.len(),
    );

    let request = DeliveryRequest {
        target,
        subject,
        body_file: rebuilt.message_md_path,
        sender: DEFAULT_SENDER_HANDLE.to_string(),
    };

    let client = OrcaClient::detect();
    client.deliver(&request)?;

    let mut cfg = load_config(None);
    cfg.last_target_id = Some(entry.id.clone());
    if let Err(err) = save_config(&cfg, None) {
        log_line(&format!("warning: failed to persist config.json: {}", err));
    }

    log_line(&format!(
        "delivered payload to '{}' ({})",
        entry.label, entry.id
    ));
    show_delivery_toast(&entry.label);
    Ok(())
}

fn find_entry_by_id<'a>(report: &'a DiscoveryReport, id: &str) -> Option<&'a SessionEntry> {
    report
        .new_bot_sessions
        .iter()
        .chain(report.bot_sessions.iter())
        .chain(report.bot_items.iter())
        .chain(report.worktree_agents.iter())
        .find(|e| e.id == id)
}

fn push_sessions_to_webview(webview: &wry::WebView, report: &DiscoveryReport) {
    if let Ok(json) = serde_json::to_string(report) {
        let script = format!(
            "window.__orcaDrop && window.__orcaDrop.onSessions({});",
            json
        );
        let _ = webview.evaluate_script(&script);
    }
}

fn push_error_to_webview(webview: &wry::WebView, message: &str) {
    if let Ok(json) = serde_json::to_string(message) {
        let script = format!(
            "window.__orcaDrop && window.__orcaDrop.onDeliverError({});",
            json
        );
        let _ = webview.evaluate_script(&script);
    }
}

fn build_image_lookup(images: &[SavedImageRecord]) -> HashMap<String, (PathBuf, ImageFormat)> {
    images
        .iter()
        .map(|img| {
            (
                img.saved_name.clone(),
                (PathBuf::from(&img.abs_path), img.detected_format),
            )
        })
        .collect()
}

fn handle_custom_protocol(
    raw_path: &str,
    image_map: &HashMap<String, (PathBuf, ImageFormat)>,
) -> Response<Cow<'static, [u8]>> {
    match raw_path {
        "/" | "/index.html" => text_response("text/html; charset=utf-8", INDEX_HTML.as_bytes()),
        "/style.css" => text_response("text/css; charset=utf-8", STYLE_CSS.as_bytes()),
        "/app.js" => text_response("application/javascript; charset=utf-8", APP_JS.as_bytes()),
        path if path.starts_with("/image/") => {
            let name = path.trim_start_matches("/image/");
            if let Some((abs_path, fmt)) = image_map.get(name) {
                if let Ok(bytes) = fs::read(abs_path) {
                    let mime = match fmt {
                        ImageFormat::Png => "image/png",
                        ImageFormat::Jpeg => "image/jpeg",
                        ImageFormat::Webp => "image/webp",
                        ImageFormat::Gif => "image/gif",
                        ImageFormat::Bmp => "image/bmp",
                    };
                    return Response::builder()
                        .status(StatusCode::OK)
                        .header(CONTENT_TYPE, mime)
                        .body(Cow::Owned(bytes))
                        .unwrap_or_else(|_| empty_status(StatusCode::INTERNAL_SERVER_ERROR));
                }
            }
            empty_status(StatusCode::NOT_FOUND)
        }
        _ => empty_status(StatusCode::NOT_FOUND),
    }
}

fn text_response(mime: &str, body: &'static [u8]) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, mime)
        .body(Cow::Borrowed(body))
        .unwrap_or_else(|_| empty_status(StatusCode::INTERNAL_SERVER_ERROR))
}

fn empty_status(status: StatusCode) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .body(Cow::Borrowed(&[][..]))
        .expect("build empty response")
}

fn default_webview_data_dir() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.trim().is_empty())?;
    let dir = PathBuf::from(base).join("OrcaDrop").join("webview2");
    let _ = fs::create_dir_all(&dir);
    Some(dir)
}
