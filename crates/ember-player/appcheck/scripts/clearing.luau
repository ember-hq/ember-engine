-- The app-life check (v0.5 H3, ADR-123). Saplings grow a ring a minute,
-- while the game plays and while it is away: in a hidden tab, a minimised
-- window, or closed. The grove is saved when the game is paused or
-- closed, and grown by the time away when it starts or comes back.
local GROW = 1 / 60 -- rings a second
local FULL = 10 -- rings at full size
local grove = { 0.5, 0, 0, 0, 0 } -- rings of each sapling; 0 is not planted yet

local function say(self, text)
  self:get_node("Hud/Ui/Said").text = text
  print("app:", text)
end

-- "2 h 05 min", "3 min 20 s", "12 s".
local function span(seconds)
  local s = math.floor(seconds)
  if s >= 3600 then
    return string.format("%d h %02d min", s // 3600, (s % 3600) // 60)
  elseif s >= 60 then
    return string.format("%d min %02d s", s // 60, s % 60)
  end
  return s .. " s"
end

local function grow(seconds)
  for i, rings in ipairs(grove) do
    if rings > 0 then
      grove[i] = math.min(FULL, rings + seconds * GROW)
    end
  end
end

local function show(self)
  for i, rings in ipairs(grove) do
    self:get_node("Sapling" .. i).radius = if rings > 0 then 4 + rings * 2 else 0
  end
end

local function save(self, why)
  storage.set("grove", grove)
  print("app:", "saved on " .. why)
end

local function plant(self)
  for i, rings in ipairs(grove) do
    if rings == 0 then
      grove[i] = 0.5
      say(self, "planted sapling " .. i)
      return
    end
  end
  say(self, "the clearing is full")
end

function ready(self)
  local saved = storage.get("grove")
  if type(saved) == "table" and #saved == #grove then
    grove = saved
  end
  local away = app.time_away()
  grow(away)
  if away >= 1 then
    say(self, "away " .. span(away) .. ": the saplings grew")
  end
  show(self)
end

function process(self, dt)
  grow(dt)
  local tapped = false
  for _, g in ipairs(input.gestures()) do
    if g.kind == "tap" and g.phase == "ended" then
      tapped = true
    end
  end
  if input.pressed("plant") or tapped then
    plant(self)
  end
  show(self)
end

-- In the background: save now, a phone or a browser may close the game
-- from here without another frame. The tree pauses after this returns
-- (the project's pause_when_hidden), so `process` grows nothing meanwhile.
function app_paused(self)
  save(self, "pause")
end

function app_resumed(self, away)
  grow(away)
  say(self, "back after " .. span(away) .. ": the saplings grew")
  show(self)
end

function app_focus(self, focused)
  self:get_node("Hud/Ui/Focus").text = if focused then "" else "(not focused)"
end

function app_quit(self)
  save(self, "quit")
end
