"""Build the static replay viewer. Requires Rust's wasm32 target and wasm-bindgen-cli."""

import argparse
import base64
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys


try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib  # Python 3.10


ROOT = Path(__file__).resolve().parents[2]
TARGET = "wasm32-unknown-unknown"


# Ship only these folders, with the first as the initial choice. Never
# publish personal packs found beside them in a developer's User folder.
HOSTED_GRAPHICS = ("Minimal", "Legacy")


def ship_graphics(output):
    pack_dir = output / "User/Mods/Graphics"
    pack_dir.mkdir(parents=True)
    packs = []
    ids = set()
    for folder in HOSTED_GRAPHICS:
        source = ROOT / "User/Mods/Graphics" / folder / "pack.toml"
        with source.open("rb") as file:
            manifest = file.read(65537)
        if len(manifest) > 65536:
            raise ValueError(f"{source}: graphics manifest too large")
        try:
            metadata = tomllib.loads(manifest.decode("utf-8"))
        except (UnicodeError, ValueError) as error:
            raise ValueError(f"{source}: {error}") from error
        identity, name = metadata.get("id"), metadata.get("name")
        if (type(metadata.get("version")) is not int or metadata["version"] != 2
                or not isinstance(identity, str) or not re.fullmatch(r"[a-z0-9-]{1,48}", identity)
                or not isinstance(name, str) or not 1 <= len(name.strip().encode("utf-8")) <= 80):
            raise ValueError(f"{source}: invalid graphics pack identity")
        if identity in ids:
            raise ValueError(f"{source}: duplicate graphics pack ID {identity!r}")
        ids.add(identity)
        asset = pack_dir / identity
        asset.mkdir()
        (asset / "pack.toml").write_bytes(manifest)
        if folder == "Minimal":
            shutil.copyfile(source.with_name("README.md"), asset / "README.md")
        packs.append({"id": identity, "name": name, "folder": identity})
    catalog = {"version": 2, "default_id": packs[0]["id"], "packs": packs}
    (pack_dir / "catalog.json").write_text(json.dumps(catalog), encoding="utf-8")


def version_player(output):
    # Keep the loader, controls and styles from the same build across cached reloads.
    assets = [output / "index.html", output / "viewer.css", *sorted(output.glob("*.js"))]
    sources = {path: path.read_text(encoding="utf-8") for path in assets}
    digest = hashlib.sha256((output / "openworms_web_bg.wasm").read_bytes())
    for source in sources.values():
        digest.update(source.encode())
    version = digest.hexdigest()[:12]
    names = [re.escape("./" + asset.name) for asset in assets if asset.suffix != ".html"]
    names.append(re.escape("openworms_web_bg.wasm"))
    local_url = re.compile(r"""(["'])(""" + "|".join(names) + r""")\1""")
    for path, source in sources.items():
        updated = local_url.sub(rf"\1\2?v={version}\1", source)
        if updated != source:
            path.write_text(updated, encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", nargs="?", type=Path, default=ROOT / "dist/viewer",
                        help="new or empty directory (default: dist/viewer)")
    output = parser.parse_args().output.resolve()
    if output.exists() and (not output.is_dir() or any(output.iterdir())):
        parser.error(f"{output} is not empty; choose a fresh directory")

    build = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "openworms-web",
                    "--target", TARGET, "--target-dir", build], cwd=ROOT, check=True)
    subprocess.run(["wasm-bindgen", "--target", "web", "--no-typescript",
                    "--out-dir", output, build / TARGET / "release/openworms_web.wasm"],
                   check=True)
    shutil.copytree(ROOT / "apps/web/site", output, dirs_exist_ok=True)
    shutil.copyfile(ROOT / "LICENSE", output / "LICENSE")
    default_catalog = ROOT / "packages/ow-scene/src/english.lang"
    english = default_catalog.read_text(encoding="utf-8-sig")
    (output / "language-defaults.js").write_text(
        "globalThis.openWormsEnglish = " + json.dumps(english) + ";\n",
        encoding="utf-8",
    )
    demo = Path("User/Games/demo.WAgame")
    (output / demo.parent).mkdir(parents=True, exist_ok=True)
    shutil.copyfile(ROOT / demo, output / demo)
    ship_graphics(output)
    runtime = ROOT / "apps/desktop/graphics-runtime/build-runtime.py"
    subprocess.run([sys.executable, "-B", runtime, "web", output / "graphics-runtime"], check=True)
    # Only historical indexed maps request this table; it is not part of the initial Wasm.
    palette_classes = ROOT / "packages/ow-setup/src/stock_terrain_geometry/legacy_indices/classes.deflate"
    shutil.copyfile(palette_classes, output / "classes.deflate")
    script = output / "viewer.js"
    source = script.read_text(encoding="utf-8")
    marker = "__STOCK_INDICES_SHA256__"
    if source.count(marker) != 1:
        raise RuntimeError("Expected one stock indices integrity placeholder in viewer.js")
    digest = hashlib.sha256((output / "classes.deflate").read_bytes()).digest()
    script.write_text(source.replace(marker, base64.b64encode(digest).decode("ascii")), encoding="utf-8")
    version_player(output)
    print(f"Static viewer: {output}")


if __name__ == "__main__":
    main()
