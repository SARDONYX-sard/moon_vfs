//! Errors of the backends. I/O errors carry the path, as in `moon_core`.

use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },

    #[error("{path}: invalid deployment record: {source}")]
    ManifestDecode { path: PathBuf, source: rmp_serde::decode::Error },

    #[error("{path}: cannot write deployment record: {source}")]
    ManifestEncode { path: PathBuf, source: rmp_serde::encode::Error },

    /// The usvfs DLL is missing, has the wrong bitness or lacks an export.
    #[error("usvfs library {path}: {message}")]
    Library { path: PathBuf, message: String },

    /// A usvfs (or process API) call returned failure; `code` is the Win32 last error.
    #[error("{call} failed (Win32 error {code})")]
    Usvfs { call: &'static str, code: u32 },

    /// Links put the mods' own files into the game folder, so a write would reach the mod.
    #[error("links cannot keep the mods' files unchanged: select usvfs, or turn that option of the program off")]
    KeepMods,

    #[error("{0} of {1} files could not be deployed; first error: {2}")]
    Partial(usize, usize, Box<Error>),
}

pub(crate) trait IoAt<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoAt<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::Io { path: path.into(), source })
    }
}
