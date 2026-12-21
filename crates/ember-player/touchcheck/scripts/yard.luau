-- The touch check (v0.5 H1). The stick or the arrow keys move the ember,
-- the button or Space makes it hop. Outside the controls: a tap moves the
-- ember there, a double tap sets its size back, a long press changes its
-- colour, a drag or a two-finger pan pushes it, a pinch sizes it, and a
-- swipe throws it. The last gesture is written at the top.
local size = 1
local size_at_pinch = 1
local hop = 0
local throw = vec2(0, 0)
local colours = {
  { r = 1, g = 0.55, b = 0.2, a = 1 },
  { r = 0.4, g = 0.8, b = 1, a = 1 },
  { r = 0.7, g = 1, b = 0.45, a = 1 },
}
local colour = 1

local function say(self, text)
  self:get_node("Hud/Ui/Said").text = text
  print("touch:", text)
end

function process(self, dt)
  local ember = self:get_node("Ember")
  local move = input.vector("left", "right", "up", "down")
  local at = ember.position + move * 180 * dt + throw * dt
  throw = throw * math.max(0, 1 - 4 * dt)
  if input.pressed("jump") then
    hop = 0.3
    say(self, "jump")
  end
  hop = math.max(0, hop - dt)
  for _, g in ipairs(input.gestures()) do
    if g.kind == "tap" then
      at = input.to_world(g.position)
    elseif g.kind == "double_tap" then
      size = 1
    elseif g.kind == "long_press" then
      colour = colour % #colours + 1
      ember.color = colours[colour]
    elseif g.kind == "drag" or g.kind == "pan" then
      at = at + g.delta
    elseif g.kind == "pinch" then
      if g.phase == "started" then
        size_at_pinch = size
      end
      size = math.clamp(size_at_pinch * g.scale, 0.4, 4)
    elseif g.kind == "swipe" then
      throw = g.velocity * 0.5
    end
    if g.phase ~= "changed" then
      local text = g.kind .. " " .. g.phase
      if g.direction then
        text = text .. " " .. g.direction .. " " .. math.floor(g.speed) .. "/s"
      elseif g.kind == "pinch" then
        text = text .. string.format(" x%.2f", g.scale)
      end
      say(self, text)
    end
  end
  local view = tree.view_size()
  ember.position = vec2(math.clamp(at.x, 0, view.x), math.clamp(at.y, 0, view.y))
  local s = size * (1 + hop)
  ember.scale = vec2(s, s)
  local stick = self:get_node("Hud/Ui/Stick")
  self:get_node("Hud/Ui/Stick value").text =
    string.format("stick %.2f, %.2f", stick.value.x, stick.value.y)
end
