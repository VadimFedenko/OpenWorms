# Make your first graphics pack

Copy the Minimal folder beside the original in `User/Mods/Graphics/`. Give the
copy a unique `id` and a display `name` in `pack.toml`. Change `colours.terrain`
to `0x4080ea` for an easy check: dry land should turn blue.

On Windows, restart the viewer to discover your pack. Press G during playback to cycle packs. After editing, right-click the graphics control to reload. To test a data-only pack directly, run `openworms.exe --theme "path/to/your-pack" replay.WAgame`.

In the browser, open **Settings → Display → Load Custom GraphicsPack** and select the edited `pack.toml` or a ZIP with the manifest at its root. Select the file again after editing. You can try changes without rebuilding the website.

Minimal draws from the game's terrain mask and object state, without original
artwork. The comments in its manifest cover layers, shapes, cues and the text
HUD. An explicit `display.background` in `User/openworms.toml` overrides the
pack's background choice on desktop; omit it to use the manifest value.

Legacy instead binds the built-in indexed drawing layers to artwork from the
player's selected W:A installation. Its manifest explains the sprite, icon
and HUD bindings. Do not copy original game archives into a pack.

Version 2 manifests configure the existing drawing layers and HUD elements. The viewer ignores pack-local PNGs and shaders.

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

Use `[worm_path]` with mask-based packs like Minimal. Legacy draws sprites instead. For custom contour logic, see the [WebAssembly drawing interface](https://github.com/VadimFedenko/OpenWorms/blob/main/apps/desktop/graphics-runtime/README.md).
