# Graphics packs

Data-only packs such as Minimal and Legacy need no executable code. They never start the graphics worker. They remain the recommended starting point for pack authors.

An optional drawing program can provide closed cubic contours for the bodies in the world layer. Copy an ordinary pack, give it a new ID and name, put the portable drawing module beside `pack.toml`, and add:

```toml
[program]
module = "draw.wasm"
```

For a ZIP, put both files at the archive root. Select the pack explicitly. A consent prompt names the selected pack and explains that it contains code. Declining or rejecting the program leaves the current graphics in place. The first valid frame activates the pack. Programs never run during discovery, startup, or replay loading. They receive only drawing poses; they cannot change the simulation, send game input, access host imports, or get GPU handles.

## Build and load

- **Browser:** `python apps/web/build-web.py <new-directory>`. Serve the result from a static server. Choose **Graphics folder** or **Graphics file or ZIP**. Only an approved program starts a separate Worker and loads the Wasm validator.
- **Windows:** In an x64 MSVC developer prompt, run `python apps/desktop/build-desktop.py <new-directory> --windows-sdk <pinned-Wasmtime-51.0.0-C-SDK.zip>`. The one portable package contains the viewer and its fixed graphics helper. Drop a pack folder or ZIP on the replay window. Ctrl+Shift+G selects a ZIP or pack.toml, right-click the graphics control reloads, and G selects ordinary graphics.

The Windows helper needs AppContainer and Job Object support and a writable local application-data directory. It creates a private temporary directory and a capability-free AppContainer for the approved program, then removes both on orderly exit. No admin rights, user configuration, or manual profile setup are required. If the boundary cannot be established, the program is refused. Abrupt termination of the launcher itself or power loss can interrupt temporary cleanup. Native programmed frames currently use software rendering. The drawing interface is not a stable plug-in API or a general security guarantee.
