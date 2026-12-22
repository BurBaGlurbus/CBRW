//! Lets `CBRW.exe` start on a computer without Steam and still find Steam's library when the
//! player goes online.
//!
//! Windows normally loads every library before a program starts and refuses to start it when
//! one is missing. `steam_api64.dll` is therefore loaded at the first call into it
//! (`net::steam` looks whether it is there first) and copied next to the program.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const LIBRARY: &str = "steam_api64.dll";
/// Where the `steamworks-sys` package keeps it.
const LIBRARY_IN_PACKAGE: &str = "lib/steam/redistributable_bin/win64/steam_api64.dll";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is = |name: &str, value: &str| env::var(name).is_ok_and(|found| found == value);
    if env::var_os("CARGO_FEATURE_STEAM").is_none()
        || !is("CARGO_CFG_TARGET_OS", "windows")
        || !is("CARGO_CFG_TARGET_ENV", "msvc")
    {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{LIBRARY}");
    println!("cargo:rustc-link-arg-bins=delayimp.lib");

    // OUT_DIR is target/<profile>/build/<package>/out.
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let Some(program_dir) = out_dir.ancestors().nth(3) else {
        return;
    };
    let copy = program_dir.join(LIBRARY);
    // Runs again when somebody deletes the copy.
    println!("cargo:rerun-if-changed={}", copy.display());
    match steamworks_package().map(|package| package.join(LIBRARY_IN_PACKAGE)) {
        Some(original) if original.exists() => {
            let same = fs::read(&original).ok() == fs::read(&copy).ok();
            if !same && let Err(error) = fs::copy(&original, &copy) {
                println!("cargo:warning=could not copy {LIBRARY}: {error}");
            }
        }
        _ => println!("cargo:warning={LIBRARY} not found, online play will not work"),
    }
}

/// Folder of the `steamworks-sys` source that this build uses.
fn steamworks_package() -> Option<PathBuf> {
    let cargo = env::var_os("CARGO")?;
    // Without the filter, cargo asks for packages of other systems that were never downloaded.
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline", "--locked"])
        .args(["--filter-platform", &env::var("TARGET").ok()?])
        .current_dir(env::var_os("CARGO_MANIFEST_DIR")?)
        .output()
        .ok()?;
    let metadata = String::from_utf8(output.stdout).ok()?;
    // The path is a JSON string, so `\` is written twice.
    let manifest = metadata
        .split("\"manifest_path\":\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(|path| path.replace("\\\\", "\\"))
        .find(|path| path.contains("steamworks-sys-"))?;
    Path::new(&manifest).parent().map(Path::to_path_buf)
}
