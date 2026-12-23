//! The icon and the version details of the Windows program. The manifest is GPUI's.

use std::path::PathBuf;

fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let set = |name| std::env::var(name).expect("set by cargo");
    let version = set("CARGO_PKG_VERSION");
    let numbers = [set("CARGO_PKG_VERSION_MAJOR"), set("CARGO_PKG_VERSION_MINOR"), set("CARGO_PKG_VERSION_PATCH")].join(",");
    let icon = format!("{}/assets/icon.ico", set("CARGO_MANIFEST_DIR").replace('\\', "/"));
    // GPUI gives its windows the icon with the id 1
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "ImageViewPlus"
      VALUE "ProductName", "ImageViewPlus"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "imageviewplus.exe"
      VALUE "LegalCopyright", "MIT License"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let path = PathBuf::from(set("OUT_DIR")).join("imageviewplus.rc");
    std::fs::write(&path, script).expect("cannot write the resource script");
    embed_resource::compile(&path, embed_resource::NONE).manifest_optional().expect("cannot compile the resources");
}
