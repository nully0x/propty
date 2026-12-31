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
        ("core", workspace_dir("../core/src")),
        ("domain", workspace_dir("src/domain")),
        ("ports", workspace_dir("src/ports")),
        ("service", workspace_dir("src/service")),
    ];
    for (label, root) in roots {
        for file in sources(&root) {
            let text = fs::read_to_string(&file).expect("UTF-8 source");
            let text = text.split("#[cfg(test)]").next().unwrap().to_owned();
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
    let routes = fs::read_to_string(workspace_dir("src/adapters/http/routes.rs")).expect("routes");
    assert!(!routes.contains(".await"));
    assert!(!routes.contains("sqlx"));
    assert!(!routes.contains("Postgres") && !routes.contains("LocalDisk"));
}

#[test]
fn the_crate_never_depends_on_identity_or_projects() {
    let manifest = fs::read_to_string(workspace_dir("Cargo.toml")).expect("manifest");
    let identity = format!("propty_{}", "identity");
    let projects = format!("propty_{}", "projects");
    let identity_dep = format!("propty-{}", "identity");
    let projects_dep = format!("propty-{}", "projects");
    assert!(
        !manifest.contains(&identity_dep) && !manifest.contains(&projects_dep),
        "the assets crate reaches identity and projects only through ports"
    );
    for root in ["src", "tests"] {
        for file in sources(&workspace_dir(root)) {
            let text = fs::read_to_string(&file).expect("source");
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
