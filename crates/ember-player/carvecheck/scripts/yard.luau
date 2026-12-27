-- The carve check (v0.5 C1). A click (or a tap) left of the trunk's
-- middle swings the axe from the left, right of it from the right; the
-- strokes go high then low, so a V notch opens on that side. A click on a log saws
-- straight down through it: it splits, and the new piece moves aside.
export = { bites = 0, saws = 0, pieces = 0 }

local high = true
local last_saw = 0

local function chop(self, at)
  local trunk = self:get_node("Tree/Trunk")
  local middle = trunk:global_position()
  local side = if at.x < middle.x then -1 else 1
  -- From outside the trunk, on the clicked side, toward the trunk's
  -- middle at the click's height: high strokes come down into the wood,
  -- low ones go up, so the bites meet in a V that deepens stroke by
  -- stroke.
  local from = vec2(middle.x + side * 30, at.y + (if high then -9 else 4))
  high = not high
  local aim = vec2(middle.x, at.y) - from
  local taken = trunk:bite(from, aim, 5, 10)
  if taken > 0 then
    self.bites = self.bites + 1
    print("carve:", "bite", taken)
  end
end

local function saw(self, at)
  for _, log in ipairs(tree.group("logs")) do
    local p = log:to_pixel(at)
    if log:pixel_solid(p.x, p.y) then
      last_saw = at.x
      log:carve_line(vec2(at.x, at.y - 40), vec2(at.x, at.y + 40), 2)
      self.saws = self.saws + 1
      print("carve:", "saw", log:node_name())
      return true
    end
  end
  return false
end

local function cut(self, at)
  if not saw(self, at) then
    chop(self, at)
  end
end

function ready(self)
  self:connect("Log", "split", "on_split")
  self:connect("OldLog", "split", "on_split")
end

function process(self, dt)
  if input.pressed("cut") then
    cut(self, input.pointer_world())
  end
  for _, g in ipairs(input.gestures()) do
    if g.kind == "tap" then
      cut(self, input.to_world(g.position))
    end
  end
end

-- The new piece moves 3 pixels away from the saw cut, so the kerf shows,
-- and can be sawn again.
function on_split(self, pieces)
  for _, piece in ipairs(pieces) do
    local side = if piece:global_position().x < last_saw then -1 else 1
    piece.position = piece.position + vec2(side * 3, 0)
    piece:add_to_group("logs")
    self:connect(piece, "split", "on_split")
    self.pieces = self.pieces + 1
    print("carve:", "split", piece:node_name(), piece:area())
  end
end
