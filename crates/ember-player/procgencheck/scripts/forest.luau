-- The procgen check (v0.5 G1, ADR-121). The forest is all nodes: hills
-- from a NoiseLayer, trees, rocks and bushes from two Scatter2Ds, all
-- from the WorldSeed. This script only sits the cabin on its flat spot,
-- walks the camera, makes a new world on N, and counts the trees in view
-- through `scatter:points`, the path a chunk generator takes.
local world, hills, trees, camera, cabin, seed_label, count_label

local function show()
    -- The hills hold a flat stretch around x 160 for the cabin.
    cabin.position = vec2(160, hills:sample(160) - 9)
    seed_label.text = "seed " .. world:code() .. "   N: new world"
end

function ready(self)
    world = self:get_node("WorldSeed")
    hills = self:get_node("Hills")
    trees = self:get_node("Trees")
    camera = self:get_node("Camera")
    cabin = self:get_node("Cabin")
    seed_label = self:get_node("Hud/Seed")
    count_label = self:get_node("Hud/Count")
    show()
end

function process(self, dt)
    if input.pressed("new_world") then
        world.seed = (world.seed * 1664525 + 1013904223) % 4294967296
        show()
    end
    camera.position = camera.position + vec2(input.axis("left", "right") * 160 * dt, 0)
    local left = camera.position.x - 160
    local count = { Pine = 0, Birch = 0, Oak = 0 }
    for _, p in trees:points(left, left + 320) do
        count[p.name] += 1
    end
    count_label.text = `{count.Pine} pines  {count.Birch} birches  {count.Oak} oaks`
end
