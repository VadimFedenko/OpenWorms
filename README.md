<p align="center">
  <img src="docs/media/OpenWorms.svg" width="460" alt="OpenWorms">
</p>

<h1 align="center">Worms Armageddon, open source.</h1>

<p align="center">
  <strong><a href="https://vadimfedenko.github.io/OpenWorms/">Open ReplayViewer in your browser</a></strong> &middot;
  <a href="docs/replay-viewer.md">Viewer controls</a> &middot;
  <a href="docs/openworms_dive_in.md">Inside the engine</a> &middot;
  <a href="https://codeberg.org/VadimFedenko/OpenWorms">Codeberg mirror</a> &middot;
  <a href="LICENSE">0BSD</a>
</p>


Want to build your own W:A client, teach an AI to rope, or give the whole game a new look? The engine is yours!

OpenWorms is an independent, open-source reimplementation of W:A in Rust. The same physics byte-per-byte run natively on Windows and in a browser on desktop and mobile. No `WA.exe` required.

<details>
<summary><strong>Why Rust?</strong></summary>

- **Q16.16 W:A math and physics down to 1/65,536 of a pixel.** Fixed-point arithmetic keeps the same swing reproducible across devices. Rust lets us give positions, ticks and milliseconds distinct types so the compiler catches mix-ups.
- **Speed.** The simulator can run thousands of ticks without drawing a single frame. On average, WA.exe took roughly twice as long to export a log as the OpenWorms CLI took to run the same replay in our [benchmarks](docs/benchmarks.md). OW doesn't rely on heavy optimization. I like to keep the code simple, and that's actually where most of the speed comes from. I'd say it's about 90/10. The 90% you see on the surface is easy to read, and the tricky stuff is tucked away in the other 10%.
- **One engine everywhere.** The same Rust code compiles to native machine code for the desktop and WebAssembly for the browser.
- **Clippy!** The [simulation](packages/ow-sim/src/lib.rs) forbids unsafe Rust. Clippy rejects floating-point arithmetic and comparisons, and [CI](.github/workflows/check.yml) checks the compiled Wasm simulation step for floating-point instructions too.

</details>

## ReplayViewer

![ReplayViewer showing Kawoosh's sixth turn at 5:47, with nine kills and one self-kill](docs/media/ReplayViewer.png)

See those skulls at 5:47? Kawoosh killed nine of my worms that turn. I can rewind to my turn, hit **PLAY** and try it again, in this game from 2013.

I haven't seen Kawoosh in a decade. Getting to play my old friend's scheme again brings a tear to my eyes.

That game lasted **28 minutes and 45 seconds**. It's a RubberWorm match on a 2,000 × 4,000 map with a lot of explosions. On my PC, the OpenWorms CLI ran the whole thing in **6.50 seconds**. WA.exe took **9.96 seconds**.

Once ReplayViewer had indexed the match, jumping from the start to Kawoosh's last turn at **27:20** took **106 ms**. [See the timings for all three replays](docs/benchmarks.md#indexed-seeking). You can scrub through the same file on your phone, too.

[Try it with the demo](https://vadimfedenko.github.io/OpenWorms/) or drop in your own `.WAgame`. Choose **Continue with Minimal** to get straight in, or point the viewer at your W:A folder for the original graphics and sound.

ReplayViewer is just one example of what you can build with OpenWorms.

## So how close is it?

![The same rope shot in WA.exe and OpenWorms with Legacy graphics, side by side](docs/media/comparison.webp)

OpenWorms checks the simulation against W:A’s recorded checksums **byte for byte**. Load the original sprites from your W:A folder with **Legacy** and you can compare the two frames above **pixel for pixel**.

### Better replay compatibility than WA.exe

OpenWorms supports `.WAgame` versions **2 through 20**, all versions of **RubberWorm** and custom terrain embedded by **wkTerrainSync**.

OpenWorms even plays old replays that WA.exe itself can't. W:A can mistake ordinary scheme settings for RubberWorm options. If the opening checksum fails with RubberWorm enabled, OpenWorms tries again without it and switches only if the checksum matches.

### More responsive than WA.exe

OpenWorms supports both **interpolation and extrapolation**. Instead of interpolating between two past frames, OpenWorms can interpolate towards a predicted future frame.

As a result, OpenWorms can feel noticeably more responsive than WA.exe. You get smooth motion with optional compensation for input lag and up to 50 ms of adjustable extrapolation.

## Deep support for graphics mods

Switch Graphics Packs **halfway through a turn** while the game keeps running.

<p align="center">
  <img src="docs/media/graphics.gif" width="604" alt="Switching from Legacy sprites to Minimal hitboxes while the replay keeps running">
</p>



Installing a [custom graphics pack](User/README.md#graphics-packs) works a lot like installing a Minecraft shader pack.

**Minimal** draws the hitboxes. **Legacy** draws the original sprites. Both are ordinary folders in [User/Mods/Graphics](User/Mods/Graphics). You can even [draw worm bodies with WebAssembly](apps/desktop/graphics-runtime/README.md).

## But wait, there's more:

ReplayViewer also comes with... ReplayBrowser

<p align="center">
  <img src="docs/media/ReplayBrowser.webp" width="852" alt="Browsing a collection of W:A replays in ReplayBrowser">
</p>

One of my favorite little features of ReplayBrowser is the **Scheme Detector**. It looks at the scheme settings and the map to figure out what you were playing, then automatically sorts your replays into the right categories.

## Modularity in the spirit of 4.0

![OpenWorms package architecture. Replay and live input flow through ow-input into ow-sim. World state and events power the interactive viewer, graphics and audio packs, and headless CLI. Custom input sources and WebAssembly simulation mods are possible extensions.](docs/media/architecture.svg)

I put the code under [0BSD](LICENSE). Use it, change it, do whatever you want. You don't owe me credit.

[**Open a replay**](https://vadimfedenko.github.io/OpenWorms/) &middot; [Build a graphics pack](User/Mods/Graphics/Minimal/README.md) &middot; [Report a desync or pitch an idea](https://github.com/VadimFedenko/OpenWorms/issues)

## Legal

OpenWorms uses independently written Rust code to reproduce the maths and game rules needed to play old `.WAgame` files on platforms where W:A never shipped. **Minimal** can play replays without the original sprites or sounds. We don't bundle those with the viewer. **Legacy** reads artwork from your own installation. See the [inventory of bundled data](User/README.md#data-bundled-in-the-executables-and-site) for geometry, timing and palette data.

Under [EU Directive 2009/24/EC, Articles 1(2), 5(3) and 6](https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:32009L0024), copyright protects a program's expression, while its underlying ideas and principles remain free to implement. Lawful users may study how a program works during permitted use. The directive also allows limited decompilation when indispensable for interoperability with independently created software, subject to strict conditions on what information is available, how much code is examined and how the findings are used.

[Article 52 of the European Patent Convention](https://www.epo.org/en/legal/epc/2020/a52.html) excludes mathematical methods and rules for playing games **as such** from patentability.

---

<details>
<summary><strong>Controls, compatibility and known limits</strong></summary>

- **Ctrl+P** switches between replay and local play. **P** pauses and **Ctrl+F** switches camera modes.
- Replays with CPU teams and ProjectX schemes are unsupported.

[Local play](docs/replay-viewer.md#take-over-a-replay) &middot; [Chat](docs/replay-viewer.md#replay-chat) &middot; [Settings](User/README.md#language-and-controls) &middot; [Replay limits](docs/development.md#replay-limits-and-diagnostics)

</details>

<a id="quick-start"></a>
<details>
<summary><strong>Build and run locally</strong></summary>

Run the demo through the simulator without graphics or a W:A installation.

```sh
cargo run --locked --release -p openworms-cli -- apps/web/site/demo.WAgame
```

[Windows build](docs/development.md#windows-viewer) &middot; [Web build](docs/development.md#web-viewer) &middot; [Checks and packaging](docs/development.md#checks-and-packaging) &middot; [Asset inventory](User/README.md)

</details>
