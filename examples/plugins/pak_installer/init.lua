-- Unreal Engine 4/5 pak mods: the .pak (with its .utoc/.ucas) goes to
-- <Game>/Content/Paks/~mods/, the folder UE games load mod paks from.
--
-- moon_vfs does this without a plugin too (its placement rules for UE games): this one is
-- an example of the installer API, with a setting for another folder (LogicMods, ...).

---The settings below, as `ctx.settings` holds them.
---@class pak_installer.Settings
---@field folder string

local PAK <const> = { pak = true, utoc = true, ucas = true }
local DOCS <const> = { txt = true, md = true, pdf = true, jpg = true, png = true, url = true }

---@param name string
---@return string?
local function ext(name)
  local e = name:match("%.([^./]+)$")
  return e and e:lower()
end

---The game's `<Game>/Content/Paks`, not the engine's.
---@param ctx moon.Ctx<pak_installer.Settings>
---@return string?
local function paks_dir(ctx)
  for _, dir in ipairs(ctx.game.glob("*/Content/Paks")) do
    if not dir:lower():match("^engine/") then return dir end
  end
end

---@type moon.Plugin<pak_installer.Settings>
return {
  id = "pak_installer",
  name = "UE pak installer",
  version = "2.0.0",
  moon_version = "0.5",
  author = "moon_vfs",
  description = "Unreal Engine 4/5 games: puts .pak/.utoc/.ucas files in <Game>/Content/Paks/~mods/. "
    .. "Archives with anything else than paks and documentation are left to the built-in install.",
  license = "MIT OR Apache-2.0",

  settings = {
    { id = "folder", kind = "text", label = "Folder in Content/Paks", default = "~mods" },
  },

  installer = {
    priority = 50,
    supported = function(tree, ctx)
      local paks = 0
      for _, file in ipairs(tree:files()) do
        local e = ext(file:name())
        if e and PAK[e] then
          paks = paks + 1
        elseif not (e and DOCS[e]) then
          return false
        end
      end
      return paks > 0 and paks_dir(ctx) ~= nil
    end,
    install = function(tree, ctx)
      local target = assert(paks_dir(ctx)) .. "/" .. ctx.settings.folder
      for _, file in ipairs(tree:files()) do
        local e = ext(file:name())
        if e and PAK[e] then
          file:move_to(target .. "/" .. file:name())
        else
          file:remove()
        end
      end
      ctx.log.info("paks placed in " .. target)
      return tree
    end,
  },
}
