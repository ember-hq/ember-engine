-- A critter hops about on the sand, and digs itself out of it.
function ready(self)
  self.wait = math.random() * 2
  self.way = if math.random() < 0.5 then -1 else 1
  self.home = if self.position.x < 960 then 0 else 1480
end

function physics_process(self, dt)
  self.wait -= dt
  if self.wait > 0 then
    return
  end
  self.wait = 0.5 + math.random() * 1.6
  local x = self.position.x - self.home
  if x < 90 then
    self.way = 1
  elseif x > 370 then
    self.way = -1
  elseif math.random() < 0.2 then
    self.way = -self.way
  end
  self.linear_velocity = vec2(self.way * (50 + math.random() * 90), -190 - math.random() * 170)
  self:get_node("Picture").flip_h = self.way < 0
end
