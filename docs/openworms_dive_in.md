# Inside the OpenWorms engine

One idea from the discussions around **W:A 4.0** stuck with me. You should be able to change almost everything about how you play Worms and still land the same rope swing you did in 1999.

Here's a good way to see what that takes. Open an old replay, jump to a turn, switch graphics halfway through a swing and press **PLAY**. Which parts of the game have to change? Which ones have to stay exactly the same?

## 1. What happens when you open a replay?

A `.WAgame` file gives us the starting conditions and a stream of commands. To find out where the worm lands, we have to run the game.

1. [`ow-formats`](../packages/ow-formats/src/lib.rs) reads the recording, checks input limits and decodes the records. It can identify a map reference even if the viewer can't load that map.
2. [`ow-setup`](../packages/ow-setup/src/stock_replay.rs) resolves the map, prepares the rules and starts the round. A recording can supply its own wkTerrainSync theme. Some older recordings refer to a map in the player's installation by name.
3. [`ow-playback`](../packages/ow-playback/src/player.rs) feeds commands into the simulation and tracks where each batch came from. [`ow-sim`](../packages/ow-sim/src/lib.rs) advances the world one step at a time.

The CLI, Windows app and browser share these crates. The CLI can verify a self-contained recording without opening a window or loading a graphics pack.

**How do we know we got the swing right?** W:A left checkpoints in the recording. The [checksum verifier](../packages/ow-playback/src/replay.rs) handles the opening check (`0x09`) separately from periodic sync checks (`0x08`). A mismatch at the opening points us toward setup. A later mismatch gives us a stretch of gameplay to investigate, starting at the last matching check.

## 2. Why Rust?

The same simulation compiles to native code and WebAssembly. In the [browser](../apps/web/src/lib.rs), JavaScript handles browser events and file access while Rust decodes the replay, runs the match and prepares the scene.

The core crates [`ow-types`](../packages/ow-types/src/lib.rs), [`ow-math`](../packages/ow-math/src/lib.rs) and `ow-sim` use `#![no_std]` and forbid unsafe Rust. The simulator still allocates memory. What matters for reproducibility is that the host supplies the commands and logical timing, and the world owns its random streams. A slow browser frame doesn't change the gravity acting on a worm.

Rust also lets us give a frame number (`GameFrame`) and a countdown in milliseconds (`TimerMs`) different types. At 50 ticks per second, one tick takes 20 ms. Mixing up those units is an easy mistake for the compiler to catch.

## 3. Why a task tree?

Imagine a worm sets off a mine. The explosion cuts a hole in the ground. Another object checks for ground later in the same tick. Does it find any?

In W:A, **execution order is part of the physics**. Deferring the terrain change until the end of the tick could change the answer. An entity-component system could reproduce that ordering, but a task tree makes the dependencies easier to follow when working through W:A behaviour.

A [`RoundWorld`](../packages/ow-sim/src/state/mod.rs) keeps the shared `RoundSimulationState`, a `TaskTree` and the round's conclusion together. The [task implementation](../packages/ow-sim/src/tasks.rs) tracks three kinds of order separately.

- **Storage.** A `TaskId` contains a slot and a generation. Reusing a slot in `TaskStore` gives the new occupant a distinct identity.
- **Message delivery.** Parent and child links determine the order in which tasks receive messages. The `TaskData` enum distinguishes the round manager, teams, worms and objects.
- **Physics.** Ordered lists keep track of bodies, layers and fire targets. At the end of a frame, `complete_simulation_frame` sweeps removed tasks and compacts lists that need it.

Order also matters for [random numbers](../packages/ow-math/src/random.rs). Two runs can start with the same seed and still disagree if one consumes an extra random value before placing a crate.

## 4. How precise is a rope swing?

[`Fix16`](../packages/ow-types/src/lib.rs) stores a signed 16.16 fixed-point value. For a position, the smallest step is **1/65,536 of a pixel**. A difference that small can decide which side of a collision boundary a worm ends up on.

Some historical calculations depend on floating-point rounding. For example, [radial forces](../packages/ow-sim/src/environment_forces.rs) use a square root and division. [`ow_math::soft_float`](../packages/ow-math/src/soft_float.rs) implements the required operations using integers, including a way to reproduce single-precision rounding where the emulated build requires it.

Clippy rejects floating-point arithmetic and comparisons in the core. [CI](../.github/workflows/check.yml) also compiles a [simulation step](../.github/ci/sim_step.rs) to Wasm and validates it with `wasm-tools validate --features=-floats`. A tiny control module containing an `f32` instruction has to fail the same check. Rendering remains free to use floating point.

## 5. Which version of the rules applies?

The replay container version tells us how to read the file. The game logic version tells us how to play the round. The two can differ, and historical mods complicate things further.

During setup, [`RoundRuleSet`](../packages/ow-sim/src/init/rules.rs) expands the scheme into three groups of rules plus the weapon parameter table.

| Field | What it controls |
| --- | --- |
| `base: BaseScheme` | Turn time, sudden death, weapons and crate settings |
| `extended: ExtendedOptions` | Extended Scheme Options and imported RubberWorm settings |
| `version: VersionRules` | Effective logic version, RubberWorm emulation profile and build-specific behaviour |

One useful example is an old scheme whose bytes also look like RubberWorm options. In automatic mode, if the inferred mod settings fail the opening checksum, [setup tries a fresh world](../packages/ow-setup/src/stock_replay.rs) with RubberWorm disabled. It keeps that world only if it independently matches the recorded checksum. Otherwise the original diagnostics survive.

## 6. How can we change graphics in mid-air?

The [viewer](../packages/ow-viewer/src/render.rs) builds a read-only [`Scene`](../packages/ow-scene/src/lib.rs) from the current world and adds presentation details such as HUD labels, effects and camera position. Drawing another frame consumes no commands. A graphics pack can change how a worm looks without moving it.

[Minimal](../User/Mods/Graphics/Minimal/README.md) draws terrain masks and collision shapes. [Legacy](../User/Mods/Graphics/Legacy/pack.toml) uses sprites and palettes from a local W:A installation. Both are external packs. A [programmable pack](../apps/desktop/graphics-runtime/README.md) can supply WebAssembly drawing code. The module computes worm outlines from pose data. The host retains the scene and handles drawing.

On the Windows GPU path, [`ow-themes`](../packages/ow-themes/src/lib.rs) records drawing commands on a canvas and [`ow-render`](../packages/ow-render/src/lib.rs) draws them in order with wgpu. To exercise the software path, set `OPENWORMS_SOFTWARE=1` before [starting the desktop viewer](../apps/desktop/src/platform/surface.rs).

The terrain itself lives in the simulation. That's why the CLI can [export the damaged landscape](../packages/ow-formats/src/mapshot.rs) as a PNG level with `waLV` metadata even when no graphics pack is loaded.

## 7. What happens when you rewind or press PLAY?

**Seeking** restores a saved position and runs forward to the requested point. A [`ViewerSeekPoint`](../packages/ow-viewer/src/seek.rs) includes a playback checkpoint and presentation history. Restoring just the worm positions would leave the camera, chat and effects in the wrong turn.

**Taking over** creates a second world. In [`take_over`](../packages/ow-viewer/src/live.rs), the viewer calls `fork_local()`, starts a fresh `InputStream` and gives the local controls access to all teams. The recorded world stays at the point where you took over. Returning to the replay drops the local continuation. Even an incomplete recording can be continued if the round is still in play.

**Remote input** can use the same simulation boundary. [`TickBuffer`](../packages/ow-input/src/lib.rs) lets a host receive commands out of order and submit them in tick order. A [headless test](../packages/ow-controls/tests/headless.rs) compares local play with batches delivered in reverse order. A multiplayer client would still need to handle transport, player identity and command validation.

## 8. Where to start in the code

The two interactive hosts capture relative mouse movement explicitly. [`ow-controls::CameraControls`](../packages/ow-controls/src/camera.rs) collects and samples that motion beside the gameplay controller. The viewer routes it to the game target, inventory cursor or presentation camera. Camera motion and capture state stay out of the simulation input stream and replay data.

The three hosts live in [`apps/`](../apps/). See the [naming conventions](development.md#rust-naming-conventions) for new Rust code. For your own replay loop, start with `ow_playback::PlaybackSession`. For an interactive player with a camera and switchable graphics, start with [`ow_viewer::OwnedViewer`](../packages/ow-viewer/src/lib.rs).

| If you're changing… | Start in [`packages/`](../packages/) |
| --- | --- |
| File decoding and round setup | `ow-formats`, `ow-setup` |
| Arithmetic, physics and match rules | `ow-types`, `ow-math`, `ow-sim` |
| Key bindings, player actions and ordered input | `ow-bindings`, `ow-controls`, `ow-input` |
| Replay verification and seeking | `ow-playback`, `ow-viewer` |
| Scene data, graphics packs and GPU drawing | `ow-scene`, `ow-themes`, `ow-render` |
| Sound events, banks and mixing | [`ow-audio`](../packages/ow-audio/) |

[Build the viewers](development.md) · [Integrate the simulator](development.md#integrating-the-simulator) · [ReplayViewer controls](replay-viewer.md)
