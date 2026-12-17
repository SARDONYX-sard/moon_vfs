//! Drain the DLL's shared queue while the launch thread mounts or waits for the game.
use std::{sync::mpsc, thread, time::Duration};

use super::ffi::{Api, ReadLog};

#[derive(Debug)]
pub(super) struct Reader {
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Reader {
    pub(super) fn start(api: &Api, sink: impl Fn(&str) + Send + 'static) -> Option<Self> {
        let read = api.read_log?;
        if let Some(init) = api.init_logging {
            // SAFETY: false selects shared logging before usvfsCreateVFS.
            unsafe { init(false) };
        }
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("usvfs-log".into())
            .spawn(move || {
                loop {
                    let full = drain(read, &sink);
                    let wait = if full { Duration::ZERO } else { Duration::from_millis(25) };
                    if rx.recv_timeout(wait) != Err(mpsc::RecvTimeoutError::Timeout) {
                        // Include disconnect diagnostics without waiting on other producers forever.
                        drain(read, &sink);
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { stop, worker: Some(worker) })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn drain(read: ReadLog, sink: &impl Fn(&str)) -> bool {
    let mut bytes = [0u8; 4096];
    for _ in 0..1024 {
        // SAFETY: the library remains loaded, the buffer is writable for the
        // specified length and the read is nonblocking.
        if !unsafe { read(bytes.as_mut_ptr().cast(), bytes.len(), false) } {
            return false;
        }
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let line = String::from_utf8_lossy(&bytes[..end]);
        let line = line.trim_end_matches(['\r', '\n']);
        if !line.is_empty() {
            sink(line);
        }
    }
    true
}
