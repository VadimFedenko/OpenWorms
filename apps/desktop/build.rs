// SPDX-License-Identifier: 0BSD
use std::{env, fs, path::PathBuf, process::Command};

// A normal Cargo shell may have the SDK installed without rc.exe on PATH.
fn resource_compiler() -> PathBuf {
    let path = env::var_os("PATH").unwrap_or_default();
    if let Some(rc) = env::split_paths(&path)
        .map(|dir| dir.join("rc.exe"))
        .find(|rc| rc.is_file())
    {
        return rc;
    }
    let sdk = env::var_os("WindowsSdkDir")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("ProgramFiles(x86)").expect("Windows SDK required"))
                .join("Windows Kits/10")
        });
    let host = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    fs::read_dir(sdk.join("bin"))
        .expect("Windows SDK not found. Try a Visual Studio developer prompt")
        .flatten()
        .map(|dir| dir.path().join(host).join("rc.exe"))
        .filter(|rc| rc.is_file())
        .max()
        .expect("rc.exe not found in the Windows SDK")
}

fn main() {
    println!("cargo:rerun-if-changed=openworms.rc");
    println!("cargo:rerun-if-changed=OpenWorms.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let resource = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = out.join("openworms.res");
        let status = Command::new(resource_compiler())
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg("openworms.rc")
            .status()
            .expect("could not run rc.exe");
        assert!(status.success(), "failed to compile OpenWorms icon");
        res
    } else {
        let obj = out.join("openworms.o");
        let status = Command::new("windres")
            .args(["-i", "openworms.rc", "-O", "coff", "-o"])
            .arg(&obj)
            .status()
            .expect("could not run windres");
        assert!(status.success(), "failed to compile OpenWorms icon");
        obj
    };
    println!("cargo:rustc-link-arg-bin=openworms={}", resource.display());
}
