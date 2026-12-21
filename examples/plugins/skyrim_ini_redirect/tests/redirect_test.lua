local t = require("moon.test")
local plugin = require("init")
local before_run = assert(assert(plugin.on).before_run)

t.case("only the stray INI is redirected", function()
  t.eq(plugin.games, { "skyrimse" })
  t.eq(plugin.permissions, { "file_redirect" })
  local run = t.run { program = "skse64_loader.exe" }
  run.file_redirects["%GAME_PATH%/cache.dat"] = "%OVERWRITE%/test.bin"
  before_run(t.ctx(), run)
  t.eq(run.file_redirects, { ["%DOCUMENTS%/My Games/Skyrim.INI"] = "%GAME_DOCUMENTS%/SKSE/Skyrim.INI", ["%GAME_PATH%/cache.dat"] = "%OVERWRITE%/test.bin" })
  t.eq(run.program, "skse64_loader.exe")
end)
