-- What single calls cost (ADR-130). During the warm-up, one test a
-- frame: a loop of the same call, timed with `perf.clock()`, the best
-- of five rounds, the empty loop's own time taken off. Each prints
-- `perf: <name> <value> ns`, which `ember-editor perf` keeps. Then the
-- timed frames are 2000 nodes whose script's `process` and
-- `physics_process` do nothing: 4000 calls from the engine a frame.
signals = { "pinged" }

local N = 100000
local ROUNDS = 5
local EMPTIES = 2000

local function id(x)
  return x
end

local tests = {
  {
    "Luau: one loop turn",
    function(self, n)
      for i = 1, n do
      end
    end,
  },
  {
    "Luau: call a Luau function",
    function(self, n)
      local sum = 0
      for i = 1, n do
        sum += id(i)
      end
      return sum
    end,
  },
  {
    "Luau to engine: time.frame()",
    function(self, n)
      local f = 0
      for i = 1, n do
        f = time.frame()
      end
      return f
    end,
  },
  {
    "Luau: vec2(x, y)",
    function(self, n)
      local v
      for i = 1, n do
        v = vec2(i, 2)
      end
      return v
    end,
  },
  {
    "Luau to engine: read node.position",
    function(self, n)
      local child = self:get_node("Child")
      local p
      for i = 1, n do
        p = child.position
      end
      return p
    end,
  },
  {
    "Luau to engine: write node.position",
    function(self, n)
      local child = self:get_node("Child")
      local v = vec2(3, 4)
      for i = 1, n do
        child.position = v
      end
    end,
  },
  {
    "Luau to engine: node:get_node(\"Child\")",
    function(self, n)
      local c
      for i = 1, n do
        c = self:get_node("Child")
      end
      return c
    end,
  },
  {
    "Luau signal: emit to one Luau listener",
    function(self, n)
      for i = 1, n do
        self:emit("pinged")
      end
    end,
  },
  {
    "Luau to engine: tree.new a Node2D, then free it",
    function(self, n)
      local scratch = self:get_node("Scratch")
      for i = 1, n do
        tree.new("Node2D", nil, scratch):free()
      end
    end,
    2000,
  },
}

function on_ping(self) end

function ready(self)
  self.frame = 0
  self.loop = 0
  self.best = math.huge
  self:connect(self, "pinged", "on_ping")
  local holder = self:get_node("Holder")
  for i = 1, EMPTIES do
    tree.new("Node2D", { script = "scripts/empty.luau" }, holder)
  end
end

local function run(self, test)
  local n = test[3] or N
  local best = math.huge
  for round = 1, ROUNDS do
    local start = perf.clock()
    test[2](self, n)
    best = math.min(best, perf.clock() - start)
  end
  return best / n * 1e9
end

function process(self, dt)
  self.frame += 1
  local f = self.frame
  -- Frames 3 on: one test a frame.
  local test = tests[f - 2]
  if test then
    local ns = run(self, test)
    if f == 3 then
      self.loop = ns
    else
      ns = math.max(ns - self.loop, 0)
    end
    print(string.format("perf: %s %.1f ns", test[1], ns))
  end
  -- Frames 20 to 28: what the profiler says one empty callback costs.
  if f >= 20 and f <= 28 then
    for _, s in perf.scripts() do
      if s.path == "scripts/empty.luau" and s.calls > 0 then
        self.best = math.min(self.best, s.ms / s.calls * 1e6)
      end
    end
  end
  if f == 29 then
    perf.stop()
    if self.best < math.huge then
      print(string.format("perf: engine to Luau: an empty callback %.1f ns", self.best))
    end
  end
end
