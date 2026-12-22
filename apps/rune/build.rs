//! On Windows, mdow.exe carries its own icon, version and manifest.

use rune_update::win_install::resources::{Resources, embed};
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let dir = Path::new("packaging/windows");
    let (icon, manifest) = (dir.join("mdow.ico"), dir.join("mdow.manifest"));
    let resources = Resources::new(&icon, &manifest, "mdow.exe", env!("CARGO_PKG_VERSION")).names(
        "Mdow",
        "Mdow",
        "Zain Wania",
    );
    embed(&resources).expect("embed the Windows resources");
}
