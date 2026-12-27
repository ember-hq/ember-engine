-- Wanders round where it started: a property read and write, and some
-- maths, every frame.
function ready(self)
  self.home = self.position
  -- Seven speeds, from where it stands.
  self.speed = 0.5 + ((self.home.x + self.home.y) % 7) * 0.25
  self.t = 0
end

function process(self, dt)
  self.t += dt * self.speed
  local h = self.home
  self.position = vec2(h.x + math.sin(self.t) * 12, h.y + math.cos(self.t * 1.3) * 12)
end
