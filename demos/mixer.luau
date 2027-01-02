-- The Mixer: music in a game, and how loud and how far everything is.
--
--   make demo DEMO=demos/mixer.luau                (a window)
--   ember-editor demo demos/mixer.luau crates/ember-player/demo --check
--
-- Plays on scenes/main.escene of the player's demo game, on a copy.
-- How to write a demo: docs/guides/demos.md; sound: docs/guides/sound.md.

demo.say("This night is silent. Add a MusicPlayer.")
demo.key("cmd+a")
demo.type("MusicPlayer")
demo.wait(0.6)
demo.key("enter")
demo.wait_for({ text = "Music player", within = "right dock" })

demo.say("Give it a file, and let it start by itself.")
demo.click({ tooltip = "Pick a file", within = "right dock", index = 1 })
demo.click({ text = "sounds/night.wav" })
demo.click({ tooltip = "Starts the music as soon as it has loaded.", within = "right dock", exact = true })
demo.wait(0.8)

demo.say("The Sound tab is a mixer: a fader for each group.")
demo.click({ tooltip = "Show or hide the right dock", within = "top bar" })
demo.key("cmd+j")
demo.click({ tab = "Sound", within = "bottom dock" })
demo.wait(1)
demo.say("Press Play: the music plays, and its meter moves.")
demo.key("f5")
demo.wait(2.5)

demo.say("Drag a fader while the game runs.")
demo.drag({ text = "0.0 dB", within = "bottom dock", index = 1, dx = -7, dy = -108 }, { dx = 0, dy = 40 })
demo.wait(1.5)
demo.say("M silences a group, for you alone. S leaves only that one.")
demo.click({ text = "M", within = "bottom dock", index = 1, exact = true })
demo.wait(1.2)
demo.click({ text = "M", within = "bottom dock", index = 1, exact = true })
demo.wait(0.6)

demo.say("Echo: the same tune, in a great cave.")
demo.click({ text = "Echo", within = "bottom dock" })
demo.wait(3)
demo.say("Your own groups too: voices, a cave, the rain.")
demo.click({ text = "Group", within = "bottom dock", exact = true })
demo.wait(0.8)
demo.type("rain")
demo.key("enter")
demo.wait(1.5)
demo.key("f5")
demo.wait(0.5)
demo.say("It is all kept in one file: sound.emix.")
demo.wait(3)
demo.say()
