// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Windows: embed the app icon, version info (VERSIONINFO) and the application manifest
//! (per-monitor DPI awareness: `src/windows_manifest.rs`) into `quatrelle.exe`, so it
//! shows in Explorer, the taskbar, the Start menu and Alt-Tab.
//!
//! Linux: the binary looks first in `../lib/quatrelle` beside it for the libraries the window
//! loads at run time, where the AppImage carries the X11 keyboard ones a desktop may lack
//! (packaging/linux/package.sh). No other package installs that folder. It is an RPATH, not a
//! RUNPATH: the loader looks there for the libraries' own dependencies too (libxkbcommon-x11
//! needs libxcb-xkb, carried beside it), which a RUNPATH doesn't pass on.
//!
//! On every other target this does nothing. A missing resource compiler is a warning, so a
//! cross-compile from macOS or Linux still links, unless `QUATRELLE_REQUIRE_WINRES=1` turns it
//! into an error (release builds: packaging/windows/package.ps1).

#[path = "src/windows_manifest.rs"]
mod windows_manifest;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/windows_manifest.rs");
    println!("cargo:rerun-if-changed=../../assets/app-icon/quatrelle.ico");
    println!("cargo:rerun-if-env-changed=QUATRELLE_REQUIRE_WINRES");
    println!("cargo:rerun-if-env-changed=QUATRELLE_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=QUATRELLE_BUILD_DATE");
    let os = std::env::var("CARGO_CFG_TARGET_OS");
    if os.as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib/quatrelle");
    }
    if os.as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/app-icon/quatrelle.ico")
        .set_manifest(windows_manifest::WINDOWS_MANIFEST)
        .set("ProductName", "Quatrelle")
        .set("FileDescription", "Quatrelle email")
        .set("CompanyName", "Didier Gaudin")
        .set("LegalCopyright", "Copyright (c) the Quatrelle authors. MIT OR Apache-2.0.")
        .set("OriginalFilename", "quatrelle.exe")
        .set("InternalName", "quatrelle");
    if let Err(e) = res.compile() {
        if std::env::var_os("QUATRELLE_REQUIRE_WINRES").is_some() {
            eprintln!("embedding Windows resources failed: {e}");
            std::process::exit(1);
        }
        println!("cargo:warning=quatrelle.exe built without icon/version resources: {e}");
    }
}
