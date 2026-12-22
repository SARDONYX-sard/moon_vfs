-- A Tools menu entry with settings, translated (locales/en.json, ja.json): shows what a
-- plugin sees of the open instance.

---The settings below, as `ctx.settings` holds them.
---@class hello_tool.Settings
---@field greeting string
---@field only_enabled boolean

---@type moon.Plugin<hello_tool.Settings>
return {
  id = "hello_tool",
  name = "@name",
  version = "1.0.0",
  -- The moon_vfs versions it works with (SemVer): 0.5.x. Several: ">=0.5, <0.7".
  moon_version = "0.5",
  author = "moon_vfs",
  description = "@description",
  license = "MIT OR Apache-2.0",

  settings = {
    { id = "greeting", kind = "text", label = "@settings.greeting", default = "Hello" },
    { id = "only_enabled", kind = "bool", label = "@settings.only_enabled", default = true },
  },

  tool = {
    title = "@tool",
    run = function(ctx)
      local count = 0
      for _, mod in ipairs(ctx.mods.list()) do
        if mod.enabled or not ctx.settings.only_enabled then count = count + 1 end
      end
      ctx.ui.notify(ctx.tr("counted", {
        greeting = ctx.settings.greeting,
        game = ctx.game.name,
        profile = ctx.profile.name,
        count = count,
      }))
    end,
  },

  on = {
    instance_opened = function(ctx) ctx.log.info("opened " .. ctx.instance.name) end,
    mod_toggled = function(ctx, names, enabled)
      ctx.log.info(table.concat(names, ", ") .. (enabled and " on" or " off"))
    end,
  },
}
