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
