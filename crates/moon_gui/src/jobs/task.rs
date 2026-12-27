//! Work in progress, as the user sees it: what is being done, how far it is and since when.
//! The status bar shows the running tasks with a spinner; the log keeps a line for each, which
//! turns to the time it took once done. A step that takes long is then no mystery.

use std::{
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use moon_archive::Step;

use super::{Done, pace::Pace};

/// What is counted: the files of a [`Step`], or the bytes of a download.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Unit {
    #[default]
    Files,
    Mods,
    Download,
}

/// One thing being done (or done, in the log).
#[derive(Debug)]
pub(crate) struct Task {
    text: String,
    /// Known only later: a download starts with ids alone.
    better_text: OnceLock<String>,
    pub started: Instant,
    pub unit: Unit,
    now: Mutex<(Step, Pace)>,
    took: OnceLock<Duration>,
}

impl Task {
    /// How far it is; all zero when it cannot tell.
    pub(crate) fn step(&self) -> Step {
        self.now.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    /// It is at `step` now.
    pub(crate) fn report(&self, step: Step) {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.0 = step;
        now.1.report(Instant::now(), done(&step), self.unit == Unit::Download);
    }

    /// Bytes per second, or files when only those are counted; `None` while it cannot tell.
    pub(crate) fn speed(&self) -> Option<f64> {
        let (step, pace) = *self.now.lock().unwrap_or_else(PoisonError::into_inner);
        pace.speed(Instant::now(), done(&step))
    }

    pub(crate) fn text(&self) -> &str {
        self.better_text.get().unwrap_or(&self.text)
    }

    /// Show `text` from now on; only the first one counts.
    pub(crate) fn rename(&self, text: &str) {
        self.better_text.get_or_init(|| text.to_owned());
    }

    /// How long it took; `None` while it runs.
    pub(crate) fn took(&self) -> Option<Duration> {
        self.took.get().copied()
    }
}

/// What the speed of a task is measured in.
const fn done(step: &Step) -> u64 {
    if step.bytes > 0 || step.total_bytes > 0 { step.bytes } else { step.files }
}

/// The running tasks, oldest first. Cloned into job threads.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tasks(Arc<Mutex<Vec<Arc<Task>>>>);

impl Tasks {
    /// Start a task; it runs until the returned guard is dropped (also by a panicking job).
    pub(crate) fn start(&self, text: String) -> Running {
        self.start_counting(text, Unit::Files)
    }

    /// [`Self::start`] for a task that counts something else than files.
    pub(crate) fn start_counting(&self, text: String, unit: Unit) -> Running {
        let task = Arc::new(Task {
            text,
            better_text: OnceLock::new(),
            started: Instant::now(),
            unit,
            now: Mutex::default(),
            took: OnceLock::new(),
        });
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::clone(&task));
        Running { task, tasks: self.clone() }
    }

    /// The longest running task, and how many others run. Downloads come last: they go on for
    /// minutes beside the work that is waited for.
    pub(crate) fn current(&self) -> Option<(Arc<Task>, usize)> {
        let tasks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let task = tasks.iter().find(|task| task.unit != Unit::Download).or_else(|| tasks.first())?;
        Some((Arc::clone(task), tasks.len().saturating_sub(1)))
    }

    /// [`Self::current`] without downloads.
    pub(crate) fn working(&self) -> Option<(Arc<Task>, usize)> {
        self.current().filter(|(task, _)| task.unit != Unit::Download)
    }
}

/// Keeps a task running until dropped.
#[derive(Debug)]
pub(crate) struct Running {
    pub task: Arc<Task>,
    tasks: Tasks,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.task.took.set(self.task.started.elapsed());
        self.tasks.0.lock().unwrap_or_else(PoisonError::into_inner).retain(|t| !Arc::ptr_eq(t, &self.task));
    }
}

/// The stages of one job, one after the other: each is a task and a line of the log.
pub(super) struct Stages<F: Fn(Done)> {
    tasks: Tasks,
    send: F,
    now: Option<Running>,
}

impl<F: Fn(Done)> Stages<F> {
    pub(super) const fn new(tasks: Tasks, send: F) -> Self {
        Self { tasks, send, now: None }
    }

    /// The previous stage is over; `text` is what happens now.
    pub(super) fn next(&mut self, text: String) {
        self.next_counting(text, Unit::Files);
    }

    /// [`Self::next`] for a stage that counts something else than files.
    pub(super) fn next_counting(&mut self, text: String, unit: Unit) {
        self.now = None;
        let running = self.tasks.start_counting(text, unit);
        (self.send)(Done::Stage(Arc::clone(&running.task)));
        self.now = Some(running);
    }

    /// Where the present stage writes its progress.
    pub(super) fn progress(&self) -> impl Fn(Step) + Sync + 'static {
        let task = self.now.as_ref().map(|running| Arc::clone(&running.task));
        move |step| {
            if let Some(task) = &task {
                task.report(step);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_ends_when_the_next_starts_or_the_job_ends() {
        let tasks = Tasks::default();
        let logged = std::cell::RefCell::new(Vec::new());
        let mut stages = Stages::new(tasks.clone(), |done| {
            if let Done::Stage(task) = done {
                logged.borrow_mut().push(task);
            }
        });
        stages.next("extract".into());
        stages.progress()(Step { files: 1, total_files: 2, bytes: 3, total_bytes: 4 });
        let other = tasks.start("other".into());
        let (now, more) = tasks.current().unwrap();
        assert_eq!((now.text(), now.step().files, more), ("extract", 1, 1));

        stages.next("place".into());
        assert!(now.took().is_some());
        drop(other);
        assert_eq!(tasks.current().unwrap().0.text(), "place");
        drop(stages);
        assert!(tasks.current().is_none());
        let logged = logged.into_inner();
        assert_eq!(logged.iter().map(|t| t.text()).collect::<Vec<_>>(), ["extract", "place"]);
        assert!(logged.iter().all(|t| t.took().is_some()));
    }

    #[test]
    fn work_comes_before_an_older_download() {
        let tasks = Tasks::default();
        let download = tasks.start_counting("game 1/2".into(), Unit::Download);
        assert!(tasks.working().is_none());
        download.task.rename("SkyUI.7z");
        assert_eq!(tasks.current().unwrap().0.text(), "SkyUI.7z");
        let scan = tasks.start("scan".into());
        assert_eq!(tasks.current().map(|(t, n)| (t.text().to_owned(), n)), Some(("scan".into(), 1)));
        drop(scan);
        assert_eq!(tasks.current().unwrap().0.text(), "SkyUI.7z");
    }
}
