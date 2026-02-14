use crate::docsort::config::DocsortConfig;
use crate::Result;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

/// File stability record: tracks size + mtime across checks.
#[derive(Debug)]
struct FileStability {
    size: u64,
    modified: std::time::SystemTime,
    stable_count: u32,
    first_seen: Instant,
}

/// Watch the inbox directory for new files.
/// Performs stability checks (size+mtime unchanged x N) before emitting.
/// Sends stable file paths to the provided channel.
pub async fn watch_inbox(
    config: &DocsortConfig,
    tx: mpsc::Sender<PathBuf>,
) -> Result<()> {
    let inbox = config.inbox_dir();
    let stability_checks = config.stability_checks;
    let interval = Duration::from_secs(config.stability_interval_secs);

    // Process any files already in inbox at startup
    if let Ok(entries) = std::fs::read_dir(&inbox) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                info!(file = %path.display(), "Found existing file in inbox");
                if let Err(e) = tx.send(path).await {
                    warn!("Failed to send existing inbox file: {e}");
                }
            }
        }
    }

    let (notify_tx, mut notify_rx) = tokio::sync::mpsc::channel::<PathBuf>(100);

    // Spawn blocking watcher thread
    let inbox_clone = inbox.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Handle::current();
        let notify_tx = notify_tx;

        let mut watcher = notify::recommended_watcher(move |res: std::result::Result<Event, notify::Error>| {
            if let Ok(event) = res {
                match event.kind {
                    EventKind::Create(_) | EventKind::Modify(_) => {
                        for path in event.paths {
                            if path.is_file() {
                                let tx = notify_tx.clone();
                                let _ = rt.block_on(tx.send(path));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }).expect("Failed to create file watcher");

        watcher
            .watch(&inbox_clone, RecursiveMode::NonRecursive)
            .expect("Failed to watch inbox directory");

        info!(inbox = %inbox_clone.display(), "Inbox watcher started");

        // Keep thread alive
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    });

    // Stability check loop
    let mut pending: HashMap<PathBuf, FileStability> = HashMap::new();

    loop {
        // Check for new file notifications (non-blocking drain)
        loop {
            match notify_rx.try_recv() {
                Ok(path) => {
                    if !pending.contains_key(&path) {
                        if let Ok(meta) = std::fs::metadata(&path) {
                            pending.insert(
                                path.clone(),
                                FileStability {
                                    size: meta.len(),
                                    modified: meta.modified().unwrap_or(std::time::SystemTime::now()),
                                    stable_count: 0,
                                    first_seen: Instant::now(),
                                },
                            );
                            debug!(file = %path.display(), "New file detected, starting stability checks");
                        }
                    }
                }
                Err(_) => break,
            }
        }

        // Check stability of pending files
        let mut stable_files = Vec::new();
        let mut failed_files = Vec::new();

        for (path, stability) in pending.iter_mut() {
            if let Ok(meta) = std::fs::metadata(path) {
                let current_size = meta.len();
                let current_modified = meta.modified().unwrap_or(std::time::SystemTime::now());

                if current_size == stability.size && current_modified == stability.modified {
                    stability.stable_count += 1;
                    if stability.stable_count >= stability_checks {
                        stable_files.push(path.clone());
                    }
                } else {
                    // File changed, reset
                    stability.size = current_size;
                    stability.modified = current_modified;
                    stability.stable_count = 0;
                }
            } else {
                // File disappeared
                failed_files.push(path.clone());
            }

            // Timeout: if file has been pending for too long, fail it
            if stability.first_seen.elapsed() > Duration::from_secs(300) {
                warn!(file = %path.display(), "Stability timeout");
                failed_files.push(path.clone());
            }
        }

        for path in &failed_files {
            pending.remove(path);
        }

        for path in stable_files {
            pending.remove(&path);
            info!(file = %path.display(), "File is stable, sending to pipeline");
            if let Err(e) = tx.send(path).await {
                warn!("Failed to send stable file: {e}");
            }
        }

        tokio::time::sleep(interval).await;
    }
}
