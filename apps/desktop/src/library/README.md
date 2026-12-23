# Desktop replay library

**Browse** pauses the viewer while the library is open. Back or Esc resumes the existing session. A tile or Random replay opens a recording. Search includes the selected public chat line. The default order is Newest first.

The indexer starts alongside the player and checks the configured replay folder recursively. It falls back to the game installation's User/Games folder and then the viewer's Games folder. The worker runs at low priority, checks again 12 seconds after a pass and reuses entries with the same relative path, length and modification time. A library selection leaves the configured root unchanged. A manual Open selection can update the remembered folder for the next launch.

The viewer stores private local data in User/ReplayCache, including filenames, player names and selected public chat lines. User/saved-replays.json is independent of the cache. With the viewer closed, the cache directory can be removed to force a fresh index. Bump VERSION in index.rs after changing the serialized model, classification rules or thumbnail generation.

The 200 MB file budget reserves 24 MB for the compressed manifest and atomic replacement. Palette PNGs are limited to 480 × 270. At capacity, new records still get metadata and foreground artwork. The scanner discards unreferenced images. The cover workers keep up to 96 MiB of finished tiles in RAM.

## Embedded assets

- schemes.bin stores the reference WSC data from SchemeDetector/catalog.json. Each record contains the UTF-8 family length (u8), scheme length (u16 LE), Intermediate baseline marker (u8), family bytes and raw SCHM bytes. detector.rs implements the classification rules.
- sprites.bin contains only reusable UI artwork. Each record contains the name length (u8), PNG length (u32 LE), UTF-8 key and PNG bytes. Flags come from recordings.

Both files are embedded at compile time. No HTML catalogue, Python runtime or separate detector process is required.

## Verification

Run cargo test --release -p openworms-desktop --bin openworms. The two ignored tests use the installed archive. Close the viewer, set OW_LIBRARY_TEST to the absolute path of OpenWorms/User and run scan_archive followed by scroll_library with --ignored --nocapture. The interactive test measures time through frame submission, excluding the pacing wait.
