-- 600 normal-mapped stones, 24 occluders, 12 lights going round (the
-- first four cast shadows).
local LAMPS = 12

function ready(self)
  local stones = self:get_node("Stones")
  for i = 0, 599 do
    local s = tree.spawn("scenes/stone.escene", stones)
    s.position = vec2((i % 30) * 32 + 16, (i // 30) * 27 + 14)
  end
  local blocks = self:get_node("Blocks")
  for i = 0, 23 do
    local b = tree.spawn("scenes/block.escene", blocks)
    b.position = vec2((i % 8) * 120 + 60, (i // 8) * 180 + 90)
  end
  self.lamps = {}
  local lamps = self:get_node("Lamps")
  for i = 1, LAMPS do
    local l = tree.spawn("scenes/lamp.escene", lamps)
    l.shadows = i <= 4
    table.insert(self.lamps, l)
  end
  self.t = 0
end

function process(self, dt)
  self.t += dt
  for i, l in self.lamps do
    local a = self.t * (0.4 + i * 0.05) + i
    local cx = ((i - 1) % 4) * 240 + 120
    local cy = ((i - 1) // 4) * 180 + 90
    l.position = vec2(cx + math.cos(a) * 90, cy + math.sin(a) * 60)
  end
end
