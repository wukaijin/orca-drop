use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

pub const MAX_ZIP_ENTRIES: usize = 50;
pub const MAX_SINGLE_FILE_BYTES: usize = 50 * 1024 * 1024;
pub const MAX_TOTAL_EXTRACTED_BYTES: usize = 200 * 1024 * 1024;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Gif => "gif",
            ImageFormat::Bmp => "bmp",
        }
    }

    pub fn matches_extension(self, ext: &str) -> bool {
        let lower = ext.trim_start_matches('.').to_ascii_lowercase();
        match self {
            ImageFormat::Png => lower == "png",
            ImageFormat::Jpeg => lower == "jpg" || lower == "jpeg",
            ImageFormat::Webp => lower == "webp",
            ImageFormat::Gif => lower == "gif",
            ImageFormat::Bmp => lower == "bmp",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RawAttachment {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct RawPayload {
    pub source: String,
    pub user_note: Option<String>,
    pub texts: Vec<String>,
    pub attachments: Vec<RawAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedImageRecord {
    pub original_name: String,
    pub saved_name: String,
    pub abs_path: String,
    pub detected_format: ImageFormat,
    pub extension_repaired: bool,
    pub size_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxManifest {
    pub schema_version: u32,
    pub created_at: String,
    pub source: String,
    pub inbox_dir: String,
    pub message_md_path: String,
    pub user_note: Option<String>,
    pub texts: Vec<String>,
    pub images: Vec<SavedImageRecord>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PersistedInbox {
    pub inbox_dir: PathBuf,
    pub message_md_path: PathBuf,
    pub manifest_path: PathBuf,
    pub manifest: InboxManifest,
}

#[derive(Debug, Clone)]
pub struct RebuiltDelivery {
    pub message_md_path: PathBuf,
    pub kept_image_paths: Vec<PathBuf>,
    pub manifest: InboxManifest,
}

/// Rebuild `message.md` and `manifest.json` inside an existing persisted inbox using
/// the user's final note and the subset of retained image `saved_name`s.
pub fn rebuild_inbox_for_delivery(
    inbox: &PersistedInbox,
    user_note: Option<&str>,
    kept_saved_names: &[String],
) -> Result<RebuiltDelivery, String> {
    let kept_set: HashSet<&str> = kept_saved_names.iter().map(String::as_str).collect();
    let kept_images: Vec<SavedImageRecord> = inbox
        .manifest
        .images
        .iter()
        .filter(|img| kept_set.contains(img.saved_name.as_str()))
        .cloned()
        .collect();

    let clean_note = user_note
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let message_md =
        render_message_markdown(clean_note.as_deref(), &inbox.manifest.texts, &kept_images);
    fs::write(&inbox.message_md_path, message_md.as_bytes()).map_err(|e| {
        format!(
            "failed to update message.md '{}': {}",
            inbox.message_md_path.display(),
            e
        )
    })?;

    let mut updated_manifest = inbox.manifest.clone();
    updated_manifest.user_note = clean_note;
    updated_manifest.images = kept_images.clone();

    let manifest_json = serde_json::to_string_pretty(&updated_manifest)
        .map_err(|e| format!("failed to serialize updated manifest.json: {}", e))?;
    fs::write(&inbox.manifest_path, manifest_json.as_bytes()).map_err(|e| {
        format!(
            "failed to update manifest.json '{}': {}",
            inbox.manifest_path.display(),
            e
        )
    })?;

    let kept_image_paths = kept_images
        .into_iter()
        .map(|img| PathBuf::from(img.abs_path))
        .collect();

    Ok(RebuiltDelivery {
        message_md_path: inbox.message_md_path.clone(),
        kept_image_paths,
        manifest: updated_manifest,
    })
}

struct NormalizedImage {
    original_name: String,
    format: ImageFormat,
    extension_repaired: bool,
    bytes: Vec<u8>,
}

/// Detect image format strictly from file header magic bytes.
pub fn detect_image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some(ImageFormat::Png);
    }
    if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        return Some(ImageFormat::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(ImageFormat::Webp);
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if bytes.len() >= 2 && &bytes[..2] == b"BM" {
        return Some(ImageFormat::Bmp);
    }
    None
}

/// Detect ZIP archive signature (`PK\x03\x04`, empty archive `PK\x05\x06`, or spanned `PK\x07\x08`).
pub fn is_zip_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && bytes[0] == 0x50
        && bytes[1] == 0x4B
        && matches!(
            (bytes[2], bytes[3]),
            (0x03, 0x04) | (0x05, 0x06) | (0x07, 0x08)
        )
}

/// Validate a ZIP entry path against Zip Slip traversal, absolute paths, and Windows drive prefixes.
pub fn validate_archive_entry_path(raw_name: &str) -> Result<String, String> {
    if raw_name.is_empty() {
        return Err("empty archive entry name".to_string());
    }
    if raw_name.contains('\0') {
        return Err(format!("archive entry contains NUL byte: {:?}", raw_name));
    }
    if raw_name.starts_with('/') || raw_name.starts_with('\\') {
        return Err(format!("archive entry is absolute path: {}", raw_name));
    }
    let bytes = raw_name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!(
            "archive entry contains Windows drive prefix: {}",
            raw_name
        ));
    }

    let normalized = raw_name.replace('\\', "/");
    for segment in normalized.split('/') {
        if segment == ".." {
            return Err(format!(
                "archive entry attempts path traversal (Zip Slip): {}",
                raw_name
            ));
        }
    }

    Ok(normalized)
}

pub fn default_inbox_root() -> Result<PathBuf, String> {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        if !local_app_data.trim().is_empty() {
            return Ok(PathBuf::from(local_app_data).join("OrcaDrop").join("inbox"));
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        if !home.trim().is_empty() {
            return Ok(PathBuf::from(home)
                .join("AppData")
                .join("Local")
                .join("OrcaDrop")
                .join("inbox"));
        }
    }
    Err("unable to determine LOCALAPPDATA directory for OrcaDrop inbox".to_string())
}

pub fn load_attachment_from_path(path: &Path) -> Result<RawAttachment, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("failed to read attachment '{}': {}", path.display(), e))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("attachment")
        .to_string();
    Ok(RawAttachment { name, bytes })
}

pub fn process_and_persist(
    raw: RawPayload,
    base_inbox_dir: Option<&Path>,
) -> Result<PersistedInbox, String> {
    let inbox_root = match base_inbox_dir {
        Some(dir) => dir.to_path_buf(),
        None => default_inbox_root()?,
    };
    fs::create_dir_all(&inbox_root).map_err(|e| {
        format!(
            "failed to create inbox root '{}': {}",
            inbox_root.display(),
            e
        )
    })?;

    let mut texts: Vec<String> = Vec::new();
    let mut seen_texts: HashSet<String> = HashSet::new();
    let mut images: Vec<NormalizedImage> = Vec::new();
    let mut seen_image_keys: HashSet<(usize, u64)> = HashSet::new();
    let mut warnings: Vec<String> = Vec::new();

    for text in raw.texts {
        push_unique_text(&mut texts, &mut seen_texts, &text);
    }

    for attachment in raw.attachments {
        process_attachment(
            &attachment.name,
            &attachment.bytes,
            &mut texts,
            &mut seen_texts,
            &mut images,
            &mut seen_image_keys,
            &mut warnings,
        );
    }

    let user_note = raw
        .user_note
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let timestamp = current_local_timestamp();
    let final_dir = allocate_final_dir(&inbox_root, &timestamp);
    let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging_name = format!(".tmp-{}-{}-{}", timestamp, std::process::id(), seq);
    let staging_dir = inbox_root.join(staging_name);

    fs::create_dir_all(&staging_dir).map_err(|e| {
        format!(
            "failed to create staging directory '{}': {}",
            staging_dir.display(),
            e
        )
    })?;

    let write_result = (|| -> Result<InboxManifest, String> {
        let mut saved_images = Vec::with_capacity(images.len());
        for (idx, img) in images.iter().enumerate() {
            let saved_name = format!("img-{:02}.{}", idx + 1, img.format.extension());
            let staging_img_path = staging_dir.join(&saved_name);
            fs::write(&staging_img_path, &img.bytes).map_err(|e| {
                format!(
                    "failed to write image '{}': {}",
                    staging_img_path.display(),
                    e
                )
            })?;

            let final_img_path = final_dir.join(&saved_name);
            saved_images.push(SavedImageRecord {
                original_name: img.original_name.clone(),
                saved_name,
                abs_path: final_img_path.to_string_lossy().into_owned(),
                detected_format: img.format,
                extension_repaired: img.extension_repaired,
                size_bytes: img.bytes.len(),
            });
        }

        let message_md = render_message_markdown(user_note.as_deref(), &texts, &saved_images);
        let staging_md_path = staging_dir.join("message.md");
        fs::write(&staging_md_path, message_md.as_bytes()).map_err(|e| {
            format!(
                "failed to write message.md '{}': {}",
                staging_md_path.display(),
                e
            )
        })?;

        let final_md_path = final_dir.join("message.md");
        let manifest = InboxManifest {
            schema_version: 1,
            created_at: timestamp.clone(),
            source: raw.source,
            inbox_dir: final_dir.to_string_lossy().into_owned(),
            message_md_path: final_md_path.to_string_lossy().into_owned(),
            user_note,
            texts,
            images: saved_images,
            warnings,
        };

        let manifest_json = serde_json::to_string_pretty(&manifest)
            .map_err(|e| format!("failed to serialize manifest.json: {}", e))?;
        let staging_manifest_path = staging_dir.join("manifest.json");
        fs::write(&staging_manifest_path, manifest_json.as_bytes()).map_err(|e| {
            format!(
                "failed to write manifest.json '{}': {}",
                staging_manifest_path.display(),
                e
            )
        })?;

        Ok(manifest)
    })();

    let manifest = match write_result {
        Ok(m) => m,
        Err(err) => {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }
    };

    if let Err(err) = fs::rename(&staging_dir, &final_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(format!(
            "failed to atomically move staging dir '{}' to '{}': {}",
            staging_dir.display(),
            final_dir.display(),
            err
        ));
    }

    Ok(PersistedInbox {
        message_md_path: final_dir.join("message.md"),
        manifest_path: final_dir.join("manifest.json"),
        inbox_dir: final_dir,
        manifest,
    })
}

fn process_attachment(
    name: &str,
    bytes: &[u8],
    texts: &mut Vec<String>,
    seen_texts: &mut HashSet<String>,
    images: &mut Vec<NormalizedImage>,
    seen_image_keys: &mut HashSet<(usize, u64)>,
    warnings: &mut Vec<String>,
) {
    if bytes.is_empty() {
        warnings.push(format!("ignored empty attachment '{}'", name));
        return;
    }

    if is_zip_bytes(bytes) || has_extension(name, &["zip"]) {
        if let Err(err) = extract_zip_payload(
            name,
            bytes,
            texts,
            seen_texts,
            images,
            seen_image_keys,
            warnings,
        ) {
            warnings.push(format!("failed to unpack zip '{}': {}", name, err));
        }
        return;
    }

    if let Some(format) = detect_image_format(bytes) {
        push_unique_image(images, seen_image_keys, name, format, bytes.to_vec());
        return;
    }

    if has_extension(name, &["txt", "md"]) {
        match std::str::from_utf8(bytes) {
            Ok(s) => push_unique_text(texts, seen_texts, s),
            Err(_) => {
                let lossy = String::from_utf8_lossy(bytes);
                warnings.push(format!("decoded non-UTF-8 text file '{}' lossily", name));
                push_unique_text(texts, seen_texts, &lossy);
            }
        }
        return;
    }

    warnings.push(format!(
        "skipped unsupported attachment '{}' ({} bytes)",
        name,
        bytes.len()
    ));
}

fn extract_zip_payload(
    zip_name: &str,
    bytes: &[u8],
    texts: &mut Vec<String>,
    seen_texts: &mut HashSet<String>,
    images: &mut Vec<NormalizedImage>,
    seen_image_keys: &mut HashSet<(usize, u64)>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let reader = Cursor::new(bytes);
    let mut archive = ZipArchive::new(reader).map_err(|e| format!("invalid zip archive: {}", e))?;

    let mut extracted_files = 0usize;
    let mut total_bytes = 0usize;

    for idx in 0..archive.len() {
        let entry = archive
            .by_index(idx)
            .map_err(|e| format!("failed reading zip entry #{}: {}", idx, e))?;

        let raw_entry_name = entry.name().to_string();
        if let Err(err) = validate_archive_entry_path(&raw_entry_name) {
            warnings.push(format!(
                "blocked unsafe zip entry in '{}': {}",
                zip_name, err
            ));
            continue;
        }
        if entry.enclosed_name().is_none() {
            warnings.push(format!(
                "blocked non-enclosed zip entry '{}' in '{}'",
                raw_entry_name, zip_name
            ));
            continue;
        }
        if entry.is_dir() || raw_entry_name.ends_with('/') || raw_entry_name.ends_with('\\') {
            continue;
        }

        if extracted_files >= MAX_ZIP_ENTRIES {
            warnings.push(format!(
                "zip '{}' exceeded max entry limit ({}); remaining entries skipped",
                zip_name, MAX_ZIP_ENTRIES
            ));
            break;
        }

        let mut buf = Vec::new();
        let mut limited = entry.take((MAX_SINGLE_FILE_BYTES + 1) as u64);
        limited
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed decompressing '{}': {}", raw_entry_name, e))?;

        if buf.len() > MAX_SINGLE_FILE_BYTES {
            warnings.push(format!(
                "skipped oversized zip entry '{}' (> {} bytes)",
                raw_entry_name, MAX_SINGLE_FILE_BYTES
            ));
            continue;
        }
        if total_bytes.saturating_add(buf.len()) > MAX_TOTAL_EXTRACTED_BYTES {
            warnings.push(format!(
                "zip '{}' exceeded total extracted byte limit ({}); remaining entries skipped",
                zip_name, MAX_TOTAL_EXTRACTED_BYTES
            ));
            break;
        }

        extracted_files += 1;
        total_bytes += buf.len();

        let base_name = raw_entry_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&raw_entry_name);

        if let Some(format) = detect_image_format(&buf) {
            push_unique_image(images, seen_image_keys, base_name, format, buf);
        } else if has_extension(base_name, &["txt", "md"]) {
            match std::str::from_utf8(&buf) {
                Ok(s) => push_unique_text(texts, seen_texts, s),
                Err(_) => {
                    let lossy = String::from_utf8_lossy(&buf);
                    warnings.push(format!(
                        "decoded non-UTF-8 zip text entry '{}' lossily",
                        raw_entry_name
                    ));
                    push_unique_text(texts, seen_texts, &lossy);
                }
            }
        } else {
            warnings.push(format!(
                "skipped unsupported zip entry '{}' ({} bytes)",
                raw_entry_name,
                buf.len()
            ));
        }
    }

    Ok(())
}

fn push_unique_text(texts: &mut Vec<String>, seen: &mut HashSet<String>, raw: &str) {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim();
    if trimmed.is_empty() {
        return;
    }
    let normalized = trimmed.replace("\r\n", "\n");
    if seen.insert(normalized.clone()) {
        texts.push(normalized);
    }
}

fn push_unique_image(
    images: &mut Vec<NormalizedImage>,
    seen: &mut HashSet<(usize, u64)>,
    original_name: &str,
    format: ImageFormat,
    bytes: Vec<u8>,
) {
    let dedup_key = (bytes.len(), fnv1a_64(&bytes));
    if !seen.insert(dedup_key) {
        return;
    }

    let original_ext = Path::new(original_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let extension_repaired = !format.matches_extension(original_ext);

    images.push(NormalizedImage {
        original_name: original_name.to_string(),
        format,
        extension_repaired,
        bytes,
    });
}

fn has_extension(name: &str, candidates: &[&str]) -> bool {
    let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    candidates.iter().any(|c| ext.eq_ignore_ascii_case(c))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn allocate_final_dir(root: &Path, timestamp: &str) -> PathBuf {
    let primary = root.join(timestamp);
    if !primary.exists() {
        return primary;
    }
    for n in 1u32..1000 {
        let candidate = root.join(format!("{}-{:02}", timestamp, n));
        if !candidate.exists() {
            return candidate;
        }
    }
    root.join(format!("{}-{}", timestamp, std::process::id()))
}

pub fn render_message_markdown(
    user_note: Option<&str>,
    texts: &[String],
    images: &[SavedImageRecord],
) -> String {
    let mut sections: Vec<String> = Vec::new();

    if let Some(note) = user_note {
        let trimmed = note.trim();
        if !trimmed.is_empty() {
            sections.push(format!("## 用户附言\n\n{}", trimmed));
        }
    }

    if !texts.is_empty() {
        let combined = texts.join("\n\n---\n\n");
        sections.push(format!("## 来自微信的文本内容\n\n{}", combined));
    }

    if !images.is_empty() {
        let mut lines = Vec::with_capacity(images.len() + 2);
        lines.push(format!("## 附件截图（共 {} 张）", images.len()));
        lines.push(String::new());
        for (idx, img) in images.iter().enumerate() {
            lines.push(format!("{}. `{}`", idx + 1, img.abs_path));
        }
        sections.push(lines.join("\n"));
    }

    if sections.is_empty() {
        return "（无文本或图片载荷）\n".to_string();
    }

    let mut out = sections.join("\n\n");
    out.push('\n');
    out
}

#[cfg(windows)]
pub fn current_local_timestamp() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

#[cfg(not(windows))]
pub fn current_local_timestamp() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("utc-{}-{:03}", dur.as_secs(), dur.subsec_millis())
}

#[allow(dead_code)]
fn _unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn sample_png() -> Vec<u8> {
        vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x01]
    }

    fn sample_jpeg() -> Vec<u8> {
        vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46]
    }

    fn sample_webp() -> Vec<u8> {
        b"RIFF\x24\x00\x00\x00WEBPVP8 ".to_vec()
    }

    fn sample_gif() -> Vec<u8> {
        b"GIF89a\x01\x00\x01\x00".to_vec()
    }

    fn unique_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orca-drop-test-{}-{}-{}",
            tag,
            std::process::id(),
            STAGING_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn detects_all_supported_image_magic_bytes() {
        assert_eq!(detect_image_format(&sample_png()), Some(ImageFormat::Png));
        assert_eq!(detect_image_format(&sample_jpeg()), Some(ImageFormat::Jpeg));
        assert_eq!(detect_image_format(&sample_webp()), Some(ImageFormat::Webp));
        assert_eq!(detect_image_format(&sample_gif()), Some(ImageFormat::Gif));
        assert_eq!(detect_image_format(b"BM\x00\x00"), Some(ImageFormat::Bmp));
        assert_eq!(detect_image_format(b"hello world"), None);
    }

    #[test]
    fn validates_archive_entry_paths_against_zip_slip() {
        assert!(validate_archive_entry_path("chat.txt").is_ok());
        assert!(validate_archive_entry_path("media/001.png").is_ok());
        assert!(validate_archive_entry_path("../escape.png").is_err());
        assert!(validate_archive_entry_path("a/../../escape.png").is_err());
        assert!(validate_archive_entry_path("/etc/passwd").is_err());
        assert!(validate_archive_entry_path("\\Windows\\win.ini").is_err());
        assert!(validate_archive_entry_path("C:\\evil.png").is_err());
    }

    #[test]
    fn persists_text_and_repairs_missing_or_mismatched_image_extensions() {
        let root = unique_test_dir("text-img");
        let raw = RawPayload {
            source: "test".to_string(),
            user_note: Some("请帮忙看下这两个截图".to_string()),
            texts: vec!["\u{FEFF}微信文本第一行\r\n第二行".to_string()],
            attachments: vec![
                RawAttachment {
                    name: "no_ext_image".to_string(),
                    bytes: sample_jpeg(),
                },
                RawAttachment {
                    name: "wrong_ext.png".to_string(),
                    bytes: sample_webp(),
                },
                // Duplicate of first image (e.g. StorageItems + Bitmap overlap) should be deduplicated
                RawAttachment {
                    name: "bitmap.bmp".to_string(),
                    bytes: sample_jpeg(),
                },
            ],
        };

        let persisted = process_and_persist(raw, Some(&root)).expect("persist payload");
        assert!(persisted.inbox_dir.exists());
        assert!(persisted.message_md_path.exists());
        assert!(persisted.manifest_path.exists());

        assert_eq!(persisted.manifest.images.len(), 2);
        assert_eq!(persisted.manifest.images[0].saved_name, "img-01.jpg");
        assert!(persisted.manifest.images[0].extension_repaired);
        assert_eq!(persisted.manifest.images[1].saved_name, "img-02.webp");
        assert!(persisted.manifest.images[1].extension_repaired);

        let md = fs::read_to_string(&persisted.message_md_path).expect("read message.md");
        assert!(md.contains("## 用户附言"));
        assert!(md.contains("请帮忙看下这两个截图"));
        assert!(md.contains("## 来自微信的文本内容"));
        assert!(md.contains("微信文本第一行\n第二行"));
        assert!(!md.contains('\u{FEFF}'));
        assert!(md.contains("## 附件截图（共 2 张）"));
        assert!(md.contains("img-01.jpg"));
        assert!(md.contains("img-02.webp"));

        // Ensure no staging temp dir remains
        let leftovers: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unpacks_wechat_merged_zip_and_blocks_zip_slip() {
        let root = unique_test_dir("zip-slip");

        let mut zip_buf = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut zip_buf);
            let opts = SimpleFileOptions::default();

            writer.start_file("聊天记录.txt", opts).unwrap();
            writer
                .write_all("张三: 登录按钮被截断了\n李四: 附上截图".as_bytes())
                .unwrap();

            writer.start_file("media/001", opts).unwrap();
            writer.write_all(&sample_png()).unwrap();

            writer.start_file("media/002.png", opts).unwrap();
            writer.write_all(&sample_jpeg()).unwrap();

            writer.start_file("media/003.gif", opts).unwrap();
            writer.write_all(&sample_gif()).unwrap();

            // Malicious Zip Slip entries must be blocked without failing legitimate entries
            writer.start_file("../../evil.png", opts).unwrap();
            writer.write_all(&sample_webp()).unwrap();

            writer.start_file("C:\\Windows\\evil.txt", opts).unwrap();
            writer.write_all(b"evil").unwrap();

            writer.finish().unwrap();
        }

        let raw = RawPayload {
            source: "simulate-zip".to_string(),
            user_note: None,
            texts: Vec::new(),
            attachments: vec![RawAttachment {
                name: "wechat_merged.zip".to_string(),
                bytes: zip_buf.into_inner(),
            }],
        };

        let persisted = process_and_persist(raw, Some(&root)).expect("persist zip");
        assert_eq!(persisted.manifest.texts.len(), 1);
        assert!(persisted.manifest.texts[0].contains("登录按钮被截断了"));
        assert_eq!(persisted.manifest.images.len(), 3);
        assert_eq!(persisted.manifest.images[0].saved_name, "img-01.png");
        assert!(persisted.manifest.images[0].extension_repaired);
        assert_eq!(persisted.manifest.images[1].saved_name, "img-02.jpg");
        assert!(persisted.manifest.images[1].extension_repaired);
        assert_eq!(persisted.manifest.images[2].saved_name, "img-03.gif");
        assert!(!persisted.manifest.images[2].extension_repaired);

        assert!(persisted
            .manifest
            .warnings
            .iter()
            .any(|w| w.contains("Zip Slip") || w.contains("unsafe")));
        assert!(persisted
            .manifest
            .warnings
            .iter()
            .any(|w| w.contains("drive prefix")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rebuilds_message_md_and_manifest_after_removing_images() {
        let root = unique_test_dir("rebuild");
        let raw = RawPayload {
            source: "test".to_string(),
            user_note: None,
            texts: vec!["来自微信的报错信息".to_string()],
            attachments: vec![
                RawAttachment {
                    name: "a.png".to_string(),
                    bytes: sample_png(),
                },
                RawAttachment {
                    name: "b.jpg".to_string(),
                    bytes: sample_jpeg(),
                },
                RawAttachment {
                    name: "c.webp".to_string(),
                    bytes: sample_webp(),
                },
            ],
        };

        let persisted = process_and_persist(raw, Some(&root)).expect("persist initial");
        assert_eq!(persisted.manifest.images.len(), 3);

        // User removes img-02.jpg and adds a note
        let rebuilt = rebuild_inbox_for_delivery(
            &persisted,
            Some("只保留第一和第三张截图"),
            &["img-01.png".to_string(), "img-03.webp".to_string()],
        )
        .expect("rebuild delivery");

        assert_eq!(rebuilt.kept_image_paths.len(), 2);
        assert_eq!(rebuilt.manifest.images.len(), 2);
        assert_eq!(rebuilt.manifest.images[0].saved_name, "img-01.png");
        assert_eq!(rebuilt.manifest.images[1].saved_name, "img-03.webp");
        assert_eq!(
            rebuilt.manifest.user_note.as_deref(),
            Some("只保留第一和第三张截图")
        );

        let md = fs::read_to_string(&rebuilt.message_md_path).expect("read rebuilt md");
        assert!(md.contains("## 用户附言"));
        assert!(md.contains("只保留第一和第三张截图"));
        assert!(md.contains("## 附件截图（共 2 张）"));
        assert!(md.contains("img-01.png"));
        assert!(md.contains("img-03.webp"));
        assert!(!md.contains("img-02.jpg"));

        let saved_manifest: InboxManifest = serde_json::from_str(
            &fs::read_to_string(&persisted.manifest_path).expect("read manifest"),
        )
        .expect("parse manifest");
        assert_eq!(saved_manifest.images.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }
}
