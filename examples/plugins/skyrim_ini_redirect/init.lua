-- Skyrim.INI is a folder despite its name: some SKSE plugins create it and write SKSE/*.log there.
-- This shows it as an existing folder and keeps its new files with the other SKSE logs.
-- The regular Skyrim Special Edition/Skyrim.ini and profile INIs stay independent.
---@type moon.Plugin
return {
  id = "skyrim_ini_redirect",
  name = "Skyrim SE - SKSE Skyrim.INI folder redirect",
  version = "3.0.0",
  author = "moon_vfs",
  license = "MIT OR Apache-2.0",
  description = "Redirects the My Games/Skyrim.INI folder to My Games/Skyrim Special Edition/SKSE/Skyrim.INI. Requires usvfs.",
  games = { "skyrimse" },
  -- Without this grant the host ignores path_redirects.
  permissions = { "path_redirect" },
  on = {
    before_run = function(_, run)
      -- [path the program opens] = path that is really read and written, for this run only.
      -- Roots: %DOCUMENTS%, %GAME_DOCUMENTS%, %GAME_PATH%, %PROFILE%, %OVERWRITE%.
      --
      -- Folder: end both paths with "/". The backing folder is created if missing.
      -- Files already in the real My Games/Skyrim.INI stay visible and are still written there.
      run.path_redirects["%DOCUMENTS%/My Games/Skyrim.INI/"] = "%GAME_DOCUMENTS%/SKSE/Skyrim.INI/"

      -- Single file: no trailing "/". The names may differ.
      -- run.path_redirects["%GAME_PATH%/config/settings.json"] = "%PROFILE%/custom/options.json"
    end,
  },
}
