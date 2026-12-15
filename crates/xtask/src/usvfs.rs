//! The files shipped in `usvfs/` on Windows: the x64 DLL for 64-bit games, and
//! the x86 DLL with its proxy, which hooks 32-bit games (a 64-bit process cannot load a 32-bit
//! DLL into them itself).

use std::{
    io::{Read as _, Write as _},
    path::Path,
};

use sha2::{Digest as _, Sha256};

use crate::Result;

/// The pinned release of <https://github.com/SARDONYX-sard/vfs>: a version bump is a deliberate
/// change, with its checksum, so a replaced download cannot slip into a package.
const VERSION: &str = "0.1.0";
const SHA256: &str = "3ac34c6c8518f75e2de0e89afef4c61ec5288c093953eb1059231c3eb1a31cc2";

/// The files of the release that are shipped; its `LICENSE` goes to `licenses/`.
pub(crate) const FILES: [&str; 4] = ["usvfs_x64.dll", "usvfs_proxy_x64.exe", "usvfs_x86.dll", "usvfs_proxy_x86.exe"];

fn packaged(name: &str) -> String {
    format!("usvfs/{name}")
}

fn url() -> String {
    format!("https://github.com/SARDONYX-sard/vfs/releases/download/{VERSION}/vfs-{VERSION}.zip")
}

/// Keep local builds intact and avoid fetching a release for a complete installation.
pub(crate) fn install_missing(dir: &Path, load: impl FnOnce() -> Result<Vec<(String, Vec<u8>)>>) -> Result<()> {
    if FILES.iter().all(|name| dir.join(packaged(name)).is_file()) {
        return Ok(());
    }

    for (name, bytes) in load()? {
        let path = dir.join(name);
        if path.is_file() {
            continue;
        }
        let parent = path.parent().ok_or("missing destination directory")?;
        let error = |e| format!("{}: {e}", path.display());
        std::fs::create_dir_all(parent).map_err(error)?;
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(error)?;
        staged.write_all(&bytes).map_err(error)?;
        staged.persist_noclobber(&path).map_err(|e| error(e.error))?;
        println!("installed {}", path.display());
    }
    Ok(())
}

/// The files to ship as `(name in the package, contents)`: from `dir` when given (a local
/// build), else from the pinned release, downloaded once into `cache`.
pub(crate) fn files(dir: Option<&Path>, cache: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    if let Some(dir) = dir {
        return FILES
            .iter()
            .map(|name| {
                let path = dir.join(name);
                std::fs::read(&path).map(|b| (packaged(name), b)).map_err(|e| format!("{}: {e}", path.display()))
            })
            .collect();
    }
    let zip = release_zip(cache)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| format!("vfs zip: {e}"))?;
    let mut out = Vec::new();
    for (name, shipped) in
        FILES.into_iter().map(|f| (f, packaged(f))).chain([("LICENSE", "licenses/LICENSE-vfs".to_owned())])
    {
        let mut entry = archive.by_name(name).map_err(|e| format!("vfs zip: {name}: {e}"))?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| format!("vfs zip: {name}: {e}"))?;
        out.push((shipped, bytes));
    }
    Ok(out)
}

/// The release zip, from the cache when its checksum still matches.
fn release_zip(cache: &Path) -> Result<Vec<u8>> {
    cached_download(&url(), SHA256, &cache.join(format!("vfs-{VERSION}.zip")))
}

/// The file at `url`, kept at `path`: read from there when its checksum is still `sha`, else
/// downloaded and checked against `sha`.
pub(crate) fn cached_download(url: &str, sha: &str, path: &Path) -> Result<Vec<u8>> {
    if let Ok(bytes) = std::fs::read(path)
        && sha256(&bytes) == sha
    {
        return Ok(bytes);
    }
    println!("> download {url}");
    let bytes = ureq::get(url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .body_mut()
        .with_config()
        .limit(256 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| format!("{url}: {e}"))?;
    let sum = sha256(&bytes);
    if sum != sha {
        return Err(format!("{url}: checksum {sum}, expected {sha}"));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(bytes)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_is_lowercase_hex() {
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn install_preserves_local_files_and_skips_loading_when_complete() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("usvfs")).unwrap();
        std::fs::write(root.join("usvfs/usvfs_x64.dll"), b"local").unwrap();
        std::fs::write(root.join("usvfs_x86.dll"), b"legacy").unwrap();
        install_missing(root, || {
            Ok(FILES
                .into_iter()
                .map(packaged)
                .chain(["licenses/LICENSE-vfs".to_owned()])
                .map(|name| (name, b"release".to_vec()))
                .collect())
        })
        .unwrap();

        assert_eq!(std::fs::read(root.join("usvfs/usvfs_x64.dll")).unwrap(), b"local");
        assert_eq!(std::fs::read(root.join("usvfs/usvfs_x86.dll")).unwrap(), b"release");
        assert_eq!(std::fs::read(root.join("usvfs_x86.dll")).unwrap(), b"legacy");
        assert_eq!(std::fs::read(root.join("licenses/LICENSE-vfs")).unwrap(), b"release");
        install_missing(root, || Err("unexpected download".into())).unwrap();
    }

    #[test]
    fn a_local_directory_needs_every_file() {
        let dir = tempfile::tempdir().unwrap();
        for name in FILES {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let got = files(Some(dir.path()), dir.path()).unwrap();
        assert_eq!(got.len(), FILES.len());
        for (path, bytes) in got {
            assert_eq!(path, format!("usvfs/{}", String::from_utf8(bytes).unwrap()));
        }
        std::fs::remove_file(dir.path().join(FILES[2])).unwrap();
        assert!(files(Some(dir.path()), dir.path()).is_err());
    }
}
