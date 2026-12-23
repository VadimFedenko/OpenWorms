# OpenWorms user files

The portable Windows viewer looks for `User` beside `openworms.exe`. Use `--user-dir <folder>` to choose another location. A build in the workspace target directory can also find this folder in the checkout.

The [packaging script](../apps/desktop/build-desktop.py) copies the [default settings and bindings](../apps/desktop/defaults/), [English catalog](../packages/ow-scene/src/english.lang) and the Minimal and Legacy packs into the portable build. Keep your customized files when upgrading. If `User/openworms.toml` is missing, the viewer can import the previous `assets/config/openworms.toml`. It preserves existing path destinations and leaves old maps in place.

## Language and controls

On Windows, put a UTF-8 catalog such as `german.lang` in `User/Languages` and set `language = "german"` under `[interface]` in `User/openworms.toml`. Edit `User/controls.cfg` and restart to apply new shortcuts.

In the browser, open **Settings → Controls**. Choose **Import controls** for a `.cfg` file or **Import language** for a `.lang` file. Imports stay in this browser. Use **Default controls** or **Default language** to reset each independently. The action list shows the bindings available on your platform. Browser shortcuts, text entry and clicks on interface elements take precedence over gameplay.

- Missing entries fall back to the English catalog or [default bindings](../apps/desktop/defaults/controls.cfg). Preserve keys and placeholders such as `{frame}`. Web catalogs can specify a BCP 47 tag in `meta.language`.
- Keep key names in English. Use `+` for chords, `|` for alternatives and ranges such as `F1-F12` for indexed commands. Use `[common]` for shared shortcuts, `[replay]` for playback and `[play]` for local turns. Some viewer actions such as pause also work during local play. The old `[game]` section is ignored.
- Player names, chat and third-party pack text keep their original language. A missing glyph means neither HUD font in the selected pack covers that character.

## Camera and sound on Windows

The viewer saves the [camera mode](../docs/replay-viewer.md#camera-and-display) in `display.free_camera`. The replay volume slider saves `audio.replay_volume` (0–100) in `openworms.toml`. If omitted, playback starts at the master level. **PLAY** uses master volume and **Replay** restores the replay level.

Release the volume slider in the Escape menu to save the master level. A command-line `--volume` override lasts for that launch unless you adjust the slider.

## Graphics packs

On Windows, put each folder or ZIP in `User/Mods/Graphics/` with `pack.toml` at its root. Restart to refresh the list. Invalid packs and duplicate IDs are reported separately. A usable pack is required to draw the scene. The CLI can verify a recording without one.

In the web viewer, **Settings → Display → Load Custom GraphicsPack** accepts a manifest, a ZIP or a `pack.toml` and `draw.wasm` pair. The last successful data-only import lasts until the page closes. For a programmable pack, select both files together or put them at the root of a ZIP.

See the [Minimal example](Mods/Graphics/Minimal/README.md) for the v2 manifest and the [graphics runtime](../apps/desktop/graphics-runtime/README.md) for programmable packs.

## Match display

The viewer sets the match mode and filters information before drawing. Both HUDs
read the same clocks, inventory, standings, object captions and event queue.

* In a recording, Shift + Alt + Delete toggles detailed timing, mine labels and
  crate contents. Use the coloured tabs in the inventory to inspect alliances.
* During local play, countdown times use whole seconds.
  Crate Spy reveals contents for the playing side. R reviews a saved shot
  and returns to the local game. The R badge shows the remaining review time.
* Delete cycles the label rows. Alt + Delete switches the label background.
  Shift + Delete switches standings auto-hide. Insert cycles six detail levels.
  Packs can omit scenery layers, so adjacent levels may look alike.
* Set `display.round_clock` in `openworms.toml` to show or hide the sudden death clock.
  The local menu sends Draw or Sudden Death to the local game on its next step.
  The scheme determines what happens when the round timer expires.

## Graphics pack authors

The optional [`[hud.overlay]` table](../packages/ow-themes/src/match_hud.rs) accepts RGB values for `panel`, `edge`, `alert`, `laser`, `laser_center`, `utility` and `super_weapon`. The `icon_size` range is 16 to 32 logical pixels.
Missing fields use defaults. Legacy uses installed icons and fonts. Minimal
uses short weapon labels and the pack palette. The viewer supplies visibility
and timing to both through `ow_scene`. An external host can also supply the
viewing alliance and player connection status. Replay files alone cannot
supply live connection measurements.

## Data bundled in the executables and site

| Data | Recorded source and method | Version and distribution review |
| --- | --- | --- |
| [Terrain geometry](../packages/ow-setup/src/stock_terrain_geometry/mod.rs) and [decorations](../packages/ow-setup/src/stock_terrain_geometry/decorations.rs) | RopeReplay measurements of occupancy and placement. OpenWorms supplies neutral colours. | Exact source build and public redistribution status unconfirmed. |
| [Gameplay shapes](../packages/ow-setup/src/stock_game_resources/geometry.rs) | Tested RopeReplay collision spans for arrows, girders and cutters. | Exact source build and public redistribution status unconfirmed. |
| [Animation clocks](../packages/ow-setup/src/stock_game_resources/timings.rs) | Built-in timing metadata grouped by speed, wrapping and divisor. | Original measurement procedure, source build and distribution status need confirmation. |
| [classes.deflate](../packages/ow-setup/src/stock_terrain_geometry/legacy_indices/classes.deflate) | Ordered palette keys and logical class IDs from W:A 3.8.1 Level/Custom themes, documented in the [directory](../packages/ow-setup/src/stock_terrain_geometry/legacy_indices/directory.rs). | Shipped with the static viewer for older terrain checks. Review distribution rights before publication. |
| [Web demo](../apps/web/site/demo.WAgame) | Project owner’s Demo.WAgame recording. | W:A replay format v20. Included in the web player. |

The timeline counters use OpenWorms vector icons on the web and simple drawing
primitives on Windows. The desktop runtime ships the license from the pinned
Wasmtime C SDK with its DLL.

Keep private recordings and installation files outside the public site. Review the complete build before enabling Pages.
