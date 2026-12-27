-- The snow check (v0.5 W2). The ground is tiles, made chunk by chunk from
-- the Hills noise layer: two cells of soil, then stone. The snow is the
-- Snow layer lying on it: a depth per 2-pixel column, from its own noise.
-- The left mouse button digs snow, and the soil under it once no snow is
-- left there; the right one adds snow. The layer's fall_rate fills it all
-- back slowly. Without input, the demo digs and builds once, ahead of the
-- walker.

export = { auto = true, dug = 0, added = 0, tiles = 0 }

local CELL = 16
local frames = 0

function ready(self)
    self:connect("World/Ground", "chunk_needed", "make_chunk")
    self:connect("World/Ground", "origin_shifted", "moved")
end

function make_chunk(self, cx, cy, x, y, w, h)
    local map = self:get_node("World/Ground")
    local hills = self:get_node("Hills")
    local bottom = y + h
    for col = x, x + w - 1 do
        local top = math.floor(hills:sample(col * CELL + CELL / 2) / CELL)
        local function band(a, b, tile)
            a = math.max(a, y)
            b = math.min(b, bottom)
            if a < b then
                map:fill_rect(col, a, 1, b - a, tile)
            end
        end
        band(top, top + 2, "soil")
        band(top + 2, bottom, "stone")
    end
end

function moved(self, by)
    -- Nothing kept in world positions here.
end

-- Dig at world x: snow while there is some (a dusting under a pixel does
-- not count), else the ground cell under the column (one per click).
local function dig(self, x, amount, width, tile)
    local snow = self:get_node("World/Snow")
    if snow:depth_at(x) >= 1 then
        self.dug += snow:dig(x, amount, width)
    elseif tile then
        snow:dig(x, 1, width)
        local ground = snow:ground_y(x)
        if ground then
            local map = self:get_node("World/Ground")
            local cx, cy = map:world_to_cell(vec2(x, ground + 1))
            if map:erase_cell(cx, cy) then
                self.tiles += 1
            end
        end
    end
end

function process(self, dt)
    frames += 1
    local snow = self:get_node("World/Snow")
    local walker = self:get_node("World/Walker")

    -- The demo: a trench dug down to the soil and a pit dug into it, a
    -- snow pit whose soil is dug away under it (its snow falls in), and a
    -- mound of new snow.
    if self.auto and frames == 30 then
        local x = walker.position.x
        for i = 1, 8 do
            dig(self, x + 150, 2, 20, false)
        end
        dig(self, x + 150, 0, 0, true)
        dig(self, x + 166, 0, 0, false)
        local map = self:get_node("World/Ground")
        local gx = x + 205
        local cx, cy = map:world_to_cell(vec2(gx, snow:ground_y(gx) + 1))
        map:erase_cell(cx, cy)
        self.added += snow:add(x + 240, 6, 16)
    end

    local p = input.pointer_world()
    if input.down("dig") then
        dig(self, p.x, 0.5, 6, input.pressed("dig"))
    elseif input.down("build") then
        self.added += snow:add(p.x, 0.5, 8)
    end
end
