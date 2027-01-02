-- Aseprite: a drawing made in Aseprite, moving in the game at once.
--
--   make demo DEMO=demos/aseprite.luau             (a window)
--   ember-editor demo demos/aseprite.luau crates/ember-player/demo --check
--
-- Plays on scenes/main.escene of the player's demo game, on a copy.
-- How to write a demo: docs/guides/demos.md; Aseprite files:
-- docs/guides/aseprite.md.

demo.say("Keep your Aseprite files in the game: nothing to export.")
demo.click({ tab = "Project" })
demo.click({ text = "spark.aseprite", within = "left dock" })
demo.wait(1.5)

demo.say("Drag one into the scene.")
demo.drag({ text = "spark.aseprite", within = "left dock", index = 1 }, { node = "Caption", dy = -14 })
demo.wait_for({ text = "Animated sprite", within = "right dock" })
demo.wait(1)
demo.say("Too small? Make it three times as big.")
demo.click({ row = "Scale", field = 1 })
demo.key("cmd+a")
demo.type("3")
demo.key("tab")
demo.key("cmd+a")
demo.type("3")
demo.key("enter")
demo.wait(1)

demo.say("Its tags are the clips, with the timing you drew.")
demo.scroll({ text = "Frames", within = "right dock" }, 10)
demo.hover({ text = "twinkle", within = "right dock" }, 2)
demo.scroll({ text = "Blend", within = "right dock" }, -10)
demo.wait(0.5)
demo.say("Press Play: this is the first one, glow.")
demo.key("f5")
demo.wait(3)
demo.key("f5")
demo.wait(0.5)

demo.say("Now the other one: twinkle.")
demo.click({ row = "Clip", field = 1 })
demo.type("twinkle")
demo.key("enter")
demo.wait(0.8)
demo.key("f5")
demo.wait(3)
demo.key("f5")
demo.wait(0.5)
demo.say("Draw and save in Aseprite: the game follows while it runs.")
demo.wait(3)
demo.say()
