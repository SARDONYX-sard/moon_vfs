//! The mod list's context menu commands beyond editing the list: install next to a mod,
//! reinstall, back up a mod, export to CSV, fold every group but one.

use moon_i18n::{k, t, tf};
use std::path::PathBuf;

use moon_core::{ModId, ModKind, Side};

use super::App;

#[derive(Debug, Clone)]
pub(crate) enum ModTool {
    /// Install an archive where installs go (the list options' "Install mod").
    Install(PathBuf),
    /// Install an archive, placing the new mod next to this one (MO2's "Install mod above",
    /// and "inside" a separator: right after it).
    InstallNear(PathBuf, ModId, Side),
    /// Install the mod again from the archive it came from.
    Reinstall(ModId),
    /// Copy a mod to `<name>_backup<n>`, placed after it.
    Backup(ModId),
    ExportCsv(PathBuf),
    /// Fold every separator group except this one.
    CollapseOthers(ModId),
}

impl App {
    pub(super) fn mod_tool(&mut self, tool: ModTool) {
        let Some(session) = &self.session else { return };
        match tool {
            ModTool::Install(archive) => self.ask_install(archive),
            ModTool::InstallNear(archive, id, side) => {
                self.ask_install(archive);
                self.install_near = Some((id, side));
            }
            ModTool::Reinstall(id) => {
                let Some(entry) = session.mods().get(id) else { return };
                let file = session.meta(id).map(|m| m.installation_file.clone()).unwrap_or_default();
                // MO2 stores a file name (in the downloads directory) or a full path.
                let archive = Some(PathBuf::from(&file))
                    .filter(|p| !file.is_empty() && p.is_absolute())
                    .unwrap_or_else(|| session.instance.downloads_dir().join(&file));
                if file.is_empty() || !archive.is_file() {
                    let shown = if file.is_empty() {
                        t(k::mods::NONE_RECORDED).to_owned()
                    } else {
                        archive.display().to_string()
                    };
                    self.error(tf(k::mods::ARCHIVE_MISSING, &[("mod", &entry.name), ("archive", &shown)]));
                    return;
                }
                let mut guess = moon_core::install::guess(&archive);
                guess.name.clone_from(&entry.name);
                let (mods_dir, on) = (session.instance.mods_dir(), moon_core::install::OnExisting::Replace);
                let dialog = crate::ui::dialogs::Dialog::Install { archive, guess, mods_dir, on };
                self.dialog = Some(dialog);
            }
            ModTool::Backup(id) => match session.backup_target(id) {
                Ok((name, source, target)) => {
                    self.install_near = Some((id, Side::After));
                    self.info(tf(k::status::COPYING_TO, &[("name", &name)]));
                    self.jobs.copy_mod(source, target, name);
                }
                Err(e) => self.error(e.to_string()),
            },
            ModTool::ExportCsv(path) => match std::fs::write(&path, session.mods_csv()) {
                Ok(()) => self.info(tf(k::status::EXPORTED_TO, &[("path", &path.display().to_string())])),
                Err(e) => self.error(format!("{}: {e}", path.display())),
            },
            ModTool::CollapseOthers(keep) => {
                let separators = session.mods().entries().iter().filter(|e| e.kind == ModKind::Separator);
                let view = &mut self.settings.view;
                view.collapsed.clear();
                view.collapsed.extend(separators.map(|e| e.id).filter(|&id| id != keep));
                self.save_collapsed();
            }
        }
    }

    /// Put a just installed (or copied) mod where the menu asked for it.
    pub(super) fn place_installed(&mut self, id: ModId) {
        let (Some((target, side)), Some(session)) = (self.install_near.take(), &mut self.session) else { return };
        if target == id || session.mods().get(target).is_none() {
            return;
        }
        session.edit(|list| list.move_relative(&[id], target, side));
        if let Err(e) = session.save() {
            self.error(e.to_string());
        }
        // Several archives dropped on a row: the next one goes after this one.
        if self.install_chain > 0 {
            self.install_chain -= 1;
            self.install_near = Some((id, Side::After));
        }
    }

    /// Scroll the list to a just installed mod, as MO2 does: it usually lands at the bottom,
    /// out of view, and the user could not tell that it was added.
    pub(super) fn reveal_installed(&mut self, id: ModId) {
        let Some(session) = &self.session else { return };
        if self.settings.view.unfold_to(id, session.mods()) {
            self.save_collapsed();
        }
        self.rows.reveal(id);
    }
}
