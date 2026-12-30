// The architecture rules, as a test: the domain, the ports, and the service
// depend on no framework, nothing below the adapters knows an adapter, and
// the crate never reaches sideways into identity or projects.

use std::fs;
use std::path::{Path, PathBuf};

const FRAMEWORKS: [&str; 6] = ["axum", "sqlx", "tower", "hyper", "reqwest", "tokio"];

fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("a readable directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn workspace_dir(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative)
}

#[test]
fn core_domain_ports_and_service_import_no_framework() {
    let roots = [
        ("crates/core", workspace_dir("../core/src")),
        ("domain", workspace_dir("src/domain")),
        ("ports", workspace_dir("src/ports")),
        ("service", workspace_dir("src/service")),
    ];

    for (label, root) in roots {
        for file in sources(&root) {
            let text = fs::read_to_string(&file).expect("UTF-8 source");
            let text = text
                .split("#[cfg(test)]")
                .next()
                .expect("the text before the tests")
                .to_owned();
            for framework in FRAMEWORKS {
                assert!(
                    !text.contains(&format!("{framework}::"))
                        && !text.contains(&format!("use {framework}")),
                    "{} imports {framework}: {}",
                    label,
                    file.display()
                );
            }
        }
    }
}

#[test]
fn the_inner_layers_never_reach_into_the_adapters() {
    for root in ["src/domain", "src/ports", "src/service"] {
        for file in sources(&workspace_dir(root)) {
            let text = fs::read_to_string(&file).expect("UTF-8 source");
            assert!(
                !text.contains("crate::adapters"),
                "{} reaches into the adapters",
                file.display()
            );
        }
    }
}

#[test]
fn the_routing_table_is_wiring_only() {
    let routes =
        fs::read_to_string(workspace_dir("src/adapters/http/routes.rs")).expect("routes.rs");
    assert!(
        !routes.contains(".await"),
        "routes.rs must not run anything"
    );
    assert!(
        !routes.contains("sqlx"),
        "routes.rs must not know the database"
    );
    assert!(
        !routes.contains("Postgres") && !routes.contains("LocalDisk"),
        "routes.rs must not name adapters"
    );
}

#[test]
fn the_crate_never_depends_on_identity_or_projects() {
    let manifest = fs::read_to_string(workspace_dir("Cargo.toml")).expect("the crate manifest");
    let identity = format!("propty_{}", "identity");
    let projects = format!("propty_{}", "projects");
    let identity_dep = format!("propty-{}", "identity");
    let projects_dep = format!("propty-{}", "projects");
    assert!(
        !manifest.contains(&identity_dep) && !manifest.contains(&projects_dep),
        "the ledger reaches identity and projects only through its ports"
    );
    for root in ["src", "tests"] {
        for file in sources(&workspace_dir(root)) {
            let text = fs::read_to_string(&file).expect("UTF-8 source");
            assert!(
                !text.contains(&identity),
                "{} names identity",
                file.display()
            );
            assert!(
                !text.contains(&projects),
                "{} names projects",
                file.display()
            );
        }
    }
}
