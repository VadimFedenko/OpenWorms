# OpenWorms

OpenWorms is a Rust implementation of Worms Armageddon replay playback. The command-line tool, Windows viewer and browser viewer share the same simulation. The bundled external Minimal pack and the included demo work without an installed game. Legacy graphics need artwork from your own installation. Some older recordings reference maps from that installation by name, independently of the selected graphics pack.

## Replay viewer

The timeline fills as the recording is scanned. Each segment uses the moving team's color. Hover for the player, turn number and time. Icons mark individual kills (including drownings) and self-kills at their recorded times, spreading dense groups by at least three pixels. Hover for the turn start and totals or click the icon row to jump to the turn start. The skip buttons seek to the previous or next turn start. Drag the white handle to scrub and click the speed to cycle rates.

Choose a pack in Graphics. The gear opens replay files, display settings and details. At startup, drag the Worms Armageddon folder or its Data subfolder onto the Legacy dialog. Browsers with a directory picker also show a Choose game folder button. The viewer reads requested paths one at a time without indexing the installation. Choose Continue with Minimal to skip this step. Selecting Legacy later opens the same prompt. Use the full installation for custom voices, then click the speaker to enable sound. Open recordings separately or use Replay folder to list recordings directly inside a chosen directory where supported. Browser replay volume is stored locally. On Windows the slider saves `audio.replay_volume` (0–100) in `User/openworms.toml`. Without it the viewer starts at the game's master volume. PLAY restores game volume and Replay restores the replay level.

On Windows, Free Camera and Classic are available. Drag the landscape with the middle mouse button, including while paused. Left-click applies a targeted weapon immediately during local play. Press **Ctrl+F** or click **Camera** to switch between Free and Classic. Click **Graphics** to cycle packs. The arrow on either button opens its list. Home, Ctrl+Home and Scroll Lock retain their usual camera controls. The cursor stays free when the weapon panel is open. The mode is saved as `display.free_camera` in `User/openworms.toml`.

## Language and controls

On Windows, put a UTF-8 catalog such as `german.lang` in `User/Languages` and set
`[interface] language = "german"` in `User/openworms.toml`. For shortcuts, edit
`User/controls.cfg` and restart. In the web viewer, use Settings to import the
same two file formats. Imports and the web seek step stay in this browser; the
web viewer neither reads the Windows settings file nor uploads the imports.
Reset in Settings restores the built-in values.

A partial catalog or controls file inherits missing entries from the canonical
English catalog or factory bindings. Keep the key names and placeholders, for
example `{frame}`. A web catalog may set `meta.language` to a BCP 47 tag.
Keep the binding syntax in English even if the labels in the viewer are
translated. Chords use `+`, alternatives use `|`, and indexed commands accept
ranges such as `F1-F12`. `[common]` applies in both modes; `[replay]` and
`[play]` have separate scopes. The legacy `[game]` section is not active.

The in-viewer action list describes the current bindings on that platform.
Browser/system shortcuts, text-editing keys and normal UI clicks keep their
own behavior. The browser does not implement every desktop action. Touch
devices can use the on-screen controls during local play. The game HUD draws
with the selected pack's fonts; characters unsupported by both available
faces show a missing-glyph marker. Player names, replay chat and third-party
pack text are not translated.

## Take over a replay

Click **PLAY** or press **Ctrl+P** during playback or while paused. The current round continues at 50 ticks per second. You control each team in turn on the same keyboard. Physics, weapon charges and the turn timer continue between key presses. A recording that runs out mid-round can still be continued. Wait for any seek to finish first. If the round has ended, seek back into play.

* Use the arrows to move and aim. Hold Shift to keep facing the same way. Enter jumps forward or detaches, Backspace jumps up. Double-tap for the other jumps.
* Use F1–F12 to select a group and press again to cycle. The grave key selects utilities. Right-click for inventory and left-click a weapon. Use the number keys for fuse or herd size and minus/plus for bounce.
* Ctrl+right-click pins the weapon panel so it stays visible between actions and turns, and Ctrl+right-click again unpins it. Right-click still enters or leaves selection mode. In Free Camera, grab the game field to close selection mode and pan, even with the pinned panel visible.
* Press Space to fire or trigger. Hold and release for power. Left-click on the map for targeted weapons. Left and Right set strike direction or rotate a girder.
* Press P to pause or resume, Ctrl+H for help and Alt+Enter for full screen. The game pauses when the window loses focus. Escape opens the menu and suspends local play while it is open.

**Replay** or **Ctrl+P** discards the local continuation and restores the recording paused where you took over. The replay file stays unchanged. Local turns are held in memory only, and closing the viewer or opening a different replay discards them too. Edit the new `[play]` section of `User/controls.cfg` to change gameplay keys.

## Windows game menu

Escape opens the menu. Press Escape again or click outside to dismiss it. The menu shows team names, wins at the start of the recorded round and the win target. Release the Volume slider to save the master level in `[audio]` in `User/openworms.toml`. A command-line `--volume` override lasts for that launch unless you adjust the slider. Minimize Game keeps the replay open and Quit The Game closes the viewer. Opening the menu preserves the current playback or pause state.

Legacy slides the menu in from the left, chat from the top and the weapon panel from the right. The transitions use elapsed time even when playback is paused. Minimal shows and hides all three immediately.

## Graphics packs

Keep User next to the executable. Install graphics packs under
[User/Mods/Graphics](User/Mods/Graphics) as folders with pack.toml at the
root, or as ZIPs with pack.toml at the root. Minimal and Legacy are ordinary
external packs; neither ships in the executable or Wasm. Without a usable
pack the viewer still opens and plays replays, but cannot draw the game.
The CLI needs no pack.

Minimal is the [author example](User/Mods/Graphics/Minimal/README.md).
The current v2 manifest replaces the former experimental v1 overlay.
In the browser, choose a hosted pack, a local pack.toml with its draw.wasm, or an external
TOML/ZIP. The browser remembers the latest successful data-only import until the page closes.
Select a programmable pack explicitly and confirm before its code runs. It is
not started from the catalog, on launch, or when opening another replay.
See [Graphics packs](apps/desktop/graphics-runtime/README.md) for the drawing
profile and package requirements.
On Windows, invalid packs and both copies of a duplicate ID are reported without hiding other packs.
To use Legacy, first select your original W:A folder. OpenWorms
does not upload or package that artwork.

## Replay chat

Page Down opens the chat and Page Up hides it. Ctrl+Up and Ctrl+Down adjust its fixed height one row at a time. You can also drag the lower edge. The Windows bindings are in `User/controls.cfg`.

With chat open, press Enter during replay or type / during local play to start a slash command. Type `ex name` or `ignore name` to hide public messages from a player, and `inc name` or `unignore name` to restore them. Omit the name to change everyone. Enter applies the command and Escape cancels it. Ctrl+F1 through Ctrl+F7 toggle individual players. These filters survive seeking within the same recording.

Anonymous messages appear in yellow brackets. Alliance messages use the alliance colour. When the recorded local player is outside the alliance, only `*Whisper*` appears. Replay viewing does not send messages or activate away mode.

## Try it locally

```sh
cargo run --locked --release -p openworms-cli -- apps/web/site/demo.WAgame
```

Build the Windows viewer's portable package from an x64 MSVC developer prompt
with the pinned Wasmtime C SDK ZIP. The package includes the viewer and the
restricted drawing helper; ordinary graphics do not start it.

```powershell
python apps/desktop/build-desktop.py dist/desktop --windows-sdk C:/path/to/wasmtime-v51.0.0-x86_64-windows-c-api.zip
& dist/desktop/openworms.exe apps/web/site/demo.WAgame
```

To build the static web viewer, install Python 3.11 or later (or Python 3.10 with `tomli`), the Rust Wasm target and the CLI matching the pinned `wasm-bindgen` crate. The build generates the hosted catalog from the shipped manifests:

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130
python apps/web/build-web.py
python -m http.server 8000 --bind 127.0.0.1 --directory dist
```

Open [the local viewer](http://127.0.0.1:8000/viewer/), then select the demo or a replay file. The build writes to a new or empty directory; pass another output directory for a second build. Serve the result over HTTP rather than opening its HTML file directly.

## Replay limits and diagnostics

To save a terrain PNG at a replay position, append the position and a new path to the CLI command, for example `apps/web/site/demo.WAgame 0 opening.png`. Existing files are never overwritten. Requests beyond the recording fail before creating a file. For large archives put `--large` before the input path.

| Host | File | Header | Commands | Decoded payload | Commands per batch |
| --- | ---: | ---: | ---: | ---: | ---: |
| Web | 32 MiB | 8 MiB | 1,000,000 | 16 MiB | 32,768 |
| Windows and CLI | 128 MiB | 32 MiB | 2,000,000 | 64 MiB | 65,536 |
| CLI with `--large` | 256 MiB | 64 MiB | 4,000,000 | 128 MiB | 131,072 |

A batch includes the terminating opcode 2. The browser also limits the embedded map block to 16 MiB and PNG maps to 16,777,216 pixels. These limits bound individual inputs. Peak memory also depends on the map, artwork and seek history.

The CLI stops on a required checksum failure. The viewers report the first warning and count while allowing playback to continue. In Windows, open **Replay details** from the gear for the warning and version information. The sync counter counts matching periodic checks. The opening checksum has its own status. The timeline length is an estimate until EOF. Dragging to the right edge requests the actual end.

CPU-controlled teams and numbered map selectors are unsupported. The replay clock runs at 50 ticks per second at normal speed and does not apply the scheme's Game Engine Speed multiplier.

## Workspace

Cargo doesn't give `crates/` any special meaning. Here, `packages/` contains reusable libraries and `apps/` contains the three entry points: CLI, Windows desktop and web.

| Libraries | Responsibility |
| --- | --- |
| `ow-types`, `ow-math` | Shared types and deterministic arithmetic |
| `ow-sim` | Match state, physics, turns and checksums |
| `ow-formats`, `ow-setup` | Read files and prepare the initial world |
| `ow-controls` | Translate player actions into simulation events for one team or all teams |
| `ow-bindings` | Shared binding file, action identifiers and localized shortcut labels |
| `ow-input` | Order commands, submit batches and retry unconsumed events |
| `ow-playback` | Replay inputs, advancement and verification |
| `ow-scene`, `ow-themes`, `ow-render` | Scene data, graphic packs and drawing |
| `ow-audio` | Sound events, banks and mixing |
| `ow-viewer` | Playback controls, seeking and frame presentation |

Each world owns a separate `CommandQueue`. Replay playback keeps file offsets and frame boundaries in `ow-playback`. Local play and shot review use `InputStream` to submit one batch per tick through the same queue. Save the stream with the world when branching.

For remote input, validate ownership, commands and packet limits before inserting one authoritative batch per tick into `TickBuffer`. Call `pop_ready()` in order. Wait on `None` and advance even for an empty batch. The [headless test](packages/ow-controls/tests/headless.rs) compares local play against reverse-order delivery.

Use `ReplayLimits::read` and `ReplayLimits::parse` to enforce a host profile before setup. A `RoundSnapshot` belongs to the world that created it and its clones. Finish a `ReplayStep` on its issuing feed. A clone can finish an already pending step, then issues its own steps. Drop the `IndexUpdates` stream to cancel a background scan.

See [the project walkthrough](openworms_dive_in.md) for a more detailed guide.

## Checks and Pages

The [web workflow](.github/workflows/check.yml) checks formatting, Clippy, rustdoc with warnings denied, workspace tests, the CLI demo and the standalone web build. It validates the compiled simulation step with Wasm floating-point support disabled; presentation code is outside that gate. The synthetic demo is a smoke test, not a replay parity corpus.

Replay regression tests, local recordings and CLI and Wasm checks live in the separate ReplayChecks workspace. Neither builds nor CI require access to that workspace. See the [asset inventory](User/README.md) for the provenance of the built-in data.

Every push to `main` builds the [web viewer](https://vadimfedenko.github.io/OpenWorms/). After the web checks pass, GitHub Actions publishes only `dist/viewer` to GitHub Pages. Automatic Rust checks exclude the desktop crate. Pull requests and manual checks do not publish. In Settings > Pages, keep the source set to GitHub Actions.

For a portable Windows build, open [Build Windows desktop](https://github.com/VadimFedenko/OpenWorms/actions/workflows/desktop.yml) in Actions, choose **Run workflow** and select the branch. This manual workflow checks the full workspace and uploads the verified package as the `OpenWorms-Windows-x64` artifact. It does not update Pages.

Review the [asset inventory](User/README.md) before adding data to the public build. The synthetic demo does not establish redistribution rights for the bundled terrain data.
