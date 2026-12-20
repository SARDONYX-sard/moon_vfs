local t = require("moon.test")
local plugin = require("init")
local before_run = assert(assert(plugin.on).before_run)

t.case("only the stray INI is redirected", function()
  t.eq(plugin.games, { "skyrimse" })
  t.eq(plugin.permissions, { "ini_redirect" })
  local run = t.run { program = "skse64_loader.exe" }
  run.ini_redirects["Other.ini"] = "Other"
  before_run(t.ctx(), run)
  t.eq(run.ini_redirects, { ["Skyrim.INI"] = "SKSE", ["Other.ini"] = "Other" })
  t.eq(run.program, "skse64_loader.exe")
end)
