-- The chunk check (v0.5 T1): the ground is made by this rule, one chunk
-- at a time, when the map asks with chunk_needed. Only the cells the
-- player digs or builds are kept as edits; the rest is made again.

export = { speed = 90, auto = true }

local map
local walker
local frames = 0

function ready(self)
    map = self:get_node("World/Ground")
    walker = self:get_node("World/Walker")
    self:connect(map, "chunk_needed", "make_chunk")
end

-- The ground's top row in column x: rolling hills from math.noise.
local function surface(x, seed)
    local hills = math.noise(x / 24, seed * 0.37) * 8 + math.noise(x / 7, 3.1) * 2
    return 12 + math.floor(hills)
end

-- Fill one chunk: per column, snow on top, three cells of soil, then
-- stone. Only cells inside the chunk are written.
function make_chunk(self, cx, cy, x, y, w, h, seed)
    local bottom = y + h
    for col = x, x + w - 1 do
        local top = surface(col, seed)
        local function band(a, b, tile)
            a = math.max(a, y)
            b = math.min(b, bottom)
            if a < b then
                map:fill_rect(col, a, 1, b - a, tile)
            end
        end
        band(top, top + 1, "snow")
        band(top + 1, top + 4, "soil")
        band(top + 4, bottom, "stone")
    end
end

-- The first used row of column x, from the top (nil before it is made).
local function ground_row(x)
    for row = 0, 31 do
        if map:get_cell(x, row) then
            return row
        end
    end
    return nil
end

function process(self, dt)
    frames += 1
    local dir = input.axis("left", "right")
    if self.auto and dir == 0 then
        dir = 1
    end
    local p = walker.position + vec2(dir * self.speed * dt, 0)
    local col = map:world_to_cell(p)
    local row = ground_row(col)
    if row then
        p = vec2(p.x, map:cell_to_world(col, row).y - 7)
    end
    walker.position = p

    -- The demo digs a pit ahead and builds a ledge over it, once.
    if self.auto and frames == 20 and row then
        map:fill_rect(col + 7, row, 3, 2, nil)
        map:fill_rect(col + 11, row - 3, 4, 1, "plank")
    end

    local x, y = map:world_to_cell(input.pointer_world())
    if input.down("dig") then
        map:erase_cell(x, y)
    elseif input.down("build") and not map:get_cell(x, y) then
        map:set_cell(x, y, "plank")
    end
end
