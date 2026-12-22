-- Adds arguments to every launch, and reports how the program ended.
---The settings below, as `ctx.settings` holds them.
---@class launch_args.Settings
---@field args string
---@field cancel boolean

---@type moon.Plugin<launch_args.Settings>
return {
  id = "launch_args",
  name = "Launch arguments",
  version = "1.1.0",
  moon_version = "0.5",
  author = "moon_vfs",
  description = "Adds the arguments below to every program run from moon_vfs. Leave empty to change nothing.",
  license = "MIT OR Apache-2.0",

  settings = {
    { id = "args", kind = "text", label = "Arguments (space separated)", default = "" },
    { id = "cancel", kind = "bool", label = "Cancel every launch (to try before_run)", default = false },
  },

  -- What before_run changes of the run: without it, the change is ignored and logged.
  permissions = { launch = { "args" } },

  on = {
    before_run = function(ctx, run)
      if ctx.settings.cancel then
        ctx.ui.notify("launch_args: launch cancelled")
        return false
      end
      for arg in ctx.settings.args:gmatch("%S+") do
        run.args[#run.args + 1] = arg
      end
    end,
    after_run = function(ctx, run, exit_code)
      ctx.log.info(("%s ended with %s"):format(run.program, tostring(exit_code)))
    end,
  },
}
