//! Which file of a mod page updates an installed one. A page holds main files, options and
//! patches side by side, so its version alone does not tell; authors link a new file to the
//! one it replaces (`file_updates`), and those links are followed.

use crate::{FileInfo, ModFiles};

/// What is known of the installed files of a mod.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    /// Nexus file ids.
    pub files: Vec<u64>,
    /// `files` is a full record: nothing else was merged into the mod.
    pub complete: bool,
    /// The archive's name, for a mod with no known file id.
    pub archive: String,
}

/// How to update a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// The installed file is the latest.
    Current,
    /// Install `file`; `merge`: over the old files, as it may not hold all of them.
    File { file: Box<FileInfo>, merge: bool },
    /// The user has to pick a file on the page.
    Manual(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Several files were merged into the mod.
    SeveralFiles,
    /// The installed file is not known on the page.
    UnknownFile,
    /// The installed file is retired, with no link to a newer one.
    NoSuccessor,
    /// The page is gone or hidden.
    NoPage,
}

impl ModFiles {
    /// The files after `id`, oldest first, by the author's links.
    fn successors(&self, id: u64) -> Vec<u64> {
        let mut chain = Vec::new();
        let mut at = id;
        while let Some(next) =
            self.file_updates.iter().filter(|u| u.old_file_id == at).max_by_key(|u| u.uploaded_timestamp)
        {
            at = next.new_file_id;
            // The links are typed by people: a circle must not hang.
            if at == id || chain.contains(&at) {
                break;
            }
            chain.push(at);
        }
        chain
    }

    /// How to update a mod made of `installed`.
    pub fn plan(&self, installed: &Installed) -> Plan {
        let mut ids = installed.files.clone();
        if ids.is_empty() {
            let named = |f: &&FileInfo| !f.file_name.is_empty() && f.file_name.eq_ignore_ascii_case(&installed.archive);
            ids.extend(self.files.iter().find(named).map(|f| f.file_id));
        }
        ids.sort_unstable();
        ids.dedup();
        // A file merged over the one it updates stands for both.
        let newest: Vec<u64> =
            ids.iter().copied().filter(|&id| !self.successors(id).iter().any(|next| ids.contains(next))).collect();
        let id = match newest[..] {
            [] => return Plan::Manual(Reason::UnknownFile),
            [id] => id,
            _ => return Plan::Manual(Reason::SeveralFiles),
        };

        let latest = self.successors(id).last().copied().unwrap_or(id);
        let live = |f: &&FileInfo| {
            f.file_id == latest && !matches!(f.category_name.as_deref(), None | Some("OLD_VERSION" | "ARCHIVED"))
        };
        let Some(file) = self.files.iter().find(live) else { return Plan::Manual(Reason::NoSuccessor) };
        if latest == id {
            return Plan::Current;
        }
        let merge = match file.category_name.as_deref() {
            Some("MAIN") => false,
            // A patch holds only what changed.
            Some("UPDATE") => true,
            // An option may lie over a main file nobody recorded.
            _ => !installed.complete,
        };
        Plan::File { file: Box::new(file.clone()), merge }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(files: &[(u64, &str)], updates: &[(u64, u64)]) -> ModFiles {
        let files: Vec<_> = files
            .iter()
            .map(|(id, category)| serde_json::json!({"file_id": id, "category_name": category, "file_name": format!("{id}.7z")}))
            .collect();
        let updates: Vec<_> =
            updates.iter().map(|(old, new)| serde_json::json!({"old_file_id": old, "new_file_id": new})).collect();
        serde_json::from_value(serde_json::json!({"files": files, "file_updates": updates})).unwrap()
    }

    fn recorded(files: &[u64]) -> Installed {
        Installed { files: files.to_vec(), complete: true, archive: String::new() }
    }

    fn file(plan: Plan) -> (u64, bool) {
        let Plan::File { file, merge } = plan else { panic!("{plan:?}") };
        (file.file_id, merge)
    }

    #[test]
    fn links_are_followed_to_the_latest_file() {
        let page = page(&[(1, "OLD_VERSION"), (2, "OLD_VERSION"), (3, "MAIN"), (4, "OPTIONAL")], &[(1, 2), (2, 3)]);
        assert_eq!(file(page.plan(&recorded(&[1]))), (3, false));
        assert_eq!(page.plan(&recorded(&[3])), Plan::Current);
        assert_eq!(page.plan(&recorded(&[4])), Plan::Current);
        let by_name = Installed { archive: "1.7Z".into(), ..Installed::default() };
        assert_eq!(file(page.plan(&by_name)), (3, false));
    }

    #[test]
    fn files_that_may_hold_a_part_are_merged() {
        let page = page(&[(1, "MAIN"), (2, "UPDATE"), (3, "OLD_VERSION"), (4, "OPTIONAL")], &[(1, 2), (3, 4)]);
        assert_eq!(file(page.plan(&recorded(&[1]))), (2, true));
        assert_eq!(file(page.plan(&recorded(&[3]))), (4, false));
        let unsure = Installed { complete: false, ..recorded(&[3]) };
        assert_eq!(file(page.plan(&unsure)), (4, true));
        // The patch merged over its main file counts as one.
        assert_eq!(page.plan(&recorded(&[1, 2])), Plan::Current);
    }

    #[test]
    fn what_cannot_be_told_is_left_to_the_user() {
        let page = page(&[(1, "MAIN"), (2, "OPTIONAL"), (3, "OLD_VERSION"), (5, "OLD_VERSION")], &[(5, 6), (6, 5)]);
        assert_eq!(page.plan(&recorded(&[1, 2])), Plan::Manual(Reason::SeveralFiles));
        assert_eq!(page.plan(&recorded(&[3])), Plan::Manual(Reason::NoSuccessor));
        assert_eq!(page.plan(&recorded(&[5])), Plan::Manual(Reason::NoSuccessor));
        assert_eq!(page.plan(&Installed::default()), Plan::Manual(Reason::UnknownFile));
    }
}
