//! §5.2 is a build-time boundary: Providers and Adapters may not reach one
//! another through any chain of workspace dependencies.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Provider,
    Adapter,
    Core,
    Integrator,
    Protocol,
    Vocab,
}

fn role(manifest_directory: &Path, workspace_root: &Path) -> Option<Role> {
    let crate_directory = manifest_directory
        .strip_prefix(workspace_root.join("crates"))
        .ok()?;
    match crate_directory.components().next()?.as_os_str().to_str()? {
        "provider" | "providers" => Some(Role::Provider),
        "adapter" | "adapters" => Some(Role::Adapter),
        "core" => Some(Role::Core),
        "integrator" | "integrators" => Some(Role::Integrator),
        "protocols" => Some(Role::Protocol),
        "vocab" => Some(Role::Vocab),
        _ => None,
    }
}

#[test]
fn role_dependencies_preserve_the_declared_boundaries() {
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("manifold-cli must be nested below the workspace root");
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1"])
        .current_dir(workspace_root)
        .output()
        .expect("cargo metadata must start");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata is JSON");
    // Every edge to a workspace crate, whatever it is for: a dependency only the
    // tests have is still a way for one role to reach another.
    let mut graph: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for package in metadata["packages"].as_array().expect("packages") {
        let manifest_directory = Path::new(
            package["manifest_path"]
                .as_str()
                .expect("a package has a manifest"),
        )
        .parent()
        .expect("a manifest path has a parent")
        .to_path_buf();
        let dependencies = package["dependencies"]
            .as_array()
            .expect("dependencies")
            .iter()
            .filter_map(|dependency| dependency["path"].as_str())
            .map(PathBuf::from)
            .collect();
        graph.insert(manifest_directory, dependencies);
    }
    assert!(
        graph
            .keys()
            .any(|directory| role(directory, workspace_root).is_some()),
        "no crate has a role: the layout has moved and this checks nothing"
    );

    for (source, dependencies) in &graph {
        let Some(source_role) = role(source, workspace_root) else {
            continue;
        };
        let forbidden = match source_role {
            Role::Provider => vec![Role::Adapter, Role::Core, Role::Integrator],
            Role::Adapter => vec![Role::Provider],
            Role::Core => Vec::new(),
            Role::Integrator | Role::Vocab => Vec::new(),
            Role::Protocol => vec![
                Role::Adapter,
                Role::Core,
                Role::Integrator,
                Role::Provider,
                Role::Vocab,
            ],
        };
        let mut seen = HashSet::new();
        let mut pending = dependencies.clone();
        while let Some(dependency) = pending.pop() {
            if !seen.insert(dependency.clone()) {
                continue;
            }
            if role(&dependency, workspace_root).is_some_and(|role| forbidden.contains(&role)) {
                panic!(
                    "{} depends on {} across a role boundary",
                    source.display(),
                    dependency.display()
                );
            }
            if let Some(next) = graph.get(&dependency) {
                pending.extend(next.iter().cloned());
            }
        }
    }
}
