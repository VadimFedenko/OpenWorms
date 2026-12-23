# Building and integrating OpenWorms

Run commands from the repository root with Rust and Cargo installed. For a quick CLI check, use the [demo command](../README.md#quick-start).

## Rust naming conventions

| Rust items | Convention | Examples |
| --- | --- | --- |
| Types, structs, traits and enums | `PascalCase` | `RoundWorld`, `GraphicsPack`, `TaskData` |
| Variables, parameters, fields, functions and modules | `snake_case` | `scaled_pixels`, `take_over`, `text_hud` |
| Constants and statics | `SCREAMING_SNAKE_CASE` | [`SEEK_POINT_INTERVAL`](../packages/ow-viewer/src/seek.rs) |
| Acronyms in type names | Capitalize only the first letter of each acronym | [`TaskId`](../packages/ow-sim/src/tasks.rs), [`UiPack`](../packages/ow-themes/src/lib.rs), [`TextHud`](../packages/ow-themes/src/text_hud.rs) |

## Windows viewer

Use an x64 MSVC Developer PowerShell with Python on the path. Set `--windows-sdk` to the [pinned Wasmtime 51.0.0 C SDK archive](../.github/workflows/desktop.yml). Choose a new output directory. The [packaging script](../apps/desktop/build-desktop.py) refuses to overwrite an existing one.

```powershell
python apps/desktop/build-desktop.py dist/desktop --windows-sdk C:/path/to/wasmtime-v51.0.0-x86_64-windows-c-api.zip
& dist/desktop/openworms.exe apps/web/site/demo.WAgame
```

To use your installation, append `--game "D:\Games\Worms Armageddon" --graphics legacy` to the viewer command. Add `--no-sound` for silent playback. The package includes the viewer, default user files and the [graphics helper](../apps/desktop/graphics-runtime/README.md). Players do not need the SDK.

## Web viewer

Install Python 3.11 or later (or Python 3.10 with `tomli`), the Rust Wasm target and the CLI matching the pinned `wasm-bindgen` crate. The build generates the hosted catalog from the shipped manifests.

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version 0.2.130
python apps/web/build-web.py
python -m http.server 8000 --bind 127.0.0.1 --directory dist
```

Open [the local viewer](http://127.0.0.1:8000/viewer/), then drop in a recording to replace the demo. The build writes to a new or empty directory. Pass another output directory for a second build. Use HTTP so the browser can load the Wasm module.

Append `?webgpu` to the local viewer URL to test WebGPU.

## Replay limits and diagnostics

The [CLI](../apps/cli/src/main.rs) accepts `openworms-cli [--large] REPLAY [POSITION MAP.png]`. The position is a replay step count. For example, `openworms-cli apps/web/site/demo.WAgame 0 opening.png` saves the initial terrain. The CLI refuses to overwrite a file or export past the end of the recording. It has no game-folder option for maps referenced by name.

The [reader limits](../packages/ow-formats/src/replay.rs) apply to each recording.

| Host | File | Header | Commands | Decoded payload | Commands per batch |
| --- | ---: | ---: | ---: | ---: | ---: |
| Web | 32 MiB | 8 MiB | 1,000,000 | 16 MiB | 32,768 |
| Windows and CLI | 128 MiB | 32 MiB | 2,000,000 | 64 MiB | 65,536 |
| CLI with `--large` | 256 MiB | 64 MiB | 4,000,000 | 128 MiB | 131,072 |

A batch includes the terminating opcode 2. The browser also limits the embedded map block to 16 MiB and PNG maps to 16,777,216 pixels. These limits bound individual inputs. Peak memory also depends on the map, artwork and seek history.

The CLI stops on a required checksum failure. See [playback warnings](replay-viewer.md#playback-warnings) for the viewer's diagnostics.

## Integrating the simulator

Keep each world's pending commands with that world when branching. [ReplayFeed](../packages/ow-playback/src/feed.rs) tracks command provenance and file offsets in its own queue. Local play uses a separate [InputStream](../packages/ow-input/src/lib.rs). Both use the same `CommandQueue` implementation.

For remote input, validate ownership, commands and packet limits before inserting one authoritative batch per tick into `TickBuffer`. Call `pop_ready()` in order. Wait on `None` and advance even for an empty batch. The [headless test](../packages/ow-controls/tests/headless.rs) compares local play against reverse-order delivery.

Use `ReplayLimits::read` and `ReplayLimits::parse` to enforce a host profile before setup. A `RoundSnapshot` belongs to the world that created it and its clones. Finish a `ReplayStep` on its issuing feed. A clone can finish an already pending step, then issues its own steps. Drop the `IndexUpdates` stream to cancel a background scan.

## Checks and packaging

The [checks workflow](../.github/workflows/check.yml) runs formatting, Clippy, rustdoc with warnings denied, tests, a CLI smoke test and the static web build. Clippy, rustdoc and the automatic Rust test run exclude the desktop crate. The [smoke test recording](../tests/fixtures/quartz-slate.WAgame) is a synthetic test fixture that runs to position 1600. It is separate from the [web demo](../apps/web/site/demo.WAgame). For broader regression testing, local recordings and CLI and Wasm checks live in the separate ReplayChecks workspace. Builds and CI work without it.

After checks pass, pushes to `main` publish `dist/viewer` to [GitHub Pages](https://vadimfedenko.github.io/OpenWorms/). Keep **Settings → Pages → Source** set to **GitHub Actions**. Review the [asset inventory](../User/README.md#data-bundled-in-the-executables-and-site) before adding data to the public build.

For a portable Windows build, open [Build Windows desktop](https://github.com/VadimFedenko/OpenWorms/actions/workflows/desktop.yml) in Actions, choose **Run workflow** and select the branch. This manual workflow checks the full workspace and uploads the verified package as the `OpenWorms-Windows-x64` artifact. It does not update Pages.
