-- The sound check (docs/guides/untouched-platforms.md). A second of
-- silence, then sounds/tone.wav once at full volume (half a second of
-- 1000 Hz at half of full scale, made by scripts/rig/tone.py), then
-- silence until the game ends by itself. Careful with a headset on: in
-- a window on your own machine the tone is really played.
local PLAY_AT = 1.0 -- seconds
local END_AT = 3.0

local elapsed = 0
local played = false

local function say(text)
  print("tonecheck: " .. text)
end

function ready(self)
  say("ready")
end

function process(self, dt)
  elapsed += dt
  if not played and elapsed >= PLAY_AT then
    played = true
    audio.play("sounds/tone.wav", 1.0)
    say("played")
  end
  if elapsed >= END_AT then
    say("done")
    tree.quit()
  end
end
