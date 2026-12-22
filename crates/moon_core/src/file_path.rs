//! Path validation shared by mod editing and path redirects.
use crate::error::{Error, IoAt as _, Result};
use std::{
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
};

fn invalid(message: String) -> Error {
    Error::Invalid(message)
}

fn reserved_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    if matches!(stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") {
        return true;
    }

    let number = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    matches!(number, Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

pub(crate) fn relative(path: &str) -> Result<PathBuf> {
    let mut relative = PathBuf::new();
    for part in path.split('/') {
        let name = part.to_ascii_lowercase();
        let invalid_name = part.is_empty()
            || part.ends_with(['.', ' '])
            || reserved_device(&name)
            || part.chars().any(|c| c.is_control() || "\\:<>\"|?*".contains(c));

        if invalid_name {
            return Err(invalid(format!("Invalid file path: {path}")));
        }
        relative.push(part);
    }
    Ok(relative)
}

pub(crate) fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

/// Check each existing component before any access. The final component may be absent.
pub(crate) fn check(root: &Path, rel: &Path) -> Result<Option<Metadata>> {
    let mut at = root.to_path_buf();
    let mut parts = rel.iter().peekable();

    while let Some(part) = parts.next() {
        at.push(part);
        let meta = match fs::symlink_metadata(&at) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).at(&at),
        };
        if linked(&meta) || (parts.peek().is_some() && !meta.is_dir()) {
            return Err(invalid(format!("Unexpected file or link: {}", at.display())));
        }

        // Windows aliases (including DOS short names) must not bypass reserved paths.
        let real = at.canonicalize().at(&at)?;
        let expected = at.to_string_lossy();
        if !real.to_string_lossy().eq_ignore_ascii_case(&expected) {
            return Err(invalid(format!("Path resolves to another path: {}", at.display())));
        }

        if parts.peek().is_none() {
            return Ok(Some(meta));
        }
    }
    Ok(None)
}

/// Resolve a plugin file under a host-selected directory without following links.
/// The directory and file may not exist yet.
///
/// # Errors
/// Rejects invalid names, links, directory targets and inaccessible paths.
pub fn file_below(root: &Path, path: &str) -> Result<PathBuf> {
    below(root, path, false)
}

/// As [`file_below`], for a folder.
///
/// # Errors
/// Rejects invalid names, links, file targets and inaccessible paths.
pub fn dir_below(root: &Path, path: &str) -> Result<PathBuf> {
    below(root, path, true)
}

fn below(root: &Path, path: &str, dir: bool) -> Result<PathBuf> {
    let rel = relative(path)?;
    if !root.is_absolute() {
        return Err(invalid(format!("Missing file root for {path}")));
    }
    match fs::symlink_metadata(root) {
        Ok(meta) if linked(&meta) || !meta.is_dir() => {
            return Err(invalid(format!("Invalid file root: {}", root.display())));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(root.join(rel)),
        Err(e) => return Err(e).at(root),
        Ok(_) => {}
    }
    let base = root.canonicalize().at(root)?;
    if check(&base, &rel)?.is_some_and(|meta| if dir { !meta.is_dir() } else { !meta.is_file() }) {
        let expected = if dir { "folder" } else { "file" };
        return Err(invalid(format!("Expected a {expected}: {path}")));
    }
    Ok(root.join(rel))
}
