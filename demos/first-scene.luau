-- First Scene: a short tour of the Ember editor, played on its own UI.
--
--   make demo DEMO=demos/first-scene.luau          (a window)
--   ember-editor demo demos/first-scene.luau crates/ember-player/demo --check
--
-- Written for the player's demo game (crates/ember-player/demo), which
-- the demo plays on a copy of. How to write one: docs/guides/demos.md.

demo.say("Welcome to Ember. Let's add a hero to this scene, in under a minute.", 3)

-- The game's files, and the scene this game opens on.
demo.click({ tab = "Project" })
demo.say("The Project tab holds every file of the game. A double click opens a scene.", 0)
demo.double_click({ text = "main.escene", within = "left dock" })
demo.wait(0.6)
demo.click({ tab = "Scene", within = "left dock" })

-- A new node, from the Add Node dialog.
demo.say("Pick where the new node goes, then open Add Node.", 0)
demo.click({ text = "Demo", within = "left dock" })
demo.click({ tooltip = "Add a node" })
demo.wait_for({ text = "Search nodes by name or by what they do" })
demo.say("Search by name or by what a node does.", 0)
demo.type("Sprite")
demo.wait(0.5)
demo.double_click({ text = "Sprite", within = "dialog" })
demo.wait_gone({ text = "Search nodes by name or by what they do" })

-- The inspector: a name, a position typed, then dragged.
demo.say("The inspector edits the selected node. First, a name.", 0)
demo.click({ tooltip = "The node's name" })
demo.key("cmd+a")
demo.type("Hero")
demo.key("enter")

demo.say("Type a value: down to the ground…", 0)
demo.click({ row = "Position", field = 2 })
demo.key("cmd+a")
demo.type("148")
demo.key("enter")
demo.say("…or drag the X tag to scrub it. ⌘ takes big steps, Shift fine ones.", 0)
demo.drag({ row = "Position", field = 1, fx = 0.1 }, { dx = 75 }, "cmd")
demo.wait(0.4)

-- A list of choices: the dropdown every enum property has.
demo.say("Choices are dropdowns. Pixel art reads best with Nearest.", 0)
demo.click({ row = "Filter", field = 1 })
demo.click({ text = "Nearest", within = "list" })
demo.wait(0.4)

-- The console runs Luau on the open scene.
demo.say("The Console runs Luau on the scene: every line is one undo step.", 0)
demo.click({ tab = "Console" })
demo.click({ text = "Type Luau, Enter runs it" })
demo.type("help()")
demo.key("enter")
demo.wait(2)
demo.say("Our hero needs a picture: one line gives it the flame.", 0)
demo.type('editor.set("Hero", "texture", "art/flame.png")')
demo.key("enter")
demo.wait(1.5)

-- Save.
demo.say("Save with ⌘S. That's a scene, edited by hand and by script.", 0)
demo.key("cmd+s")
demo.wait_gone({ text = "main.escene ●" })
demo.wait(2)
demo.say()
