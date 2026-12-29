-- The glass: turns over by itself when it has run for a while.
local EVERY = 26
local TURN = 7

function ready(self)
  self.angle = 0
  self.from = 0
  self.turning = 0
  self.wait = EVERY
end

function physics_process(self, dt)
  local by_hand = input.axis("left", "right")
  if by_hand ~= 0 then
    self.angle += by_hand * 0.9 * dt
    self.turning = 0
    self.wait = EVERY
  elseif self.turning > 0 then
    self.turning = math.max(0, self.turning - dt)
    local t = 1 - self.turning / TURN
    self.angle = self.from + math.pi * t * t * (3 - 2 * t)
  else
    self.wait -= dt
    if self.wait <= 0 or input.pressed("turn") then
      self.from = self.angle
      self.turning = TURN
      self.wait = EVERY
    end
  end
  self.rotation = self.angle
end
