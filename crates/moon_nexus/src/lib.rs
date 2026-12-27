//! Nexus Mods: the v1 REST API (who the key belongs to, mod and file information, download
//! links), `nxm://` links and their downloads, the system's `nxm://` handler, and the API key
//! kept in the OS credential store.
//!
//! Why a crate: the API is not specific to the manager's UI, and keeping HTTP and TLS out of
//! the core crates keeps them fast to build and test.
//!
//! Calls block: the manager runs them on its job threads, one request at a time, which also
//! keeps well inside Nexus' rate limits.

mod api;
mod client;
mod download;
pub mod handler;
pub mod key;
mod md5;
mod nxm;
mod update;

pub use self::{
    api::{DownloadLink, FileInfo, FileUpdate, GameInfo, Md5Match, ModFiles, ModInfo, User},
    client::{Client, RateLimit},
    download::{Downloaded, Progress, Report},
    md5::md5_file,
    nxm::NxmLink,
    update::{Installed, Plan, Reason},
};

/// What can go wrong talking to Nexus.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the API key was refused; paste a new one from nexusmods.com (Settings → API keys)")]
    BadKey,
    #[error("Nexus' request limit is reached; try again in an hour")]
    RateLimited,
    #[error("not found on Nexus Mods")]
    NotFound,
    /// Download links of files need a premium account, or the key of an `nxm://` link.
    #[error("Nexus refused: {0}")]
    Forbidden(String),
    #[error("Nexus answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("connecting to Nexus: {0}")]
    Http(#[from] ureq::Error),
    #[error("not an nxm:// link: {0}")]
    BadLink(String),
    #[error("credential store: {0}")]
    Keyring(#[from] keyring::Error),
    #[error("{0}")]
    Io(String),
    #[error("cancelled")]
    Cancelled,
    #[error("registering the nxm:// handler: {0}")]
    Handler(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
