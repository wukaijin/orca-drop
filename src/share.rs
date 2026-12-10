use crate::payload::{RawAttachment, RawPayload};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug)]
pub enum ShareCaptureOutcome {
    Captured(RawPayload),
    NotShareTarget(String),
}

/// Append a timestamped diagnostic line to `%LOCALAPPDATA%\OrcaDrop\logs\orca-drop.log`.
pub fn log_line(message: &str) {
    let Some(log_path) = default_log_path() else {
        return;
    };
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let ts = crate::payload::current_local_timestamp();
        let _ = writeln!(file, "[{}] {}", ts, message);
    }
}

pub fn default_log_path() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.is_empty())?;
    Some(
        PathBuf::from(base)
            .join("OrcaDrop")
            .join("logs")
            .join("orca-drop.log"),
    )
}

#[cfg(windows)]
pub fn capture_share_target() -> Result<ShareCaptureOutcome, String> {
    use windows::core::{Interface, HSTRING};
    use windows::ApplicationModel::Activation::{ActivationKind, ShareTargetActivatedEventArgs};
    use windows::ApplicationModel::AppInstance;
    use windows::ApplicationModel::DataTransfer::StandardDataFormats;
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, IRandomAccessStreamWithContentType};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

    struct WinRtGuard {
        should_uninit: bool,
    }
    impl Drop for WinRtGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    RoUninitialize();
                }
            }
        }
    }

    let should_uninit = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        Ok(()) => true,
        Err(err) if err.code() == RPC_E_CHANGED_MODE => {
            log_line("WinRT already initialized on thread with a different apartment mode");
            false
        }
        Err(err) => {
            let msg = format!("RoInitialize failed: {}", err);
            log_line(&msg);
            return Err(msg);
        }
    };
    let _guard = WinRtGuard { should_uninit };

    let activated = match AppInstance::GetActivatedEventArgs() {
        Ok(args) => args,
        Err(err) => {
            let msg = format!(
                "no WinRT activation args available (likely launched outside Sparse Package): {}",
                err
            );
            log_line(&msg);
            return Ok(ShareCaptureOutcome::NotShareTarget(msg));
        }
    };

    let kind = activated
        .Kind()
        .map_err(|e| format!("failed to query ActivationKind: {}", e))?;

    if kind != ActivationKind::ShareTarget {
        let msg = format!("activation kind is {:?}, not ShareTarget", kind);
        log_line(&msg);
        return Ok(ShareCaptureOutcome::NotShareTarget(msg));
    }

    let share_args: ShareTargetActivatedEventArgs = activated
        .cast()
        .map_err(|e| format!("failed to cast to ShareTargetActivatedEventArgs: {}", e))?;
    let share_op = share_args
        .ShareOperation()
        .map_err(|e| format!("failed to obtain ShareOperation: {}", e))?;

    let _ = share_op.ReportStarted();
    log_line("ShareTarget activation started");

    let extraction = (|| -> Result<RawPayload, String> {
        let data = share_op
            .Data()
            .map_err(|e| format!("ShareOperation::Data failed: {}", e))?;

        let mut texts: Vec<String> = Vec::new();
        let mut attachments: Vec<RawAttachment> = Vec::new();

        // 1. Extract plain Text
        let text_fmt = StandardDataFormats::Text()
            .map_err(|e| format!("StandardDataFormats::Text failed: {}", e))?;
        if data.Contains(&text_fmt).unwrap_or(false) {
            match data.GetTextAsync().and_then(|op| op.get()) {
                Ok(hstr) => {
                    let text = hstr.to_string_lossy();
                    log_line(&format!("captured Text ({} bytes)", text.len()));
                    texts.push(text);
                }
                Err(err) => {
                    log_line(&format!("warning: GetTextAsync failed: {}", err));
                }
            }
        }

        // 2. Extract StorageItems (single/multiple images, text files, or WeChat merged-forward ZIP)
        let items_fmt = StandardDataFormats::StorageItems()
            .map_err(|e| format!("StandardDataFormats::StorageItems failed: {}", e))?;
        if data.Contains(&items_fmt).unwrap_or(false) {
            match data.GetStorageItemsAsync().and_then(|op| op.get()) {
                Ok(items) => {
                    let count = items.Size().unwrap_or(0);
                    log_line(&format!("captured StorageItems ({} items)", count));
                    for idx in 0..count {
                        let Ok(item) = items.GetAt(idx) else {
                            continue;
                        };
                        let Ok(file) = item.cast::<StorageFile>() else {
                            log_line(&format!(
                                "warning: StorageItem #{} is not a StorageFile; skipped",
                                idx
                            ));
                            continue;
                        };
                        let name = file
                            .Name()
                            .map(|n| n.to_string_lossy())
                            .unwrap_or_else(|_| format!("item-{}", idx + 1));

                        let direct_bytes = file
                            .Path()
                            .ok()
                            .map(|p| p.to_string_lossy())
                            .filter(|p| !p.is_empty())
                            .and_then(|p| fs::read(&p).ok());

                        let bytes = match direct_bytes {
                            Some(b) => Ok(b),
                            None => file
                                .OpenReadAsync()
                                .and_then(|op| op.get())
                                .and_then(|stream| read_random_access_stream(&stream))
                                .map_err(|e| e.to_string()),
                        };

                        match bytes {
                            Ok(b) => {
                                log_line(&format!(
                                    "read StorageFile '{}' ({} bytes)",
                                    name,
                                    b.len()
                                ));
                                attachments.push(RawAttachment { name, bytes: b });
                            }
                            Err(err) => {
                                log_line(&format!(
                                    "warning: failed reading StorageFile '{}': {}",
                                    name, err
                                ));
                            }
                        }
                    }
                }
                Err(err) => {
                    log_line(&format!("warning: GetStorageItemsAsync failed: {}", err));
                }
            }
        }

        // 3. Extract Bitmap (clipboard/screenshot stream; duplicates with StorageItems are deduped in payload.rs)
        let bitmap_fmt = StandardDataFormats::Bitmap()
            .map_err(|e| format!("StandardDataFormats::Bitmap failed: {}", e))?;
        if data.Contains(&bitmap_fmt).unwrap_or(false) {
            match data
                .GetBitmapAsync()
                .and_then(|op| op.get())
                .and_then(|stream_ref| stream_ref.OpenReadAsync())
                .and_then(|op| op.get())
                .and_then(|stream| read_random_access_stream(&stream))
            {
                Ok(bytes) => {
                    log_line(&format!("captured Bitmap ({} bytes)", bytes.len()));
                    attachments.push(RawAttachment {
                        name: "shared-bitmap".to_string(),
                        bytes,
                    });
                }
                Err(err) => {
                    log_line(&format!("warning: GetBitmapAsync failed: {}", err));
                }
            }
        }

        Ok(RawPayload {
            source: "winrt-share-target".to_string(),
            user_note: None,
            texts,
            attachments,
        })
    })();

    fn read_random_access_stream(
        stream: &IRandomAccessStreamWithContentType,
    ) -> windows::core::Result<Vec<u8>> {
        let size = stream.Size()?;
        let cap = usize::try_from(size).unwrap_or(0);
        if cap == 0 {
            return Ok(Vec::new());
        }
        let max_bytes = crate::payload::MAX_SINGLE_FILE_BYTES;
        let to_read = cap.min(max_bytes);
        let reader = DataReader::CreateDataReader(stream)?;
        let loaded = reader.LoadAsync(to_read as u32)?.get()? as usize;
        let mut buf = vec![0u8; loaded];
        if loaded > 0 {
            reader.ReadBytes(&mut buf)?;
        }
        let _ = reader.Close();
        Ok(buf)
    }

    match extraction {
        Ok(payload) => {
            let _ = share_op.ReportDataRetrieved();
            let _ = share_op.ReportCompleted();
            log_line("ShareOperation::ReportCompleted called");
            Ok(ShareCaptureOutcome::Captured(payload))
        }
        Err(err) => {
            log_line(&format!("ShareTarget extraction failed: {}", err));
            let _ = share_op.ReportError(&HSTRING::from(err.as_str()));
            Err(err)
        }
    }
}

#[cfg(not(windows))]
pub fn capture_share_target() -> Result<ShareCaptureOutcome, String> {
    Ok(ShareCaptureOutcome::NotShareTarget(
        "WinRT ShareTarget is only available on Windows".to_string(),
    ))
}
