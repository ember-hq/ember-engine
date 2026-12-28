-- The gamepad check (docs/guides/untouched-platforms.md). One
-- `padcheck:` line each time something a script can read of the pads
-- changes: how many there are, a button, a stick, a trigger, the "jump"
-- action. Start ends the game; so does a minute with no Start.
local BUTTONS = {
  "South", "East", "West", "North", "LeftBumper", "RightBumper",
  "LeftTrigger", "RightTrigger", "Select", "Start", "LeftThumb",
  "RightThumb", "DPadUp", "DPadDown", "DPadLeft", "DPadRight",
}
local LIMIT = 60 -- seconds

local elapsed = 0
local count = -1
local was = {}

local function say(text)
  print("padcheck: " .. text)
end

-- To one decimal, and never "-0.0".
local function tenth(v)
  return math.floor(v * 10 + 0.5) / 10
end

-- Say `text` when it is not what `what` last was.
local function changed(what, text)
  if was[what] ~= text then
    was[what] = text
    say(what .. " " .. text)
  end
end

function ready(self)
  say("ready")
end

function process(self, dt)
  elapsed += dt
  local pads = input.gamepads()
  if #pads ~= count then
    count = #pads
    say(string.format("pads %d %s", count, table.concat(pads, " + ")))
  end
  for _, button in BUTTONS do
    if input.button_pressed(button) then
      say("pressed " .. button)
    end
    if input.button_released(button) then
      say("released " .. button)
    end
  end
  if input.pressed("jump") then
    say("action jump")
  end
  for _, side in { "left", "right" } do
    local stick = input.stick(side)
    changed("stick " .. side, string.format("%.1f %.1f", tenth(stick.x), tenth(stick.y)))
    changed("trigger " .. side, string.format("%.1f", tenth(input.trigger(side))))
  end
  if input.button_pressed("Start") then
    say("done")
    tree.quit()
  elseif elapsed > LIMIT then
    say("timeout")
    tree.quit()
  end
end
