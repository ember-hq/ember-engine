-- 1500 scripted movers, and table work each frame: 2000 numbers made,
-- sorted and summed, and a string built and searched.
function ready(self)
  for i = 0, 1499 do
    local m = tree.spawn("scenes/mover.escene", self)
    m.position = vec2((i % 50) * 19 + 15, (i // 50) * 17 + 15)
  end
  self.frame = 0
end

function process(self, dt)
  self.frame += 1
  local values = table.create(2000)
  for i = 1, 2000 do
    values[i] = (i * 7919 + self.frame * 104729) % 10007
  end
  table.sort(values)
  local sum = 0
  for _, v in values do
    sum += v
  end
  local parts = table.create(200)
  for i = 1, 200 do
    parts[i] = tostring(values[i * 10])
  end
  local text = table.concat(parts, ",")
  self.found = string.find(text, tostring(sum % 97), 1, true) ~= nil
end
