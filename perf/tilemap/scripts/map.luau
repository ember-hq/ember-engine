-- A 512×256 map (131,072 cells, most of them solid) made when the scene
-- starts; the camera pans across it.
local W, H = 512, 256

function ready(self)
  local rows = {}
  for y = 0, H - 1 do
    local row = table.create(W)
    for x = 0, W - 1 do
      local n = (x * 7 + y * 13 + (x // 9) * (y // 5)) % 11
      row[x + 1] = if n < 2 then " " elseif n < 7 then "#" else "~"
    end
    rows[y + 1] = table.concat(row)
  end
  self:get_node("Map").rows = rows
  self.camera = self:get_node("Camera2D")
  self.t = 0
end

function process(self, dt)
  self.t += dt
  local span = W * 12 - 960
  local x = (self.t * 400) % span
  local y = (math.sin(self.t * 0.5) * 0.5 + 0.5) * (H * 12 - 540)
  self.camera.position = vec2(480 + x, 270 + y)
end
