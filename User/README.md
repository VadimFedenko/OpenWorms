# OpenWorms user files

The portable Windows viewer looks for `User` beside `openworms.exe`. Use `--user-dir <folder>` to choose another location. A build in the workspace target directory can also find this folder in the checkout.

The [packaging script](../apps/desktop/build-desktop.py) copies the [default settings and bindings](../apps/desktop/defaults/), [English catalog](../packages/ow-scene/src/english.lang) and the Minimal and Legacy packs into the portable build. Keep your customized files when upgrading. If `User/openworms.toml` is missing, the viewer can import the previous `assets/config/openworms.toml`. It preserves existing path destinations and leaves old maps in place.

## Language and controls

Open **Settings → Keyboard controls** on Windows or **Settings → Controls** in the browser. Choose **Gameplay** or **Replay**, click an action and press the new key or combination. For actions with several bindings, select the slot first. If the key is in use, review the proposed swap and press **Enter** to accept or **Esc** to cancel. Right-click an action to restore its defaults.

Changes apply immediately. Windows saves them in `User/controls.cfg`. The browser saves them locally.

On Windows, put a UTF-8 catalog such as `german.lang` in `User/Languages` and set `language = "german"` under `[interface]` in `User/openworms.toml`. If you edit `User/controls.cfg` by hand, restart the viewer to load the file.

In the browser, open **Settings → Controls**. Choose **Import controls** for a `.cfg` file or **Import language** for a `.lang` file. Imports stay in this browser. Use **Default controls** or **Default language** to reset each independently. The action list shows the bindings available on your platform. Browser shortcuts, text entry and clicks on interface elements take precedence over gameplay.

- Missing entries fall back to the English catalog or [default bindings](../apps/desktop/defaults/controls.cfg). Preserve keys and placeholders such as `{frame}`. Web catalogs can specify a BCP 47 tag in `meta.language`.
- Keep key names in English. Use `+` for chords, `|` for alternatives and ranges such as `F1-F12` for indexed commands. Use `[common]` for shared shortcuts, `[replay]` for playback and `[play]` for local turns. Some viewer actions such as pause also work during local play.
- Player names, chat and third-party pack text keep their original language. A missing glyph means neither HUD font in the selected pack covers that character.

## Camera and sound on Windows

Click the game area to capture the mouse for camera control. Press Esc (the default `unlock_pointer` binding) to unlock the mouse and use the player controls. The volume slider saves `audio.replay_volume` (0–100) in `openworms.toml`, for playback and local play. If omitted, playback starts at the master level.

Release the player volume slider to save the level. A command-line `--volume` override lasts for that launch unless you adjust the slider.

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

| Data | Recorded source and method |
| --- | --- |
| [Terrain geometry](../packages/ow-setup/src/stock_terrain_geometry/mod.rs) and [decorations](../packages/ow-setup/src/stock_terrain_geometry/decorations.rs) | RopeReplay measurements of occupancy and placement. OpenWorms supplies neutral colours. |
| [Gameplay shapes](../packages/ow-setup/src/stock_game_resources/geometry.rs) | Tested RopeReplay collision spans for arrows, girders and cutters. |
| [Animation clocks](../packages/ow-setup/src/stock_game_resources/timings.rs) | Built-in timing metadata grouped by speed, wrapping and divisor. |
| [classes.deflate](../packages/ow-setup/src/stock_terrain_geometry/legacy_indices/classes.deflate) | Ordered palette keys and logical class IDs from W:A 3.8.1 Level/Custom themes, documented in the [directory](../packages/ow-setup/src/stock_terrain_geometry/legacy_indices/directory.rs). |
| [Startup demo](Games/demo.WAgame) | Project owner’s Demo.WAgame recording. |

The timeline counters use OpenWorms vector icons on the web and simple drawing
primitives on Windows. The desktop runtime ships the license from the pinned
Wasmtime C SDK with its DLL.

Keep private recordings and installation files outside the public site. Review the complete build before enabling Pages.
