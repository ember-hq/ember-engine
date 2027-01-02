-- Write Code Faster: rename in many places at once, fold, and replace in the
-- whole game.
--
--   make demo DEMO=demos/write-code.luau            (a window)
--   ember-editor demo demos/write-code.luau crates/ember-player/demo --check
--
-- Plays on scenes/main.escene of the player's demo game, on a copy.
-- How to write a demo: docs/guides/demos.md.

demo.say("Let's tidy some code, the quick way.")
demo.click({ tab = "Project" })
demo.double_click({ text = "coin.luau", within = "left dock" })
demo.wait(0.5)

demo.say("Double click a word, then take the next one, and the next.")
demo.double_click({ text = "self.count", within = "scene view", index = 1, fx = 0.8 })
for _ = 1, 4 do
    demo.key("cmd+d")
end
demo.wait(0.5)
demo.say("Five cursors: type once.")
demo.type("total")
demo.wait(1.5)
demo.key("escape")
demo.key("cmd+s")

demo.say("Fold what you are not working on.")
demo.click({ text = "ready(self)", within = "scene view" })
demo.key("alt+cmd+[")
demo.wait(1.5)
demo.say("And open it again.")
demo.key("alt+cmd+]")
demo.wait(1)

demo.say("Now a name in the whole game: speed becomes pace.")
demo.key("shift+cmd+f")
demo.click({ text = "Replace with", within = "dialog" })
demo.type("pace")
demo.click({ text = "Find in scripts", within = "dialog" })
demo.type("speed")
demo.wait_for({ text = "Replace 2", within = "dialog" })
demo.wait(0.5)
demo.say("Each change shows before you make it. Scenes are only listed.")
demo.wait(2.5)
demo.click({ text = "Replace 2", within = "dialog" })
demo.say("Done, and Undo Replace puts every file back.")
demo.hover({ text = "Undo Replace", within = "dialog" }, 2.5)
demo.key("escape")
demo.wait_gone({ text = "Undo Replace", within = "dialog" })

demo.say("The flame's script has its new name.")
demo.double_click({ text = "flame.luau", within = "left dock" })
demo.wait(2)
demo.say("And the game runs as before.")
demo.key("f5")
demo.wait_for({ text = "Stop", within = "top bar" })
demo.key("right", 1)
demo.key("space", 0.2)
demo.wait(1.5)
demo.key("shift+f5")
demo.say("Less typing, more game.")
demo.wait(2)
demo.say()
