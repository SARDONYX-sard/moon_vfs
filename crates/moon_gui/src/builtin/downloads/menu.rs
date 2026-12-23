//! A download's context menu, as MO2's: install, its Nexus page, its files, hide and delete,
//! also for every installed or uninstalled download at once.

use std::path::PathBuf;

use crate::plugin_api::{PanelCtx, Request};
use egui::Ui;
use egui_glass::MenuItem;
use moon_core::install::download_meta;
use moon_i18n::{k, t, tf};

use super::super::list::copy_path_item;
use super::Download;

/// Returns whether the list changes (the directory is read again).
pub(super) fn menu(ui: &mut Ui, ctx: &mut PanelCtx<'_>, d: &Download, all: &[Download]) -> bool {
    let mut changed = false;
    // `hover`: what the entry opens, when that is worth seeing first (a web address).
    let mut item = |ui: &mut Ui, label: &str, hover: Option<&str>, requests: Vec<Request>, rereads: bool| {
        let response = ui.add(MenuItem::new(label));
        let response = match hover {
            Some(text) => response.on_hover_text(text),
            None => response,
        };
        if response.clicked() {
            ctx.requests.extend(requests);
            changed |= rereads;
            ui.close();
        }
    };
    let install = if d.installed { t(k::downloads::REINSTALL) } else { t(k::common::INSTALL) };
    item(ui, install, None, vec![Request::Install(d.path.clone())], false);
    if let Some((game, id)) = &d.info.nexus {
        let url = format!("https://www.nexusmods.com/{game}/mods/{id}");
        let open = vec![Request::OpenPath(PathBuf::from(&url))];
        item(ui, t(k::mods::VISIT_ON_NEXUS), Some(&url), open, false);
    }
    // The list is read again when the answer has been written (the session generation).
    item(ui, t(k::nexus::QUERY_INFO), None, vec![Request::QueryNexus(d.path.clone())], false);
    ui.separator();
    item(ui, t(k::tree::OPEN), None, vec![Request::OpenPath(d.path.clone())], false);
    let meta = download_meta::meta_path(&d.path);
    if meta.is_file() {
        item(ui, t(k::downloads::OPEN_META), None, vec![Request::OpenPath(meta)], false);
    }
    item(ui, t(k::tree::REVEAL), None, vec![Request::Reveal(d.path.clone())], false);
    copy_path_item(ui, t(k::tree::COPY_PATH), &[&d.path]);
    ui.separator();
    let hide = if d.info.hidden { t(k::downloads::UNHIDE) } else { t(k::downloads::HIDE) };
    item(ui, hide, None, vec![hidden(d, !d.info.hidden)], true);
    item(ui, t(k::saves::DELETE), None, vec![trash([d])], true);
    ui.separator();
    let installed: Vec<&Download> = all.iter().filter(|d| d.installed).collect();
    let uninstalled: Vec<&Download> = all.iter().filter(|d| !d.installed).collect();
    let shown = |list: &[&Download]| list.iter().filter(|d| !d.info.hidden).count();
    let groups = [
        (k::downloads::HIDE_INSTALLED, k::downloads::DELETE_INSTALLED, &installed),
        (k::downloads::HIDE_UNINSTALLED, k::downloads::DELETE_UNINSTALLED, &uninstalled),
    ];
    for (hide_label, _, list) in groups {
        if shown(list) > 0 {
            let n = shown(list).to_string();
            let requests = list.iter().filter(|d| !d.info.hidden).map(|d| hidden(d, true)).collect();
            item(ui, &tf(hide_label, &[("n", &n)]), None, requests, true);
        }
    }
    if all.iter().any(|d| d.info.hidden) {
        let requests = all.iter().filter(|d| d.info.hidden).map(|d| hidden(d, false)).collect();
        item(ui, t(k::downloads::UNHIDE_ALL), None, requests, true);
    }
    ui.separator();
    // Every one goes to the recycle bin, so a wrong click can be undone there.
    for (_, delete_label, list) in groups {
        if !list.is_empty() {
            let label = tf(delete_label, &[("n", &list.len().to_string())]);
            if ui.add(MenuItem::new(&label).danger()).clicked() {
                ctx.requests.push(trash(list.iter().copied()));
                changed = true;
                ui.close();
            }
        }
    }
    changed
}

fn hidden(d: &Download, hide: bool) -> Request {
    let (path, text) = download_meta::with_hidden(&d.path, hide);
    Request::WriteFile(path, text.into_bytes())
}

/// The archives and their `.meta` files.
fn trash<'a>(list: impl IntoIterator<Item = &'a Download>) -> Request {
    let mut paths = Vec::new();
    for d in list {
        let meta = download_meta::meta_path(&d.path);
        paths.push(d.path.clone());
        if meta.is_file() {
            paths.push(meta);
        }
    }
    Request::Trash(paths)
}
