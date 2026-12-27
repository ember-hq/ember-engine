-- The walker: it walks right by itself (or with the arrows), falls, and
-- presses a footprint into the snow every few pixels, one foot then the
-- other. Its feet are a circle, so it climbs out of its own prints.

export = { speed = 50, auto = true, step = 14, prints = 0 }

local GRAVITY = 600
local last = nil
local foot = 0

function physics_process(self, dt)
    local dir = input.axis("left", "right")
    if self.auto and dir == 0 then
        dir = 1
    end
    local v = self.velocity
    self.velocity = vec2(dir * self.speed, v.y + GRAVITY * dt)
    self:move_and_slide()

    local x = self.position.x
    if self:is_on_floor() and dir ~= 0 and (last == nil or math.abs(x - last) >= self.step) then
        last = x
        foot = 1 - foot
        local snow = self:get_node("../Snow")
        snow:press(x + (foot * 2 - 1) * 2, 16, 4)
        self.prints += 1
    end
end

-- The world moved back near the origin (the map's rebase): so does the
-- last print's place.
function origin_shifted(self, moved)
    if last then
        last += moved.x
    end
end
