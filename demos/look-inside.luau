-- Look Inside: play a game, hold it, and see what it is made of.
--
--   make demo DEMO=demos/look-inside.luau          (a window)
--   ember-editor demo demos/look-inside.luau crates/ember-player/demo --check
--
-- Plays on scenes/main.escene of the player's demo game, on a copy.
-- How to write a demo: docs/guides/demos.md.

demo.say("Press Play: the game runs right here, in the editor.")
demo.key("f5")
demo.wait_for({ text = "Free camera" })
demo.key("left", 0.8)
demo.key("space", 0.2)
demo.wait(1)

demo.say("Shapes shows what bumps into what.")
demo.click({ text = "Shapes", within = "scene view" })
demo.wait(0.6)
demo.key("right", 0.6)
demo.key("space", 0.2)
demo.wait(1.2)

demo.say("Hold the game at any moment.")
demo.key("f7")
demo.wait(1)
demo.say("Drag the bar to go back in time.")
-- From the end of the bar, left of the second time.
demo.drag({ text = "Play from here", dx = -125 }, { dx = -50, dy = 0 })
demo.wait(1.5)
demo.click({ text = "Play from here" })
demo.wait(1.5)

demo.say("Free camera looks away from the game's own view.")
demo.click({ text = "Free camera", within = "scene view" })
demo.scroll({ text = "arrows walk, space jumps" }, -3)
demo.wait(2)
demo.click({ text = "Free camera", within = "scene view" })
demo.wait(1)

demo.say("Running shows the game's own tree: click a node in it.")
demo.click({ text = "Running", within = "left dock" })
demo.wait(0.8)
demo.click({ text = "Embers", within = "left dock", index = 1 })
demo.wait_for({ text = "Back to scene" })
demo.wait(1)
demo.say("Change it while the game runs: many more sparks.")
for _, set in { { "Amount", "90" }, { "Rate", "60" } } do
    demo.click({ row = set[1], field = 1 })
    demo.key("cmd+a")
    demo.type(set[2])
    demo.key("enter")
end
demo.wait(2.5)
demo.say("Like it? Keep writes it into the scene.")
demo.click({ text = "Keep", within = "right dock", exact = true })
demo.wait(1)
demo.key("f5")
demo.wait(1.5)
demo.say("Look inside, try, keep: no restart needed.")
demo.wait(3)
demo.say()
