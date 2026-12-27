-- The safe area check (v0.5 H2): write where the notch, the corners and
-- the home bar leave room, and which way up the screen is.
local shown = ""

local function round(x)
  return math.floor(x + 0.5)
end

function process(self)
  local area = window.safe_area()
  local text = string.format(
    "safe %d,%d %dx%d %s",
    round(area.position.x),
    round(area.position.y),
    round(area.size.x),
    round(area.size.y),
    window.orientation()
  )
  if text ~= shown then
    shown = text
    self:get_node("Hud/Ui/Area").text = text
    print("safe area:", text)
  end
end
