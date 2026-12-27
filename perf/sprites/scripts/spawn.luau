-- 4000 sprites in a grid, two textures in runs of ten, under one parent
-- that turns: every sprite's place changes each frame.
local COUNT = 4000

function ready(self)
  local field = self:get_node("Field")
  for i = 0, COUNT - 1 do
    local scene = if (i // 10) % 2 == 0 then "scenes/stone.escene" else "scenes/flame.escene"
    local s = tree.spawn(scene, field)
    s.position = vec2((i % 80) * 14 - 553, (i // 80) * 14 - 343)
  end
end

function process(self, dt)
  local field = self:get_node("Field")
  field.rotation += dt * 0.2
end
