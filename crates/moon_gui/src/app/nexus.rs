//! The Nexus Mods account: the API key read from the OS credential store at start, checked
//! on a job thread, and the user it belongs to. Only that state lives here; the key itself
//! never goes to the settings database (see `moon_nexus::key`).

use moon_i18n::{k, tf};
use moon_nexus::{Client, User};

use super::App;
use crate::jobs::{KeySource, NexusLogin};

/// The program's name and version, sent to Nexus with every request.
const APP_NAME: &str = "moon_vfs";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The account state shown in Settings → Nexus.
#[derive(Debug, Default)]
pub(crate) struct Nexus {
    /// A client with a key that worked; `None`: not logged in.
    pub client: Option<Client>,
    pub user: Option<User>,
    /// The key being typed in Settings.
    pub key_input: String,
    /// A key is being checked.
    pub checking: bool,
    /// Why the last login failed.
    pub error: Option<String>,
    /// An update check runs.
    pub checking_updates: bool,
    /// The command that opens `nxm://` links (`Some(None)`: none); `None`: not read yet.
    pub handler: Option<Option<String>>,
}

pub(crate) fn client(key: &str) -> Client {
    Client::new(key, APP_NAME, APP_VERSION)
}

impl App {
    /// Log in with the saved key, if there is one: at start, so the account is ready.
    pub(super) fn nexus_resume(&mut self) {
        // Tests must not use the key of whoever runs them.
        if cfg!(test) {
            return;
        }
        self.nexus.checking = self.jobs.nexus_login(KeySource::Saved);
    }

    /// Check a pasted key; saved only if Nexus accepts it.
    pub(crate) fn nexus_connect(&mut self) {
        let key = self.nexus.key_input.trim().to_owned();
        if key.is_empty() || self.nexus.checking {
            return;
        }
        self.nexus.error = None;
        self.nexus.checking = self.jobs.nexus_login(KeySource::Typed(key));
    }

    /// Take over the key MO2 saved; ours from then on (MO2's is left as it is).
    pub(crate) fn nexus_import_mo2(&mut self) {
        if self.nexus.checking {
            return;
        }
        self.nexus.error = None;
        self.nexus.checking = self.jobs.nexus_login(KeySource::Mo2);
    }

    /// Forget the key here and in the credential store.
    pub(crate) fn nexus_logout(&mut self) {
        self.nexus.client = None;
        self.nexus.user = None;
        if let Err(e) = moon_nexus::key::delete() {
            self.error(tf(k::status::NEXUS_REMOVE_KEY_FAILED, &[("error", &e.to_string())]));
        }
    }

    pub(super) fn nexus_done(&mut self, login: NexusLogin) {
        self.nexus.checking = false;
        match login.result {
            Ok(Some((client, user))) => {
                if login.typed {
                    self.nexus.key_input.clear();
                    self.info(tf(k::status::NEXUS_LOGGED_IN, &[("name", &user.name)]));
                }
                self.nexus.client = Some(client);
                self.nexus.user = Some(user);
                self.nexus.error = None;
            }
            // No saved key: nothing to say.
            Ok(None) => {}
            Err(e) => {
                // A failed start-up login is shown in the tab, not as an alarm: offline
                // starts are normal.
                if login.typed {
                    self.error(format!("Nexus: {e}"));
                }
                self.nexus.error = Some(e);
            }
        }
        // Links that came at start waited for the key (without one, they report why).
        self.nxm_after_login();
    }
}
