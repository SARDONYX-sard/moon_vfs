-- Games added by a plugin (`game_db`): two Unreal Engine games, as data only. Your own
-- definitions (games.toml, Settings > Game) replace these when they share an id.
--
-- Both games start through a small launcher at the game root that runs the real program,
-- `<Project>/Binaries/Win64/<Project>-Win64-Shipping.exe`. moon_vfs finds the proxy DLLs
-- (dinput8.dll, ...) that program imports on its own; `force_load` is for the libraries it
-- loads some other way.

---@type moon.Plugin
return {
  id = "unreal_games",
  name = "Unreal games",
  version = "1.0.0",
  moon_version = "0.5",
  author = "moon_vfs",
  description = "Adds Stellar Blade and Lies of P.",
  license = "MIT OR Apache-2.0",

  game_db = {
    {
      id = "stellarblade",
      name = "Stellar Blade",
      steam_ids = { 3489700 },
      -- Mods hold the game's own layout (SB/Content/Paks/~mods, SB/Binaries/Win64).
      data_dir = "",
      nexus_domain = "stellarblade",
      executables = { { title = "Stellar Blade", binary = "SB.exe" } },
      -- One folder per Steam user; `7656*` skips the `Backup` folder beside them.
      saves_dir = moon.path.LOCALAPPDATA .. "/SB/Saved/SaveGames/7656*",
      save_ext = "sav",
    },
    {
      id = "liesofp",
      name = "Lies of P",
      steam_ids = { 1627720 },
      data_dir = "",
      nexus_domain = "liesofp",
      executables = { { title = "Lies of P", binary = "LOP.exe" } },
      -- In the game folder, one folder per Steam account (its 32-bit id, `406621538`).
      saves_dir = moon.path.GAME_PATH .. "/LiesofP/Saved/SaveGames/*",
      save_ext = "sav",
      -- A library to load as soon as the VFS hooks the game, were it not imported:
      -- (it also needs `permissions = { load = { "LiesofP/Binaries/Win64/dinput8.dll" } }` below `license`)
      -- force_load = { { process = "LOP-Win64-Shipping.exe", libraries = { "LiesofP/Binaries/Win64/dinput8.dll" } } },
    },
  },
}
