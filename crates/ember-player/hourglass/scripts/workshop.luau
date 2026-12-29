-- The workshop: pours the sand, keeps it going round, and counts.
local ALL = 100000
local IN_GLASS = 62000
local CRITTERS = 200
local CRATES = 20
-- Sand leaves the heaps through holes in the floor, and comes back out
-- of the pipe above.
local HOLES = {
  vec2(70, 1058), vec2(210, 1058), vec2(350, 1058),
  vec2(1570, 1058), vec2(1710, 1058), vec2(1850, 1058),
}
local PIPES = { vec2(250, 116), vec2(1670, 116) }
local MOST_A_STEP = 55

local function shade(t)
  return { r = 0.93 - t * 0.2, g = 0.74 - t * 0.27, b = 0.42 - t * 0.12 }
end

function ready(self)
  local sand = self:get_node("Sand")
  self.sand = sand
  self.title = self:get_node("Title")
  self.shown = 0
  self.next = 1
  -- The upper half of the glass, in bands of colour.
  local y, band = 520, 0
  while sand:count_grains() < IN_GLASS and y > 90 do
    local up = 540 - y
    local half = math.min(24 + math.max(0, up - 12) * 1.15, math.sqrt(math.max(0, 474 ^ 2 - up ^ 2))) - 4
    sand:fill_grains(vec2(960 - half, y - 7.8), vec2(half * 2, 7.8), shade(band // 4 % 3 / 2))
    y -= 7.8
    band += 1
  end
  -- A heap on each side.
  local side = (ALL - sand:count_grains()) // 2
  for _, x in { 0, 1500 } do
    local before = sand:count_grains()
    local y = 1060
    while sand:count_grains() - before < side - 3000 and y > 700 do
      sand:fill_grains(vec2(x + 2, y - 7.8), vec2(416, 7.8), shade((1060 - y) // 24 % 3 / 2))
      y -= 7.8
    end
  end
  math.randomseed(4)
  local function place(i)
    local x = math.random(40, 400)
    return vec2(if i % 2 == 0 then x else 1920 - x, math.random(700, 880))
  end
  for i = 1, CRITTERS do
    local c = tree.spawn("scenes/critter.escene", self)
    c.position = place(i)
    c:get_node("Picture").texture = `art/critter{i % 4}.png`
  end
  for i = 1, CRATES do
    tree.spawn("scenes/crate.escene", self).position = place(i)
  end
end

function physics_process(self, dt)
  local sand = self.sand
  for _, hole in HOLES do
    sand:remove_grains(hole, 13)
  end
  for i, pipe in PIPES do
    local missing = ALL - sand:count_grains()
    local n = math.min(MOST_A_STEP, missing // (#PIPES + 1 - i))
    if n > 0 then
      sand:pour_grains(pipe, 22, n, vec2(0, 260), shade(math.floor(time.now() / 3) % 3 / 2))
    end
  end
  if input.mouse_down("left") then
    sand:blast_grains(input.pointer_world(), 130, -60)
  elseif input.mouse_down("right") then
    sand:blast_grains(input.pointer_world(), 130, 90)
  end
end

function process(self, dt)
  self.shown -= time.real_delta()
  if self.shown > 0 then
    return
  end
  self.shown = 0.5
  local f = perf.frame()
  local grains = tostring(self.sand:count_grains()):reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "")
  self.title.text = string.format(
    "%s grains of sand  ·  %d nodes  ·  %.0f fps  ·  physics %.1f ms, whole frame %.1f ms",
    grains, f.nodes, f.fps, f.physics, f.total
  )
end
