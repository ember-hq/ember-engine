-- The matter check (ADR-153): fills a Matter2D with a small yard, then
-- lets a person put, dig and change the weather. Without input it only
-- pours a bucket of water and leaves a few boot marks.

export = { night = false, warm = false, snowing = false, auto = true }

local W, H = 320, 180
local KINDS = { "snow", "water", "dry wood", "fresh wood", "ember", "soil", "stone" }
local PICKS = { "one", "two", "three", "four", "five", "six", "seven" }
local DAY = { r = 0.16, g = 0.2, b = 0.34, a = 1 }
local NIGHT = { r = 0.05, g = 0.06, b = 0.14, a = 1 }
local chosen = 1
local frames = 0

local function ground(x)
    return math.floor(142 + 3 * math.sin(x / 28) + math.sin(x / 9))
end

-- The pond lies between x 24 and 84, 13 pixels deep in its middle.
local function pond(x)
    local d = math.abs(x - 54)
    return if d < 30 then math.floor(13 - 13 * d * d / 900) else 0
end

local function fill(m)
    local level = 143
    for x = 1, W - 2 do
        local deep = pond(x)
        local top = if deep > 0 then level + deep else math.min(ground(x), if math.abs(x - 54) < 36 then level else H)
        m:put("soil", vec2(x, top), vec2(1, H - 1 - top))
        if deep > 0 then
            m:put("water", vec2(x, level), vec2(1, deep))
        elseif math.abs(x - 170) > 24 then
            -- Settled snow with a little fresh on top; none by the fire.
            local thick = math.floor(11 + 2 * math.sin(x / 17))
            m:put("snow", vec2(x, top - thick), vec2(1, thick))
            m:put("fresh snow", vec2(x, top - thick - 3), vec2(1, 3))
        end
    end
    -- The fire: a stone bed, embers, two dry logs and a fresh one across.
    local base = ground(170)
    m:put("stone", vec2(152, base - 2), vec2(36, 8))
    m:put("stone", vec2(152, base - 6), vec2(3, 4))
    m:put("stone", vec2(185, base - 6), vec2(3, 4))
    m:put("ember", vec2(157, base - 5), vec2(26, 3))
    m:put("dry wood", vec2(159, base - 10), vec2(5, 5))
    m:put("dry wood", vec2(176, base - 10), vec2(5, 5))
    m:put("dry wood", vec2(157, base - 14), vec2(26, 4))
    m:put("fresh wood", vec2(160, base - 18), vec2(20, 4))
    -- A lean-to with snow on its roof.
    local foot = ground(262)
    m:put("dry wood", vec2(232, foot - 34), vec2(3, 40))
    m:put("dry wood", vec2(292, foot - 34), vec2(3, 40))
    m:put("dry wood", vec2(226, foot - 38), vec2(75, 4))
    m:put("snow", vec2(230, foot - 46), vec2(67, 8))
end

function ready(self)
    fill(self:get_node("Matter"))
end

function process(self, dt)
    frames += 1
    local m = self:get_node("Matter")
    if self.auto and frames == 40 then
        m:pour("water", vec2(118, 60), 7)
    elseif self.auto and frames > 60 and frames % 20 == 0 and frames <= 160 then
        for _ = 1, 3 do
            m:press_snow(196 + (frames - 60) / 4, 4)
        end
    end

    for i, action in PICKS do
        if input.pressed(action) then
            chosen = i
        end
    end
    if input.pressed("night") then
        self.night = not self.night
    end
    if input.pressed("snow") then
        self.snowing = not self.snowing
    end
    if input.pressed("warm") then
        self.warm = not self.warm
    end
    m.temperature = if self.night then -18 elseif self.warm then 4 else -6
    m.sun = if self.night then -60 elseif self.warm then 400 else 150
    m.snowfall = if self.snowing then 0.5 else 0
    self:get_node("Sky").color = if self.night then NIGHT else DAY

    local p = input.pointer_world()
    if input.down("put") then
        m:pour(KINDS[chosen], p, 5)
    elseif input.down("dig") then
        m:dig_circle(p, 6, true)
    end
end
