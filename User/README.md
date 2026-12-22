# OpenWorms user files

Settings and translations can be left at their defaults.
Factory settings and key bindings live in apps/desktop/defaults; the portable
build copies them into User. Any edits you make in User stay local. The built-in
English catalog is the starting point for the portable User/Languages/english.lang. A graphics pack is
required to draw a replay, but not to load or verify it. Stock replays use the geometry and timing data built into openworms.exe. An executable
in a source checkout also finds this directory above a workspace-local target directory.
The portable viewer uses User next to the executable; --user-dir selects another directory.

When upgrading, do not overwrite a customized User/openworms.toml. If the setting
file is absent, values from assets/config/openworms.toml are imported with paths
still pointing to their original destinations. Older controls and languages remain
readable. Old map directories are not moved; choose their files manually.

- openworms.toml: settings and inline reference.
- controls.cfg: keyboard and mouse bindings.
- Languages/: UI text catalogs.
- Games/: replay storage.
- SavedLevels/: optional map storage.
- Mods/Graphics/: external graphics folders and ZIPs. Minimal is the author example;
  Legacy refers to artwork in your own W:A installation.
- Mods/Sound/: optional sound pack folders.

## Data bundled in the executables and site

| Data | Recorded source and method | Version and distribution review |
| --- | --- | --- |
| [Terrain geometry](../packages/ow-setup/src/stock_terrain_geometry/mod.rs) and [decorations](../packages/ow-setup/src/stock_terrain_geometry/decorations.rs) | RopeReplay measurements of occupancy and placement. OpenWorms supplies neutral colours. | Exact source build and public redistribution status unconfirmed. |
| [Gameplay shapes](../packages/ow-setup/src/stock_game_resources/geometry.rs) | Tested RopeReplay collision spans for arrows, girders and cutters. | Exact source build and public redistribution status unconfirmed. |
| [Animation clocks](../packages/ow-setup/src/stock_game_resources/timings.rs) | Built-in timing metadata grouped by speed, wrapping and divisor. | Original measurement procedure, source build and distribution status need confirmation. |
| [classes.deflate](../packages/ow-setup/src/stock_terrain_geometry/legacy_indices/classes.deflate) | Ordered palette keys and logical class IDs from W:A 3.8.1 Level/Custom themes, documented in the [directory](../packages/ow-setup/src/stock_terrain_geometry/legacy_indices/directory.rs). | Shipped with the static viewer for older terrain checks. Review distribution rights before publication. |
| [Demo](../apps/web/site/demo.WAgame) | Synthetic Quartz vs Slate recording used for the 1,600-position smoke test. | Generator and original build are undocumented. Included in local builds. |

The timeline counters use OpenWorms vector icons on the web and simple drawing
primitives on Windows. The desktop runtime ships the license from the pinned
Wasmtime C SDK with its DLL.

Keep private recordings and installation files outside the public site. Review the complete build before enabling Pages.

## Match display

The viewer sets the match mode and filters information before drawing. Both HUDs
read the same clocks, inventory, standings, object captions and event queue.

* In a recording, Shift + Alt + Delete toggles detailed timing, mine labels and
  crate contents. Use the coloured tabs in the inventory to inspect alliances.
* Ctrl + P switches to local control. Countdown times use whole seconds.
  Crate Spy reveals contents for the playing side. R reviews a saved shot
  and returns to the local game. The R badge shows the remaining review time.
* Delete cycles the label rows. Alt + Delete switches the label background.
  Shift + Delete switches standings auto-hide. Insert cycles six detail levels.
  Packs can omit scenery layers, so adjacent levels may look alike.
* Set round_clock in the display settings to show or hide the sudden death clock.
  The local menu sends Draw or Sudden Death to the local game on its next step.
  The scheme determines what happens when the round timer expires.

### Graphics pack authors

The optional [hud.overlay] table accepts RGB values for panel, edge, alert,
laser, utility and super_weapon. The icon_size range is 16 to 32 logical pixels.
Missing fields use defaults. Legacy uses installed icons and fonts. Minimal
uses short weapon labels and the pack palette. The viewer supplies visibility
and timing to both through ow_scene. An external host can also supply the
viewing alliance and player connection status. Replay files alone cannot
supply live connection measurements.
