//! The archives a mod was installed from that are still there, to install it from again.

use std::path::{Path, PathBuf};

use super::{download_meta, installed_files};

/// The archives of the mod in `mod_dir`, the last installed one first. `last` is its
/// `installationFile`: a file name in `downloads`, or a full path. Archives merged into the mod
/// before that one are found by their Nexus file ids.
pub fn previous_archives(downloads: &Path, mod_dir: &Path, last: &str) -> Vec<PathBuf> {
    // A full path replaces `downloads` in the join.
    let last = Some(downloads.join(last)).filter(|path| !last.is_empty() && path.is_file());
    let known = last.as_deref().and_then(download_meta::nexus_file);
    let mut wanted = installed_files::read(mod_dir);
    wanted.retain(|&file| Some(file) != known);

    let mut found: Vec<PathBuf> = last.into_iter().collect();
    // Reads the `.meta` of every download: only when there is something to look for.
    if !wanted.is_empty() {
        let archives = std::fs::read_dir(downloads).into_iter().flatten().filter_map(|e| Some(e.ok()?.path()));
        let mut others: Vec<PathBuf> = archives
            .filter(|path| moon_archive::is_archive(path) && !found.contains(path))
            .filter(|path| download_meta::nexus_file(path).is_some_and(|file| wanted.contains(&file)))
            .collect();
        others.sort();
        found.append(&mut others);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_archive_comes_first_then_those_merged_before() {
        let tmp = tempfile::tempdir().unwrap();
        let (downloads, dir) = (tmp.path().join("downloads"), tmp.path().join("mod"));
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        for (name, file) in [("a.zip", 10), ("b.7z", 11), ("other.zip", 12)] {
            std::fs::write(downloads.join(name), "").unwrap();
            let meta = format!("[General]\nmodID=7\nfileID={file}\n");
            std::fs::write(download_meta::meta_path(&downloads.join(name)), meta).unwrap();
        }
        let ini = "[installedFiles]\n1\\modid=7\n1\\fileid=10\n2\\modid=7\n2\\fileid=11\nsize=2\n";
        std::fs::write(dir.join("meta.ini"), ini).unwrap();

        let [a, b] = ["a.zip", "b.7z"].map(|name| downloads.join(name));
        assert_eq!(previous_archives(&downloads, &dir, "b.7z"), [b.clone(), a.clone()]);
        assert_eq!(previous_archives(&downloads, &dir, &b.display().to_string()), [b.clone(), a.clone()]);
        // The last one was deleted, or is not recorded.
        assert_eq!(previous_archives(&downloads, &dir, "gone.zip"), [a.clone(), b.clone()]);
        assert_eq!(previous_archives(&downloads, &dir, ""), [a, b]);
        assert!(previous_archives(&downloads, &downloads, "").is_empty());
    }
}
