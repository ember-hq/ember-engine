# Bones

A `Skeleton2D` is one character made of parts. Its `Bone2D`s form a tree;
the pictures and hitboxes are their children and move with them.

```
Hero (Skeleton2D)
└ Chest (Bone2D)
  ├ Art (Sprite)
  ├ Head (Bone2D)
  │ └ Face (AnimatedSprite)
  └ Arm (Bone2D)
    ├ Art (Sprite)
    └ Hurtbox (Area2D)
```

To see it done, pick **Bones and Meshes** under *Watch a demo* on the
editor's start screen.

## The nodes

A bone runs from its own place along its x axis for `length` pixels.
`z` orders the parts of one skeleton among themselves: a far arm at -1, a
near one at 1. The skeleton's `z` places the whole character, so two
characters never cut through each other.

## In the editor

- Add a `Skeleton2D`, then a `Bone2D` under it.
- Drag a bone's shaft to turn it, its tip to aim it and set its length, and
  its joint (in Move mode) to move it.
- Hold Ctrl (Cmd on a Mac) and drag from a selected bone's tip to draw the
  next bone.
- Put a picture under a bone and move it into place. The skeleton's and the
  bone's `visible` hide what is under them.
- **Edit > Set Rest Pose** keeps the pose of the selected skeleton or bone,
  and all under it; **Reset to Rest Pose** goes back to it. A bone drawn
  from a tip has its rest pose already.

## Reaching

A `Reach2D` makes two bones reach for a point: a foot for the ground, a
hand for a handle. Set `bone` to the lower bone (the shin), as a path from
the `Reach2D`; its parent turns with it. Keep the `Reach2D` outside that
limb.

- It reaches for its own place, so drag it in the editor and the limb
  follows. Or set `target` to another node.
- `flip` bends the joint the other way. `weight` blends from the pose (0)
  to the reach (1); key it on the timeline to plant a foot for part of a
  walk.

## Swinging

Put a `Spring2D` under a bone and it lags behind and settles: a tail, ears,
hair. `stiffness` pulls it back to its pose, `damping` stops the swing and
`gravity` pulls its tip down. For a chain, give each bone its own. Springs
move in the game; the editor shows the pose.

Springs and reaches are worked out after everything else in `process`, so
they see the pose an animation wrote this frame.

## Skins

A `.eskin` file holds what the parts show, by their path from the
skeleton, under a name:

```ron
(format: 1, skins: {
    "knight": {
        "Chest/Art": { "texture": String("knight/torso.png") },
        "Chest/Head/Face": { "frames": String("knight/face.aseprite") },
    },
})
```

`Skeleton2D.skins` names the file and `skin` the one to wear; empty is the
parts as the scene has them. A script changes it with
`skeleton.skin = "knight"`. To make one, give the parts their pictures, type
the name in `skin`, then **Edit > Save Skin** (or
`editor.save_skin(node, "knight")`).

## Bending

A `Mesh2D` is a picture cut into triangles whose corners follow bones, so a
sleeve bends at the elbow in place of breaking there.

1. Put a `Sprite` under the skeleton (not under one bone), over the bones it
   should follow, with them in their rest pose.
2. **Edit > Make Mesh** turns it into a `Mesh2D`: a grid of triangles over
   the solid pixels, each corner following the bones lying over the picture,
   the nearest most. A bone without a rest pose gets one.
3. Turn the bones. To mend a joint, **Edit > Paint Weights**: drag gives the
   bone named in the status bar, Shift takes it away, Tab goes to the next
   bone (Alt+click picks one), Ctrl or Cmd+drag moves a corner over the
   picture, Cmd+Z takes back a stroke and Esc ends.

The triangles and weights are in the `.emesh` file named by `mesh`. Make
Mesh again writes new ones over it. A sprite with a region, an offset or a
flip cannot become a mesh.

From a script or an AI tool: `editor.make_mesh(node, spacing)` (a smaller
spacing bends more smoothly and costs more) and
`editor.paint_weight(node, bone, x, y, radius, amount)`, where `x, y` are
picture pixels and `bone` a path from the skeleton.

## Coming from Spine

Export the skeleton as **JSON** (with its atlas, or with an `images`
folder beside it), then:

```bash
ember-editor import-spine my-game export/hero.json
```

It makes `spine/hero/` in the game: `hero.escene` (the skeleton, its bones,
pictures and meshes), `hero.eanim`, `hero.eskin`, the pictures cut out of
the atlas and the `.emesh` files. A third argument chooses the folder. From
a script, with the export inside the game:
`editor.import_spine("export/hero.json")`.

Carried over: bones, slots, skins, region, mesh and linked mesh
attachments, two-bone IK, and the timelines of bones, slots, draw order,
deform, IK and events (an event calls the method of its name on the
skeleton's script). Animations loop; set `repeat` to `Once` where one should
not.

Not carried over: path, transform and physics constraints, two-colour tint,
clipping and shear. An export that uses one is refused and named, and
nothing is made. Bounding box and point attachments, and IK that is not a
bone and its child, are left out with a warning.

This is our own reader of the exported files. It has no Spine code, so a
game made with it needs no Spine runtime.

## Animating

A pose is just the bones' properties, so the timeline animates it: press
Rec and pose the character at different times (see the animation guide).
Swap a face or a hand with a key on its `frame` or `texture`.

## From scripts and AI tools

A game script turns a bone like any node (`bone.rotation = 0.4`), and
`bone:reset_pose()` goes back to the rest pose, or without one to the pose
it had when the game started.

An editor script, or an AI through the bridge's `run_luau`, builds a
character with `editor.add` and `editor.set`, then `editor.set_rest(node)`
and `editor.reset_pose(node)`.
