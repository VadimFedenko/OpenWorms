"""Build the portable Windows viewer and its restricted graphics runtime."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
RUNTIME = Path(__file__).resolve().parent / "graphics-runtime"
BUNDLED_FILES = (
    ("User/Games/demo.WAgame", "Games/demo.WAgame"),
    ("apps/desktop/defaults/openworms.toml", "openworms.toml"),
    ("apps/desktop/defaults/controls.cfg", "controls.cfg"),
    ("packages/ow-scene/src/english.lang", "Languages/english.lang"),
    ("User/Mods/Graphics/Minimal/pack.toml", "Mods/Graphics/Minimal/pack.toml"),
    ("User/Mods/Graphics/Minimal/README.md", "Mods/Graphics/Minimal/README.md"),
    ("User/Mods/Graphics/Legacy/pack.toml", "Mods/Graphics/Legacy/pack.toml"),
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new portable viewer directory")
    parser.add_argument("--windows-sdk", type=Path, required=True,
                        help="pinned Wasmtime 51 Windows x64 C SDK ZIP")
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists():
        parser.error("Choose a new output directory")
    if os.name != "nt":
        parser.error("Use an x64 MSVC developer prompt on Windows")
    target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "openworms-desktop",
                    "--target-dir", target], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory(prefix="ow-desktop-package-") as directory:
        staged = Path(directory) / "viewer"
        staged.mkdir()
        shutil.copy2(target / "release/openworms.exe", staged)
        shutil.copy2(ROOT / "LICENSE", staged)
        for source, name in BUNDLED_FILES:
            path = staged / "User" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / source, path)
        subprocess.run([sys.executable, "-B", RUNTIME / "build-runtime.py", "windows",
                        staged / "graphics-runtime", "--windows-sdk", args.windows_sdk.resolve()],
                       check=True)
        shutil.copytree(staged, output)
    print(f"Portable OpenWorms: {output}")


if __name__ == "__main__":
    main()
