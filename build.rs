// Build steps for the Windows exe:
//  1. Compile icons/icon.ico into a resource, so Explorer, the taskbar and the
//     file list show the blue CW icon instead of a blank page.
//  2. Embed the manifest with a linker option. It selects common controls 6,
//     which the webview needs.

use std::path::PathBuf;
use std::process::Command;

/// Newest Windows SDK resource compiler, or None if there is no SDK.
fn find_rc() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var("ProgramFiles(x86)").ok()?);
    let bins = base.join("Windows Kits").join("10").join("bin");
    let mut found: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(&bins).ok()? {
        let path = entry.ok()?.path().join("x64").join("rc.exe");
        if path.exists() {
            found.push(path);
        }
    }
    found.sort();
    found.pop()
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=icons/icon.ico");

    let manifest = root.join("app.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());

    let icon = root.join("icons").join("icon.ico");
    if !icon.exists() {
        println!("cargo:warning=icons/icon.ico is missing, the exe has no icon");
        return;
    }

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_file = out.join("icon.rc");
    // The resource compiler reads a backslash as an escape, so double each one.
    let icon_text = icon.display().to_string().replace('\\', "\\\\");
    if std::fs::write(&rc_file, format!("1 ICON \"{}\"\n", icon_text)).is_err() {
        println!("cargo:warning=cannot write the icon script");
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found, the exe has no icon");
        return;
    };
    let res = out.join("icon.res");
    let built = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&rc_file)
        .status();
    match built {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg={}", res.display()),
        _ => println!("cargo:warning=the icon resource did not build"),
    }
}
