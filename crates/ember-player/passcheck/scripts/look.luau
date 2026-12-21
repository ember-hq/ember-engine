-- Keys 1 to 4 switch the passes on and off, 5 changes the hero's palette
-- (a tween-able parameter), 6 changes the colour table from Luau.
local tables = { "art/lut_evening.png", "art/lut_night.png", "art/lut_sepia.png", "" }
local table_at = 1
local variant = 0

local function say(...)
  print("look:", ...)
end

function process(self, dt)
  local names = { "Grade", "Dither", "Grain", "Edges" }
  for i, name in ipairs(names) do
    if input.pressed("fx" .. i) then
      local pass = self:get_node(name)
      pass.visible = not pass.visible
      say(name, pass.visible)
    end
  end
  local hero = self:get_node("Hero")
  if input.pressed("fx5") then
    variant = (variant + 1) % 4
    hero:set_material_param("variant", variant)
    say("palette", variant)
  end
  if input.pressed("fx6") then
    table_at = table_at % #tables + 1
    self:get_node("Grade"):set_material_param("lut", tables[table_at])
    say("table", tables[table_at])
  end
  hero.position = hero.position + vec2(input.axis("left", "right") * 40 * dt, 0)
end
