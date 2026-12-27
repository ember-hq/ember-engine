-- The fell check (v0.5 wave 3). The ground is made chunk by chunk from
-- the Hills noise layer. The tree is a rigid body whose carvable trunk
-- is its shape, on a hinge at the stump: the hinge's motor is the wood
-- that still holds it. A click right of the trunk chops the notch, left
-- of it the back cut, always at the cut's height; the thinner the wood
-- left, the weaker the motor, until the leaning tree tips over. When the
-- notch closes (the hinge's upper limit) the hinge breaks and the tree
-- falls free. A click on the fallen trunk saws it into two logs.
export = { bites = 0, saws = 0, logs = 1, fallen = false, wood = 14 }

local CELL = 8
local TRUNK_W, TRUNK_H = 14, 120
-- The torque (N·m) the whole wood holds, far more than the leaning
-- tree's weight pulls with (about 150), less than the hinge's break
-- torque reads. It falls with the square of the wood left past the hinge.
local HOLD = 3000
-- The trunk's picture rows where it is cut (near its foot).
local CUT_ROW = 112
local LEAN = math.rad(3)

local high = true

local function trunk(self)
  return self:get_node("Tree/Trunk")
end

-- The fewest solid pixels left across the trunk near the cut.
local function wood_left(self)
  local t = trunk(self)
  local least = TRUNK_W
  for row = CUT_ROW - 8, CUT_ROW + 6 do
    least = math.min(least, t:count_solid(0, row, TRUNK_W, 1))
  end
  return least
end

-- The ground: each column's top from the noise, snow, soil, then stone.
function make_chunk(self, cx, cy, x, y, w, h)
  local map = self:get_node("Ground")
  local hills = self:get_node("Hills")
  for col = x, x + w - 1 do
    local top = math.floor(hills:sample(col * CELL + CELL / 2) / CELL)
    if top >= y and top < y + h then
      map:set_cell(col, top, "snow")
    end
    for row = math.max(top + 1, y), math.min(top + 3, y + h - 1) do
      map:set_cell(col, row, "soil")
    end
    local from = math.max(top + 4, y)
    if from < y + h then
      map:fill_rect(col, from, 1, y + h - from, "stone")
    end
  end
end

function ready(self)
  self:connect("Ground", "chunk_needed", "make_chunk")
  self:connect("Hinge", "broken", "on_broken")
  self:connect("Tree/Trunk", "split", "on_split")
  -- Stand the stump on the ground, and the tree on the stump, leaning a
  -- little toward the notch side.
  local stump = self:get_node("Stump")
  local x = stump.position.x
  local ground = math.floor(self:get_node("Hills"):sample(x) / CELL) * CELL
  stump.position = vec2(x, ground - 5)
  local foot = vec2(x, ground - 10)
  self:get_node("Hinge").position = foot
  local tree = self:get_node("Tree")
  tree.rotation = LEAN
  tree.position = foot + vec2(math.sin(LEAN), -math.cos(LEAN)) * (TRUNK_H / 2)
end

-- One axe stroke at the cut's height from the side of `at`. The notch
-- (the right, where the tree leans) goes in to half the trunk; the back
-- cut goes on, but never takes the last 4 pixels of wood.
local function chop(self, at)
  local t = trunk(self)
  local wood = wood_left(self)
  local side = if t:to_pixel(at).x < TRUNK_W / 2 then -1 else 1
  local keep = if side > 0 then TRUNK_W / 2 else 4
  local depth = math.min(3, wood - keep)
  if depth < 1 then
    return
  end
  local mid = t:global_position()
  local tree = self:get_node("Tree")
  -- The cut row's middle, in the world (the trunk leans).
  local down = CUT_ROW - TRUNK_H / 2
  local r = tree.rotation
  local centre = mid + vec2(-math.sin(r), math.cos(r)) * down
  local from = centre + vec2(side * 24, if high then -4 else 3)
  high = not high
  if t:bite(from, centre - from, depth, 8) > 0 then
    self.bites += 1
    self.wood = wood_left(self)
    -- The hinge's motor is the wood that still holds: it lets go when
    -- the last 4 pixels (the hinge wood) are all that is left.
    local left = math.max(self.wood - 4, 0) / (TRUNK_W - 4)
    self:get_node("Hinge").max_motor_torque = HOLD * left * left
    tree.sleeping = false
    print("fell:", "bite", self.wood)
  end
end

-- A saw cut across the fallen trunk at `at`.
local function saw(self, at)
  for _, path in { "Tree/Trunk", "Tree_1/Trunk_1" } do
    local t = self:get_node(path)
    if t then
      local p = t:to_pixel(at)
      if t:pixel_solid(p.x, p.y) then
        local r = t:parent().rotation
        local across = vec2(math.cos(r), math.sin(r)) * 20
        t:carve_line(at - across, at + across, 3)
        self.saws += 1
        print("fell:", "saw", path)
        return
      end
    end
  end
end

local function cut(self, at)
  if self.fallen then
    saw(self, at)
  else
    chop(self, at)
  end
end

function process(self, dt)
  if input.pressed("cut") then
    cut(self, input.pointer_world())
  end
  for _, g in input.gestures() do
    if g.kind == "tap" then
      cut(self, input.to_world(g.position))
    end
  end
end

function on_broken(self)
  self.fallen = true
  print(string.format("fell: the hinge broke at %.0f degrees", self:get_node("Hinge"):angle()))
end

function on_split(self, pieces)
  self.logs += #pieces
  print("fell:", "split", #pieces)
end
