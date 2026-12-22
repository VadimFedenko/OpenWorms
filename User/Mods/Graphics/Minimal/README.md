# Make your first graphics pack

Copy the Minimal folder beside the original in `User/Mods/Graphics/`. Give the
copy a unique `id` and a display `name` in `pack.toml`. Change `colours.terrain`
to `0x4080ea` for an easy check: dry land should turn blue.

- **Desktop:** restart the viewer to discover a new folder. Choose your pack
  with the graphics control (G by default), right-click it to reload the current
  pack after editing, or open it directly with
  `openworms.exe --theme "path/to/your-pack" replay.WAgame`.
- **Web:** open a replay, then import the folder, the manifest or a ZIP with
  `pack.toml` at its root. Choose the same files again after editing. Local
  imports do not need a website rebuild. A rejected edit leaves the current
  graphics, camera and timeline in place.

Minimal draws from the game's terrain mask and object state, without original
artwork. The comments in its manifest cover layers, shapes, cues and the text
HUD. An explicit `display.background` in `User/openworms.toml` overrides the
pack's background choice on desktop; omit it to use the manifest value.

Legacy instead binds the built-in indexed drawing layers to artwork from the
player's selected W:A installation. Its manifest explains the sprite, icon
and HUD bindings. Do not copy original game archives into a pack.

Version 2 configures existing drawing layers and HUD elements. Importing a
folder or ZIP does not load a new renderer, pack-local PNGs, or shaders.



## Draw a vector worm

Add this optional table to your copy's `pack.toml`. Its body replaces only the
worm's ordinary world shape, not the collision mask, rope, labels or HUD.

```toml
[worm_path]
rest = [
  [0, -21],
  [13, -21], [13, -15], [12, -9],
  [12, -2], [6, 0], [0, 0],
  [-6, 0], [-12, -2], [-12, -9],
  [-13, -15], [-13, -21], [0, -21],
]
landing = [
  [0, -13],
  [19, -13], [19, -10], [19, -7],
  [19, -1], [10, 0], [0, 0],
  [-10, 0], [-19, -1], [-19, -7],
  [-19, -10], [-19, -13], [0, -13],
]
```

The first point is the start. Each group of three is a cubic Bézier segment:
two control points, then its endpoint. The last endpoint must be the start;
each path has 1–6 segments and coordinates from −48 to 48 world pixels, relative
to the worm's existing position. Facing left mirrors X. The optional landing
path needs the same point count. Its points blend back to `rest` using the
worm's landing-pose phase, so the shape is reproducible after seeking even
without playing the intervening frames. The usual worm colour still applies.

This table is for mask-based packs, not the Legacy sprite recipe. It needs no
executable code.

For custom drawing logic, a pack can optionally provide closed cubic contours
for worm bodies. Put a compatible `draw.wasm` next to `pack.toml`, and declare it:

```toml
[program]
module = "draw.wasm"
```

Open the pack folder or ZIP explicitly. On Windows, drop it on the replay
window or use Ctrl+Shift+G for a ZIP or manifest. In the browser use
**Graphics folder** or **Graphics file or ZIP** (with both files at the archive
root). The viewer asks for consent before running the module. Installing the
files alone never runs code. This interface is for visual contours, not
modifying gameplay, and is not yet a stable plug-in API.
