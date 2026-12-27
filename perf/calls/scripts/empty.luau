-- A script whose callbacks do nothing: 2000 nodes carry it, so a frame
-- of this scene is 4000 calls from the engine into Luau (one `process`
-- and one `physics_process` each).
function process(self, dt) end

function physics_process(self, dt) end
