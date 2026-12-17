//! Only undo a minimization that the manager initiated for this run.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunWindow {
    Idle,
    WaitingForLaunch,
    Requested,
    Minimized,
}

impl RunWindow {
    pub(super) fn new(enabled: bool) -> Self {
        if enabled { Self::WaitingForLaunch } else { Self::Idle }
    }

    /// A run is preparing (Some(false)), started (Some(true)), or finished (None).
    /// Return a new window state only when a viewport command is needed.
    pub(super) fn update(&mut self, run: Option<bool>, minimized: Option<bool>) -> Option<bool> {
        match (*self, run, minimized) {
            (state, None, _) => {
                *self = Self::Idle;
                if matches!(state, Self::Requested | Self::Minimized) {
                    return Some(false);
                }
            }
            // Leave a window the user already minimized alone.
            (Self::WaitingForLaunch, _, Some(true)) => *self = Self::Idle,
            (Self::WaitingForLaunch, Some(true), _) => {
                *self = Self::Requested;
                return Some(true);
            }
            // The OS may take a few frames to acknowledge the command.
            (Self::Requested, _, Some(true)) => *self = Self::Minimized,
            // Manual restore: the user controls the window for the rest of this run.
            (Self::Minimized, _, Some(false)) => *self = Self::Idle,
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimize_once_after_launch_and_restore_after_the_last_child() {
        let mut window = RunWindow::new(true);
        assert_eq!(window.update(Some(false), Some(false)), None);
        assert_eq!(window.update(Some(true), Some(false)), Some(true));
        assert_eq!(window.update(Some(true), Some(false)), None);
        assert_eq!(window.update(Some(true), Some(true)), None);
        assert_eq!(window.update(None, Some(true)), Some(false));
        assert_eq!(window.update(None, Some(true)), None);
    }

    #[test]
    fn skip_disabled_failed_and_manually_minimized_runs() {
        for (enabled, started, minimized) in [(false, true, false), (true, false, false), (true, true, true)] {
            let mut window = RunWindow::new(enabled);
            assert_eq!(window.update(Some(started), Some(minimized)), None);
            assert_eq!(window.update(None, Some(minimized)), None);
        }
    }

    #[test]
    fn manual_restore_relinquishes_control_even_if_minimized_again() {
        let mut window = RunWindow::new(true);
        assert_eq!(window.update(Some(true), Some(false)), Some(true));
        for minimized in [true, false, true] {
            assert_eq!(window.update(Some(true), Some(minimized)), None);
        }
        assert_eq!(window.update(None, Some(true)), None);
    }
}
