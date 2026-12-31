-- Bones: a puppet is posed, its arm made to bend, reach and wave.
--
--   make demo DEMO=demos/bones.luau                (a window)
--   ember-editor demo demos/bones.luau crates/ember-player/demo --check
--
-- Plays on scenes/puppet.escene of the player's demo game, on a copy.
-- How to write a demo: docs/guides/demos.md; bones: docs/guides/bones.md.

local function node(name)
    demo.click({ text = name, within = "left dock" })
end

local function edit(item)
    demo.click({ text = "Edit", within = "top bar" })
    demo.click({ text = item })
end

demo.say("A character made of bones. Let's open one.")
demo.click({ tab = "Project" })
demo.double_click({ text = "puppet.escene", within = "left dock" })
demo.click({ tab = "Scene", within = "left dock" })
demo.say("Bones form a tree. Pictures hang on them.")
demo.wait(1)

demo.say("Turn a bone and all under it turns too.")
node("Chest")
demo.drag({ node = "Chest", dy = -35 }, { dx = 40, dy = 5 })
demo.wait(1)

demo.say("Reset to Rest Pose puts it back.")
node("Puppet")
edit("Reset to Rest Pose")
demo.wait(1)

demo.say("This arm is one flat picture over two bones.")
node("Arm")
demo.wait(1)
demo.say("Make Mesh cuts it into triangles that follow them.")
edit("Make Mesh")
demo.wait(1.5)

demo.say("Now the sleeve bends at the elbow.")
node("Fore")
demo.drag({ node = "Chest/Upper/Fore", dx = 22, dy = 13 }, { dx = -30, dy = 45 })
demo.wait(1.5)

demo.say("Weights say which bone each corner follows. Paint them.")
node("Arm")
edit("Paint Weights")
demo.drag({ node = "Arm", dx = -15, dy = -8 }, { dx = 30, dy = 18 })
demo.wait(1)
demo.key("escape")
node("Puppet")
edit("Reset to Rest Pose")
demo.wait(1)

demo.say("A Reach2D bends two bones toward a point.")
node("Hand")
demo.click({ row = "Weight", field = 1 })
demo.key("cmd+a")
demo.type("1")
demo.key("enter")
demo.say("Drag it: the arm follows.")
demo.drag({ node = "Hand" }, { dx = -10, dy = -80 })
demo.wait(1)
demo.drag({ node = "Hand" }, { dx = -20, dy = 70 })
demo.wait(1)
demo.say("Weight 0 gives the arm back to its bones.")
demo.click({ row = "Weight", field = 1 })
demo.key("cmd+a")
demo.type("0")
demo.key("enter")

demo.say("A pose is only properties, so the timeline animates it.")
node("Player")
demo.click({ tab = "Timeline" })
demo.click({ tooltip = "Play the animation in the scene view" })
demo.wait(5)
demo.say("Bones, meshes, reach and animation, all in the scene.")
demo.click({ tooltip = "Play the animation in the scene view" })
demo.key("cmd+s")
demo.wait_gone({ text = "puppet.escene ●" })
demo.wait(1)
demo.say()
