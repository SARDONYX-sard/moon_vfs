-- Redirect the stray INI only for programs launched in the Skyrim SE instance.
-- The regular Skyrim Special Edition/Skyrim.ini and profile INIs stay independent.
---@type moon.Plugin
return {
  id = "skyrim_ini_redirect",
  name = "Skyrim SE - SKSE INI redirect",
  version = "2.0.0",
  author = "moon_vfs",
  license = "MIT OR Apache-2.0",
  description = "Redirects My Games/Skyrim.INI to My Games/Skyrim Special Edition/SKSE/Skyrim.INI. Requires usvfs.",
  games = { "skyrimse" },
  permissions = { "file_redirect" },
  on = {
    before_run = function(_, run)
      run.file_redirects["%DOCUMENTS%/My Games/Skyrim.INI"] = "%GAME_DOCUMENTS%/SKSE/Skyrim.INI"
    end,
  },
}
