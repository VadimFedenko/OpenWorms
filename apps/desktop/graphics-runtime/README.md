# Programmable graphics packs

Start with the [Minimal example](../../../User/Mods/Graphics/Minimal/README.md) for a fixed shape or a landing animation. Use a drawing program when you need custom logic to compute closed cubic contours for worm bodies.

## Drawing interface

The [host](../../../packages/ow-themes/src/contours.rs) selects up to 64 worms in or near the viewport. For each one it supplies three integers in order. The first indicates whether the worm is landing, the second is its Q16 landing progress (zero when absent) and the third indicates whether it faces left.

Return one closed contour per pose in the same order. Each contour contains 13 pairs of signed integer coordinates relative to the worm, all within ±72 pixels. Start with one point, then give four cubic Bézier segments with two control points and an endpoint each. The last point must equal the first.

The module has no host imports, game controls or GPU handles. The interface is experimental.

Give your copy of the pack a unique ID and name. Put `draw.wasm` next to `pack.toml` and add this table to the manifest.

```toml
[program]
module = "draw.wasm"
```

For ZIPs, put both files at the root. The [pack reader](../../../packages/ow-themes/src/external.rs) limits the manifest and module to 64 KiB each. ZIP archives can have up to 128 entries and must fit within 32 MiB both compressed and unpacked. Multi-disk archives and ZIP64 are unsupported.

## Load a program

Select the pack explicitly and confirm the prompt only if you trust its code. Discovery, startup and opening a recording never start the program. The first valid frame activates the pack. Declining the prompt or failing validation leaves the current graphics in place.

- **Browser.** Use the [custom pack picker](../../../User/README.md#graphics-packs). Approval starts a separate worker. Use **Disable graphics program** before changing the W:A folder.
- **Windows.** Drop the pack folder or ZIP onto the replay window, or press Ctrl+Shift+G to choose a ZIP or manifest. Right-click the graphics control to reload. Programmed frames currently use software rendering.

## Runtime requirements

The [web and Windows builds](../../../docs/development.md#windows-viewer) include the corresponding graphics runtime. Data-only packs leave it idle.

The Windows helper needs AppContainer and Job Object support and a writable local application-data directory. It creates a private temporary directory and a capability-free AppContainer for the approved program, then removes both on orderly exit. No admin rights, user configuration, or manual profile setup are required. If the boundary cannot be established, the program is refused. Abrupt termination of the launcher itself or power loss can interrupt temporary cleanup.
