-- The walker: left and right walk, jump jumps. The matter holds him, and
-- packs under his boots by itself. Left alone he walks a short way.

export = { speed = 45, jump = 170, auto = true, goal = 94 }

local GRAVITY = 520
local frames = 0

function physics_process(self, dt)
    frames += 1
    local dir = input.axis("left", "right")
    if dir ~= 0 or input.pressed("jump") then
        self.auto = false
    end
    if self.auto and frames > 60 and self.position.x > self.goal then
        dir = -0.6
    end
    local v = self.velocity
    local up = v.y + GRAVITY * dt
    if input.pressed("jump") and self:is_on_floor() then
        up = -self.jump
    end
    self.velocity = vec2(dir * self.speed, up)
    self:move_and_slide()
end
