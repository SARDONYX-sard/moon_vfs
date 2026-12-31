//! The mod list's context menu commands beyond editing the list: install next to a mod,
//! reinstall, back up a mod, export to CSV, fold every group but one.

use moon_i18n::{k, tf};
use std::path::PathBuf;

use moon_core::{ModId, ModKind, Side};

use super::App;
use crate::ui::{dialogs::Dialog, install_dialog::Install};

#[derive(Debug, Clone)]
pub(crate) enum ModTool {
    /// Install an archive where installs go (the list options' "Install mod").
    Install(PathBuf),
    /// Install an archive, placing the new mod next to this one (MO2's "Install mod above",
    /// and "inside" a separator: right after it).
    InstallNear(PathBuf, ModId, Side),
    /// Ask from which archive to install the mod again.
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
                if let Some(install) = Install::again(session, id) {
                    self.install_near = None;
                    self.dialog = Some(Dialog::Install(Box::new(install)));
                }
            }
            ModTool::Backup(id) => match session.backup_target(id) {
                Ok((name, source, target)) => {
                    self.install_near = Some((id, Side::After));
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
            self.install_chain = self.install_chain.saturating_sub(1);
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
