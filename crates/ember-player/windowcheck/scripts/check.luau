-- The window check (docs/guides/untouched-platforms.md). Four slots at
-- the bottom; the lit one moves every PHASE seconds, so a program that
-- looks at the screen can tell that new frames keep reaching it. After
-- the last slot the game says how many frames it ran and ends by itself.
-- Nothing else moves: within a phase every frame is the same picture.
local PHASE = 1.5 -- seconds a slot stays lit
local SLOTS = 4
local LIT = { r = 0.95, g = 0.95, b = 0.95, a = 1 }
local DARK = { r = 0.12, g = 0.12, b = 0.14, a = 1 }

local frames = 0
local elapsed = 0
local phase = -1

local function say(text)
  print("windowcheck: " .. text)
end

function ready(self)
  local size = tree.view_size()
  say(string.format("ready %d %d", size.x, size.y))
end

function process(self, dt)
  frames += 1
  elapsed += dt
  local now = math.floor(elapsed / PHASE)
  if now >= SLOTS then
    say(string.format("done frames=%d", frames))
    tree.quit()
    return
  end
  if now ~= phase then
    phase = now
    for i = 0, SLOTS - 1 do
      self:get_node("Slot" .. i).color = if i == phase then LIT else DARK
    end
    say(string.format("phase %d frame %d", phase, frames))
  end
end
