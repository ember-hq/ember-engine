-- Bones: a fox made of flat pictures gets a tail that bends and a paw
-- that follows a firefly, then comes alive on Play.
--
--   make demo DEMO=demos/bones.luau                (a window)
--   ember-editor demo demos/bones.luau crates/ember-player/demo --check
--
-- Plays on scenes/fox.escene of the player's demo game, on a copy.
-- How to write a demo: docs/guides/demos.md; bones: docs/guides/bones.md.

local function node(name)
    demo.click({ text = name, within = "left dock", exact = true })
end

demo.say("Let's bring a little fox to life.")
demo.click({ tab = "Project" })
demo.double_click({ text = "fox.escene", within = "left dock" })
demo.click({ tab = "Scene", within = "left dock" })
demo.say("She is a few flat pictures on a skeleton of bones.")
demo.wait(1.5)

demo.say("Turn the head bone: the face and ears follow.")
node("Head")
demo.drag({ node = "Fox/Chest/Head", dy = -30 }, { dx = 20, dy = 5 })
demo.wait(1.2)
demo.key("cmd+z")
demo.wait(0.8)

demo.say("Her tail is one picture, lying over three bones.")
node("Tail")
demo.wait(0.8)
demo.say("Edit, Make Mesh: now it can bend.")
demo.click({ text = "Edit", within = "top bar" })
demo.click({ text = "Make Mesh" })
demo.wait(1.5)

demo.say("Turn the bones and the whole tail curls.")
node("Tail1")
demo.drag({ node = "Fox/Tail1", dx = 26 }, { dx = -1, dy = -8 })
node("Tail2")
demo.drag({ node = "Fox/Tail1/Tail2", dx = 13, dy = -13 }, { dx = -6, dy = -9 })
demo.wait(1.5)
demo.key("cmd+z")
demo.key("cmd+z")
demo.wait(0.8)

demo.say("A Reach2D aims her paw at the firefly. Move it!")
node("Firefly")
demo.drag({ node = "Firefly" }, { dx = 8, dy = -38 })
demo.drag({ node = "Firefly" }, { dx = 12, dy = 64 })
demo.drag({ node = "Firefly" }, { dx = -20, dy = -26 })
demo.wait(0.8)

demo.say("Keys on a timeline give her an idle animation.")
node("Player")
demo.key("cmd+j")
demo.click({ tab = "Timeline" })
demo.click({ tooltip = "Play the animation in the scene view" })
demo.wait(4)
demo.click({ tooltip = "Play the animation in the scene view" })
demo.key("cmd+s")
demo.wait_gone({ text = "fox.escene ●" })
demo.key("cmd+j")

demo.say("Now clear the desk and press Play.")
demo.key("cmd+b")
demo.key("cmd+alt+b")
demo.wait(0.8)
demo.key("f6")
demo.say()
demo.wait(8)
demo.say("Bones, meshes and reach: a few pictures, alive.")
demo.wait(4)
demo.say()
