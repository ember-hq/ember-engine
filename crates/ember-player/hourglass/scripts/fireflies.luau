-- Three hundred fireflies, all moved by this one script.
local COUNT = 300

function ready(self)
  self.flies = {}
  for i = 1, COUNT do
    local fly = tree.new("Shape2D", {
      shape = "Circle", radius = 1.6 + i % 3 * 0.5, blend = "Add", z = 30,
      color = { r = 1, g = 0.85, b = 0.45, a = 0.8 },
    }, self)
    self.flies[i] = { node = fly, x = (i * 619) % 1920, y = 80 + (i * 353) % 880, k = 0.3 + i % 7 * 0.09 }
  end
end

function process(self, dt)
  local t = time.now()
  for i, f in self.flies do
    f.node.position = vec2(f.x + math.sin(t * f.k + i) * 46, f.y + math.cos(t * f.k * 1.3 + i * 2) * 34)
  end
end
