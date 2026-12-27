-- A ramp (ADR-130): plain Node2Ds in chains twenty deep (each the
-- child of the one before), under one parent that moves: the same
-- count as the `nodes` ramp, the tree deep instead of flat.
local STEPS = { 1000, 10000, 50000, 100000 }
local STEP_FRAMES = 90
local PER_FRAME = 5000
local DEPTH = 20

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
    local above = field
    for d = 1, DEPTH do
      above = tree.new("Node2D", { position = vec2(1, 1) }, above)
    end
    self.count += DEPTH
    made += DEPTH
  end
  local t = self.frame * 0.05
  field.position = vec2(math.sin(t) * 6, math.cos(t) * 6)
end
