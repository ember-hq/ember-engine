-- A ramp (ADR-130), the bunny test: sprites of one texture, each moved
-- every frame by this one script (a read of nothing, a write of
-- `position`), bouncing off the window's edges. What a swarm costs when
-- a game moves it from Luau.
local STEPS = { 1000, 2000, 5000, 10000, 20000, 50000 }
local STEP_FRAMES = 90
local PER_FRAME = 2500
local W, H = 960, 540

local sprites, xs, ys, vxs, vys = {}, {}, {}, {}, {}

function ready(self)
  self.frame = 0
end

function process(self, dt)
  self.frame += 1
  local want = STEPS[math.min((self.frame - 1) // STEP_FRAMES + 1, #STEPS)]
  local field = self:get_node("Field")
  local made = 0
  while #sprites < want and made < PER_FRAME do
    local x, y = math.random() * W, math.random() * H
    local s = tree.new("Sprite", {
      texture = "art/stone.png",
      scale = vec2(0.25, 0.25),
      position = vec2(x, y),
    }, field)
    local i = #sprites + 1
    sprites[i] = s
    xs[i], ys[i] = x, y
    vxs[i], vys[i] = (math.random() - 0.5) * 240, (math.random() - 0.5) * 240
    made += 1
  end
  for i = 1, #sprites do
    local x, y = xs[i] + vxs[i] * dt, ys[i] + vys[i] * dt
    if x < 0 or x > W then
      vxs[i] = -vxs[i]
    end
    if y < 0 or y > H then
      vys[i] = -vys[i]
    end
    xs[i], ys[i] = x, y
    sprites[i].position = vec2(x, y)
  end
end
