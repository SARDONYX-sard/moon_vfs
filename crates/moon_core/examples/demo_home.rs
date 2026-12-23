//! Create a demo home with one instance, mods, separators and conflicts, for trying the GUI:
//!
//! ```sh
//! cargo run -p moon_core --example demo_home -- <dir>
//! MOON_VFS_HOME=<dir>/.moon_vfs cargo run
//! ```

use moon_core::{AppHome, GameRegistry, Instance, InstanceConfig, ModKind, ModList};

/// A separator and its mods with their files.
type Group = (&'static str, &'static [(&'static str, &'static [&'static str])]);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or("usage: demo_home <dir>")?);
    let home = AppHome::open(dir.join(".moon_vfs"))?;
    let games = GameRegistry::default();
    let game_dir = dir.join("game");
    std::fs::create_dir_all(game_dir.join("Data"))?;
    for (name, masters) in [("Skyrim.esm", &[][..]), ("Update.esm", &["Skyrim.esm"][..])] {
        std::fs::write(game_dir.join("Data").join(name), plugin(1, masters))?;
    }
    let mut config = InstanceConfig::new("skyrimse", &game_dir);
    config.executables = vec![
        moon_core::instance::Executable {
            title: "SKSE".into(),
            binary: "%GAME_DIR%/skse64_loader.exe".into(),
            ..Default::default()
        },
        // A program that exists everywhere on Windows, to show icons and the tool bar.
        moon_core::instance::Executable {
            title: "Notepad".into(),
            binary: "C:/Windows/notepad.exe".into(),
            toolbar: true,
            ..Default::default()
        },
    ];
    let instance = match Instance::open(&home, &games, "Demo") {
        Ok(i) => i,
        Err(_) => Instance::create(&home, &games, "Demo", config)?,
    };
    let groups: [Group; 3] = [
        (
            "Textures",
            &[
                ("Noble Skyrim", &["textures/a.dds", "textures/b.dds", "NobleSkyrim.esl"]),
                ("Skyland", &["textures/a.dds", "textures/c.dds"]),
            ],
        ),
        (
            "Animations",
            &[("Dynamic Animation Replacer", &["meshes/x.hkx"]), ("Paraglider", &["meshes/x.hkx", "meshes/y.hkx"])],
        ),
        (
            "Gameplay",
            &[
                ("SkyUI 日本語化", &["interface/skyui.swf"]),
                ("Precision", &["meshes/y.hkx", "precision.esp"]),
                ("Flinching", &["textures/b.dds", "Flinching.esp"]),
            ],
        ),
    ];
    let mut list = ModList::new();
    for (group, mods) in groups {
        list.push(&format!("{group}_separator"), false, ModKind::Regular);
        std::fs::create_dir_all(instance.mods_dir().join(format!("{group}_separator")))?;
        for (name, files) in mods {
            for file in *files {
                let path = instance.mods_dir().join(name).join(file);
                std::fs::create_dir_all(path.parent().ok_or("no parent")?)?;
                let bytes = match path.extension().and_then(|e| e.to_str()) {
                    // Flinching needs a master nobody provides: shows the warning.
                    Some("esp") if name == &"Flinching" => plugin(0, &["Skyrim.esm", "Missing.esm"]),
                    Some("esp" | "esm" | "esl") => plugin(0, &["Skyrim.esm"]),
                    _ => name.as_bytes().to_vec(),
                };
                std::fs::write(path, bytes)?;
            }
            list.push(name, true, ModKind::Regular);
        }
    }
    instance.create_profile("Default", list)?;
    #[derive(serde::Serialize)]
    struct Gui<'a> {
        last_instance: &'a str,
        /// The side tab to show; `MOON_DEMO_TAB` picks another one (for screenshots).
        side_tab: String,
    }
    let side_tab = std::env::var("MOON_DEMO_TAB").unwrap_or_default();
    home.store().put(moon_core::home::ns::SETTINGS, "gui", &Gui { last_instance: "Demo", side_tab })?;
    println!("{}", home.root().display());
    Ok(())
}

/// A plugin with only its header record: flags and masters (24-byte record header).
fn plugin(flags: u32, masters: &[&str]) -> Vec<u8> {
    let mut data = Vec::new();
    for m in masters {
        data.extend_from_slice(b"MAST");
        data.extend_from_slice(&u16::try_from(m.len().saturating_add(1)).unwrap_or(0).to_le_bytes());
        data.extend_from_slice(m.as_bytes());
        data.push(0);
    }
    let mut out = b"TES4".to_vec();
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&[0; 12]);
    out.extend(data);
    out
}
