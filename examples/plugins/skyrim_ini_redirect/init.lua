-- Skyrim.INI is a folder despite its name: some SKSE plugins create it and write SKSE/*.log there.
-- This shows it as an existing folder and keeps its new files with the other SKSE logs.
-- The regular Skyrim Special Edition/Skyrim.ini and profile INIs stay independent.

-- A path ending with "/" is a folder, any other a single file. Both sides must be the same kind.
local STRAY <const> = moon.path.DOCUMENTS .. "/My Games/Skyrim.INI/"
local LOGS <const> = moon.path.GAME_DOCUMENTS .. "/SKSE/Skyrim.INI/"

---@type moon.Plugin
return {
  id = "skyrim_ini_redirect",
  name = "Skyrim SE - SKSE Skyrim.INI folder redirect",
  version = "3.0.0",
  moon_version = "0.5",
  author = "moon_vfs",
  license = "MIT OR Apache-2.0",
  description = "Redirects the My Games/Skyrim.INI folder to My Games/Skyrim Special Edition/SKSE/Skyrim.INI. Requires usvfs.",
  games = { "skyrimse" },
  -- Both sides of the redirect: the user sees and allows exactly these paths.
  permissions = { redirect = { STRAY, LOGS } },
  on = {
    before_run = function(_, run)
      -- [path the program opens] = path that is really read and written, for this run only.
      -- The backing folder is created if missing. Files already in the real My Games/Skyrim.INI
      -- stay visible and are still written there.
      run.path_redirects[STRAY] = LOGS
    end,
  },
}
