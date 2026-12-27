-- The winter check (v0.5 W1): the weather, the walker and its footprints,
-- breath in the cold, the camera's zoom and framing, and frost.

export = { weather = 0, zoomed = false, framed = false, frost = 0, step = 0, foot = 0, breath = 0 }

-- Light snow by day, a blizzard in the afternoon, a clear starry night.
local LOOKS = {
    { snow = 0.3, hour = 11, wind = 22, gusts = 1.2, stars = 0 },
    { snow = 1.0, hour = 15, wind = 70, gusts = 1.5, stars = 0 },
    { snow = 0.0, hour = 1, wind = 6, gusts = 0.5, stars = 1 },
}

local FAR, NEAR = vec2(0, -60), vec2(0, -10) -- the camera's offset, pulled back and close up
local STRIDE = 7 -- pixels from one footprint to the next
local SPEED = 40 -- the walker's pace, pixels a second

local function apply(self)
    local look = LOOKS[self.weather + 1]
    self:get_node("Snow").intensity = look.snow
    local sky = self:get_node("Sky")
    sky.time_of_day = look.hour
    sky.stars = look.stars
    local wind = self:get_node("Wind")
    wind.strength = look.wind
    wind.gust_strength = look.gusts
end

function ready(self)
    apply(self)
end

function process(self, dt)
    if input.pressed("weather") then
        self.weather = (self.weather + 1) % 3
        apply(self)
    end
    local cam = self:get_node("Cam")
    if input.pressed("zoom") then
        self.zoomed = not self.zoomed
        cam:zoom_to(if self.zoomed then 4 else 1, 0.6)
    end
    -- The close-up looks at the walker, not over its head.
    local aim = if self.zoomed then NEAR else FAR
    cam.offset = cam.offset + (aim - cam.offset) * math.min(1, dt * 6)
    if input.pressed("frame") then
        self.framed = not self.framed
        if self.framed then
            local pine = self:get_node("TallPine").position
            cam:frame({ pine + vec2(0, 120), pine - vec2(0, 120), self:get_node("Walker") }, 12, 0.8)
        else
            cam:release(0.8)
        end
    end
    if input.pressed("frost") then
        self.frost = (self.frost + 0.5) % 1.5
        self:get_node("Frost"):set_material_param("amount", self.frost)
    end

    local walker = self:get_node("Walker")
    local dir = input.axis("left", "right")
    if dir ~= 0 then
        local move = dir * SPEED * dt
        walker.position = walker.position + vec2(move, 0)
        self.step += math.abs(move)
        if self.step >= STRIDE then
            self.step -= STRIDE
            self.foot = 1 - self.foot
            local y = if self.foot == 0 then 0 else 2
            self:get_node("Tracks"):stamp(nil, walker.position + vec2(0, y))
        end
    end

    -- A breath every two seconds, sooner in a blizzard.
    self.breath += dt
    local every = if self.weather == 1 then 1.2 else 2
    if self.breath >= every then
        self.breath -= every
        local breath = self:get_node("Walker/Breath")
        breath.direction = vec2(if dir < 0 then -1 else 1, -0.3)
        breath:restart()
    end
end
