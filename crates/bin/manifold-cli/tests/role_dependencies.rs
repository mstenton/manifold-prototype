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

fn closing_delimiter(input: &str, start: usize, open: u8, close: u8) -> usize {
    let bytes = input.as_bytes();
    let mut depth = 0;
    let mut in_string = false;
    let mut escaped = false;

    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }

        match *byte {
            b'"' => in_string = true,
            byte if byte == open => depth += 1,
            byte if byte == close => {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => {}
        }
    }

    panic!("unterminated metadata JSON delimiter");
}

fn packages(metadata: &str) -> Vec<&str> {
    let start = metadata
        .find("\"packages\":[")
        .expect("cargo metadata must contain packages")
        + "\"packages\":".len();
    let end = closing_delimiter(metadata, start, b'[', b']');
    let array = &metadata[start + 1..end];
    let mut packages = Vec::new();
    let mut offset = 0;

    while let Some(start) = array[offset..].find('{') {
        let start = offset + start;
        let end = closing_delimiter(array, start, b'{', b'}');
        packages.push(&array[start..=end]);
        offset = end + 1;
    }

    packages
}

fn string_fields(object: &str, name: &str) -> Vec<String> {
    let field = format!("\"{name}\":\"");
    let mut values = Vec::new();
    let mut offset = 0;

    while let Some(start) = object[offset..].find(&field) {
        let start = offset + start + field.len();
        let end = object[start..]
            .find('"')
            .map(|end| start + end)
            .expect("cargo metadata string must close");
        values.push(object[start..end].to_string());
        offset = end + 1;
    }

    values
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

    let metadata = String::from_utf8(output.stdout).expect("cargo metadata must be UTF-8 JSON");
    let mut graph: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for package in packages(&metadata) {
        let manifest_path = string_fields(package, "manifest_path")
            .into_iter()
            .next()
            .expect("each metadata package must have a manifest path");
        let manifest_directory = PathBuf::from(manifest_path)
            .parent()
            .expect("a manifest path must have a parent")
            .to_path_buf();
        let dependencies = string_fields(package, "path")
            .into_iter()
            .map(PathBuf::from)
            .collect();
        graph.insert(manifest_directory, dependencies);
    }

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
