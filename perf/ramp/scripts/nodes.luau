-- A ramp (ADR-130): plain Node2Ds, all right under one parent that
-- moves. Nothing is drawn and no script runs for them: what the tree
-- itself costs per node, each frame.
local STEPS = { 1000, 10000, 50000, 100000 }
local STEP_FRAMES = 90
local PER_FRAME = 5000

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
    tree.new("Node2D", { position = vec2(self.count % 100, self.count // 100) }, field)
    self.count += 1
    made += 1
  end
  local t = self.frame * 0.05
  field.position = vec2(math.sin(t) * 6, math.cos(t) * 6)
end
