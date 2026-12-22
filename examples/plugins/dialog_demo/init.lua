-- Tools menu › Dialog demo: the three dialogs a plugin can open, one after another.
---The fields of the form below.
---@class dialog_demo.Answer
---@field name string
---@field count number
---@field loud boolean
---@field color string

---@type moon.Plugin
return {
  id = "dialog_demo",
  name = "Dialog demo",
  version = "1.0.0",
  moon_version = "0.5",
  author = "moon_vfs",
  description = "Tools menu › Dialog demo: a form, a choice and a confirmation, then the answers.",
  license = "MIT OR Apache-2.0",

  tool = {
    title = "Dialog demo",
    run = function(ctx)
      ---@type dialog_demo.Answer?
      local answer = ctx.ui.ask {
        title = "Dialog demo",
        fields = {
          { id = "name", kind = "text", label = "Name", default = "pak mods" },
          { id = "count", kind = "number", label = "How many", default = 3, min = 1, max = 10 },
          { id = "loud", kind = "bool", label = "Loud" },
          { id = "color", kind = "choice", label = "Color", choices = { "red", "green", "blue" } },
        },
      }
      if not answer then return ctx.ui.notify("Dialog demo: cancelled") end

      local _, fruit = ctx.ui.choose { title = "Pick one", text = "Which fruit?", choices = { "apple", "melon", "kiwi" } }
      local sure = ctx.ui.confirm { title = "Last question", text = "Show the answers?" }
      if not sure then return end
      local text = ("%s × %d, %s, %s"):format(answer.name, answer.count, answer.color, fruit or "no fruit")
      ctx.ui.notify(answer.loud and text:upper() or text)
    end,
  },
}
