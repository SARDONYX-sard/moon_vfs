//! Best-effort persistence of GUI notices, off the UI thread.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use super::Kind;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TrySendError, bounded};
use jiff::{Timestamp, tz::TimeZone};

const CAPACITY: usize = 4096;
const FLUSH: Duration = Duration::from_secs(1);
const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

#[derive(Debug)]
struct Entry {
    at: Timestamp,
    level: Kind,
    text: String,
}

#[derive(Debug)]
pub(super) struct Writer {
    tx: Option<Arc<Sender<Entry>>>,
    dropped: Arc<AtomicUsize>,
    worker: Option<JoinHandle<()>>,
}

impl Writer {
    pub(super) fn start(dir: PathBuf) -> Option<Self> {
        let (tx, rx) = bounded(CAPACITY);
        let dropped = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&dropped);
        match thread::Builder::new().name("moon-log-writer".into()).spawn(move || run(&dir, &rx, &count)) {
            Ok(worker) => Some(Self { tx: Some(Arc::new(tx)), dropped, worker: Some(worker) }),
            Err(err) => {
                report(&err);
                None
            }
        }
    }

    pub(super) fn push(&self, level: Kind, text: &str) {
        if let Some(tx) = &self.tx {
            enqueue(tx, &self.dropped, level, text);
        }
    }

    // A running game must not keep the writer's channel open during GUI shutdown.
    pub(super) fn usvfs_sink(&self) -> super::LogSink {
        let weak = self.tx.as_ref().map(Arc::downgrade).unwrap_or_default();
        let dropped = Arc::clone(&self.dropped);
        Box::new(move |line| {
            if let Some(tx) = weak.upgrade() {
                enqueue(&tx, &dropped, Kind::Usvfs, line);
            }
        })
    }
}

fn enqueue(tx: &Sender<Entry>, dropped: &AtomicUsize, level: Kind, text: &str) {
    let entry = Entry { at: Timestamp::now(), level, text: text.to_owned() };
    if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = tx.try_send(entry) {
        dropped.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Disconnect first: the worker drains queued entries before its final flush.
        drop(self.tx.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn report(err: &io::Error) {
    let _ = writeln!(io::stderr().lock(), "moon log writer: {err}");
}

#[derive(Default)]
struct Output {
    file: Option<(String, BufWriter<File>)>,
}

impl Output {
    fn write(&mut self, dir: &Path, zone: &TimeZone, entry: &Entry) -> io::Result<()> {
        let at = jiff::ZonedDateTime::new(entry.at, zone.clone());
        let day = at.date().to_string();
        if self.file.as_ref().is_none_or(|(date, _)| *date != day) {
            self.flush()?;
            fs::create_dir_all(dir)?;
            let file = OpenOptions::new().create(true).append(true).open(dir.join(format!("{day}.log")))?;
            self.file = Some((day, BufWriter::new(file)));
        }
        let level = match entry.level {
            Kind::Debug => "DEBUG",
            Kind::Info => "INFO",
            Kind::Success => "SUCCESS",
            Kind::Error => "ERROR",
            Kind::Busy => "BUSY",
            Kind::Warning => "WARN",
            Kind::Usvfs => "USVFS",
        };
        let text = entry.text.replace('\r', "\\r").replace('\n', "\\n");
        if let Some((_, file)) = &mut self.file {
            writeln!(file, "{} [{level}] {text}", at.strftime("%Y-%m-%d %H:%M:%S%.3f"))?;
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some((_, file)) = &mut self.file {
            file.flush()?;
        }
        Ok(())
    }
}

fn run(dir: &Path, rx: &Receiver<Entry>, dropped: &AtomicUsize) {
    let zone = TimeZone::system();
    let mut output = Output::default();
    let mut last_flush = Instant::now();
    let mut cleanup_day = None;
    loop {
        let disconnected = match rx.recv_timeout(FLUSH.saturating_sub(last_flush.elapsed())) {
            Ok(entry) => {
                if let Err(err) = output.write(dir, &zone, &entry) {
                    report(&err);
                    output = Output::default();
                    dropped.fetch_add(1, Ordering::Relaxed);
                }
                false
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => true,
        };
        if disconnected || last_flush.elapsed() >= FLUSH {
            let now = Timestamp::now();
            let day = jiff::ZonedDateTime::new(now, zone.clone()).date();
            if cleanup_day != Some(day) {
                cleanup(dir);
                cleanup_day = Some(day);
            }
            let count = dropped.swap(0, Ordering::Relaxed);
            if count != 0 {
                let entry = Entry { at: now, level: Kind::Error, text: format!("{count} log entries dropped") };
                if let Err(err) = output.write(dir, &zone, &entry) {
                    report(&err);
                    dropped.fetch_add(count, Ordering::Relaxed);
                    output = Output::default();
                }
            }
            if let Err(err) = output.flush() {
                report(&err);
                output = Output::default();
            }
            last_flush = Instant::now();
        }
        if disconnected {
            break;
        }
    }
}

// Only remove our dated regular files; never follow symlinks or touch other logs.
fn cleanup(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(date) = name.to_str().and_then(|s| s.strip_suffix(".log")) else { continue };
        if date.len() != 5 || date.parse::<jiff::civil::Date>().is_err() {
            continue;
        }
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        if entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age >= RETENTION))
            && let Err(err) = fs::remove_file(entry.path())
        {
            report(&err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    #[ignore = "set MOON_TEST_USVFS_DLL to a log-enabled SARDONYX-sard/vfs DLL"]
    fn shared_log_reaches_daily_file() {
        use moon_deploy::{Backend as _, usvfs::UsvfsBackend};
        use moon_overlay::{MountPlan, Overlay};

        let dll = PathBuf::from(std::env::var_os("MOON_TEST_USVFS_DLL").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let mut log = super::super::Log::with_writer(Writer::start(dir.path().to_owned()));
        let instance = format!("moon_log_test_{}", std::process::id());
        let mut backend = UsvfsBackend::load(&dll, &instance).unwrap();
        backend.capture_logs(0, log.usvfs_sink());
        let plan = MountPlan { target: dir.path().to_owned(), ..MountPlan::default() };
        backend.mount(&plan, &Overlay::default()).unwrap();
        drop(backend);
        log.poll_usvfs();
        assert!(log.lines.iter().any(|line| line.text.contains("[USVFS]") && line.text.contains(&instance)));
        assert!(log.lines.iter().any(|line| line.text.contains("vfs disconnected")));
        drop(log);
        let text = fs::read_dir(dir.path())
            .unwrap()
            .map(|file| fs::read_to_string(file.unwrap().path()).unwrap())
            .collect::<String>();
        assert!(text.lines().any(|line| line.contains("[USVFS]") && line.contains(&instance)));
        assert!(text.contains("vfs disconnected"));
    }

    #[test]
    fn sink_does_not_hold_writer_open_and_preserves_dll_tags() {
        let dir = tempfile::tempdir().unwrap();
        let writer = Writer::start(dir.path().to_owned()).unwrap();
        let sink = writer.usvfs_sink();
        sink("[W] <42> first\nsecond");
        drop(writer);
        sink("late");
        let path = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap().path();
        let text = fs::read_to_string(path).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("[USVFS] [W] <42> first\\nsecond"));
    }

    #[test]
    fn drains_on_drop_and_appends() {
        let dir = tempfile::tempdir().unwrap();
        for text in ["first", "second"] {
            let writer = Writer::start(dir.path().to_owned()).unwrap();
            writer.push(Kind::Info, text);
            drop(writer);
        }
        let text: String = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>()
            .join("");
        assert!(text.contains("[INFO] first"));
        assert!(text.contains("[INFO] second"));
    }

    #[test]
    fn rotates_by_event_date() {
        let dir = tempfile::tempdir().unwrap();
        let mut output = Output::default();
        for at in ["2026-12-14T23:59:59Z", "2026-12-15T00:00:00Z"] {
            output
                .write(
                    dir.path(),
                    &TimeZone::UTC,
                    &Entry { at: at.parse().unwrap(), level: Kind::Info, text: "test".into() },
                )
                .unwrap();
        }
        output.flush().unwrap();
        assert!(dir.path().join("2026-12-14.log").is_file());
        assert!(dir.path().join("2026-12-15.log").is_file());
    }
}
