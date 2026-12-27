-- 32 emitters of up to 400 particles each (about 12,000 alive once the
-- first two seconds have passed); every other one glows (Add).
function ready(self)
  for i = 0, 31 do
    local e = tree.spawn("scenes/emitter.escene", self)
    e.position = vec2((i % 8) * 120 + 60, (i // 8) * 130 + 100)
    e.seed = i + 1
    if i % 2 == 1 then
      e.blend = "Add"
    end
  end
end
