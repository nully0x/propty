use std::env;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let workspace = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("the crate lives at <workspace>/crates/<crate>");
    let dist = workspace.join("ui").join("dist");
    println!("cargo:rerun-if-changed={}", dist.display());

    let folder = if dist.join("index.html").exists() {
        dist
    } else if env::var("PROFILE").expect("cargo sets PROFILE") == "release" {
        panic!(
            "ui/dist/index.html is missing: run `npm --prefix ui run build` before a release build"
        );
    } else {
        let folder =
            PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("ui-not-built");
        std::fs::create_dir_all(&folder).expect("create the placeholder UI folder");
        std::fs::write(folder.join("index.html"), NOT_BUILT_PAGE)
            .expect("write the placeholder index.html");
        folder
    };

    println!("cargo:rustc-env=PROPTY_UI_FOLDER={}", folder.display());
}

const NOT_BUILT_PAGE: &str = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>propty — UI not built</title>
  </head>
  <body>
    <p>The UI is not built. This debug binary embeds a placeholder.</p>
    <p>
      Run <code>npm --prefix ui install &amp;&amp; npm --prefix ui run build</code>,
      then <code>cargo build -p propty-server</code>.
    </p>
  </body>
</html>
"#;
