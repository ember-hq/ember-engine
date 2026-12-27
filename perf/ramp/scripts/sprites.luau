-- A ramp (ADR-130): sprites of one texture, scattered and overlapping,
-- under a parent that moves, so each one's place changes every frame
-- and no script runs for them. `ember-editor perf` times the frames of
-- each step; a step is the frames where the tree's size holds.
local STEPS = { 1000, 2000, 5000, 10000, 20000, 50000 }
local STEP_FRAMES = 90
local PER_FRAME = 2500

function ready(self)
  self.count = 0
  self.frame = 0
end

function process(self, dt)
  self.frame += 1
  local want = STEPS[math.min((self.frame - 1) // STEP_FRAMES + 1, #STEPS)]
  local field = self:get_node("Field")
  local made = 0
  while self.count < want and made < PER_FRAME do
    tree.new("Sprite", {
      texture = "art/stone.png",
      scale = vec2(0.25, 0.25),
      position = vec2(math.random() * 940 + 10, math.random() * 520 + 10),
    }, field)
    self.count += 1
    made += 1
  end
  local t = self.frame * 0.05
  field.position = vec2(math.sin(t) * 6, math.cos(t) * 6)
end
