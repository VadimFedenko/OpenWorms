"""Build the opt-in graphics runtime into a new output directory."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

SOURCE = Path(__file__).resolve().parent
SDK_SHA256 = "223aa083396c4501783e0013237620bc62afb37e0c695f7deea727123d649e2c"
SDK_ROOT = "wasmtime-v51.0.0-x86_64-windows-c-api"


def run(*args, cwd=None):
    subprocess.run(args, cwd=cwd, check=True)


def build_web(output, target):
    arch = "wasm32-unknown-unknown"
    run("cargo", "build", "--locked", "--release", "--lib", "--target", arch,
        "--manifest-path", SOURCE / "admission/Cargo.toml", "--target-dir", target)
    shutil.copytree(SOURCE / "web", output, dirs_exist_ok=True)
    module = target / arch / "release/openworms_graphics_admission.wasm"
    run("wasm-bindgen", "--target", "web", "--no-typescript",
        "--out-dir", output / "admission", module)


def build_windows(output, target, sdk_archive):
    if hashlib.sha256(sdk_archive.read_bytes()).hexdigest() != SDK_SHA256:
        raise ValueError("Expected the pinned Windows x64 Wasmtime 51.0.0 C SDK archive")
    with zipfile.ZipFile(sdk_archive) as archive:
        # Open only the pinned SDK, and do not write outside this private build directory.
        for name in archive.namelist():
            if not (target / name).resolve().is_relative_to(target):
                raise ValueError("Invalid SDK entry")
        archive.extractall(target)
    sdk = target / SDK_ROOT
    run("cargo", "build", "--locked", "--release", "--lib",
        "--manifest-path", SOURCE / "admission/Cargo.toml", "--target-dir", target)
    output.mkdir()
    bin_dir = output / "bin"
    bin_dir.mkdir()
    flags = ["/nologo", "/EHsc", "/utf-8", "/std:c++17", "/O2", "/MT"]
    run("cl", *flags, SOURCE / "launcher.cpp", "/Fe:" + str(output / "ow-graphics-launch.exe"),
        cwd=target)
    admission = target / "release/openworms_graphics_admission.dll"
    run("cl", *flags, "/I" + str(sdk / "include"), SOURCE / "draw.cpp",
        "/Fe:" + str(bin_dir / "draw.exe"), "/link", "/incremental:no",
        sdk / "lib/wasmtime.dll.lib", Path(str(admission) + ".lib"), cwd=target)
    shutil.copy2(admission, bin_dir)
    shutil.copy2(sdk / "lib/wasmtime.dll", bin_dir)
    shutil.copy2(sdk / "LICENSE", output / "Wasmtime-LICENSE")
    if (sdk / "NOTICE").is_file():
        shutil.copy2(sdk / "NOTICE", output / "Wasmtime-NOTICE")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("web", "windows"))
    parser.add_argument("output", type=Path)
    parser.add_argument("--windows-sdk", type=Path, help="Pinned C SDK zip (Windows only)")
    args = parser.parse_args()
    output = args.output.resolve()
    if output.exists():
        parser.error("Choose a new runtime output directory")
    if args.platform == "windows" and not args.windows_sdk:
        parser.error("Windows requires --windows-sdk and an x64 MSVC developer prompt")
    with tempfile.TemporaryDirectory(prefix="ow-graphics-build-") as scratch:
        # Publish only a complete runtime directory, even if a tool fails.
        target = Path(scratch).resolve()  # Expand Windows short paths before checking SDK entries.
        staged = target / "output"
        if args.platform == "web":
            build_web(staged, target)
        else:
            build_windows(staged, target, args.windows_sdk.resolve())
        shutil.copytree(staged, output)


if __name__ == "__main__":
    main()
