//! Release version markers and local crate lock entries.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::Error;

/// Checks every manifest, marker and local lock entry.
pub fn check(root: &Path) -> Result<String, Error> {
    let version = workspace_version(root)?;
    let names = local_crate_names(root)?;
    let mut problems = Vec::new();
    let cargo = read_sections(&root.join("Cargo.toml"))?;
    if let Some(dependencies) = cargo.get("workspace.dependencies") {
        for (name, raw) in dependencies {
            if !raw.contains("path") {
                continue;
            }
            let declared = quoted_value(raw, "version");
            if declared.as_deref() != Some(version.as_str()) {
                problems.push(format!(
                    "Cargo.toml workspace dependency {name} is {declared:?}, expected {version:?}"
                ));
            }
        }
    }
    let pyproject = read_sections(&root.join("hosts/python/pyproject.toml"))?;
    if pyproject
        .get("project")
        .and_then(|project| project.get("version"))
        .map(|raw| raw.trim_start_matches('"').trim_end_matches('"'))
        != Some(python_version(&version).as_str())
    {
        problems.push("hosts/python/pyproject.toml version disagrees with Cargo.toml".to_owned());
    }
    let package: Value = crate::util::read_json(&root.join("frontend/package.json"))?;
    if package.get("version").and_then(Value::as_str) != Some(version.as_str()) {
        problems.push("frontend/package.json version disagrees with Cargo.toml".to_owned());
    }
    let dockerfile =
        std::fs::read_to_string(root.join("Dockerfile")).map_err(|source| Error::Io {
            path: root.join("Dockerfile"),
            source,
        })?;
    let dockerfile_version = dockerfile
        .lines()
        .find_map(|line| line.strip_prefix("ARG VERSION="));
    if dockerfile_version != Some(version.as_str()) {
        problems.push("Dockerfile ARG VERSION disagrees with Cargo.toml".to_owned());
    }
    for entry in std::fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        let manifest = entry.path().join("Cargo.toml");
        let Ok(sections) = read_sections(&manifest) else {
            continue;
        };
        let Some(package) = sections.get("package") else {
            continue;
        };
        if package.get("version.workspace").map(String::as_str) == Some("true") {
            continue;
        }
        if package.get("version").map(String::as_str) != Some(&quoted(&version)) {
            let relative = manifest.strip_prefix(root).unwrap_or(&manifest);
            problems.push(format!(
                "{} version disagrees with Cargo.toml",
                relative.display()
            ));
        }
    }
    for relative in ["Cargo.lock", "fuzz/Cargo.lock"] {
        let path = root.join(relative);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut current = None;
        let mut found = false;
        for line in text.lines() {
            if let Some(name) = line.strip_prefix("name = \"") {
                let name = name.split('"').next().unwrap_or_default();
                current = names.contains(name).then(|| name.to_owned());
                found |= current.is_some();
                continue;
            }
            if let Some(raw) = line.strip_prefix("version = \"")
                && let Some(declared) = raw.split('"').next()
                && current.as_ref().is_some_and(|_| declared != version)
            {
                problems.push(format!(
                    "{relative}: local crate is {declared}, expected {version}"
                ));
                current = None;
            }
        }
        if !found {
            problems.push(format!("{relative} has no local crate entries"));
        }
    }
    if problems.is_empty() {
        Ok(version)
    } else {
        Err(Error::Versions(problems.join("; ")))
    }
}

/// Rewrites local crate versions in both lockfiles.
pub fn sync(root: &Path) -> Result<String, Error> {
    let version = workspace_version(root)?;
    let names = local_crate_names(root)?;
    for relative in ["Cargo.lock", "fuzz/Cargo.lock"] {
        let path = root.join(relative);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let mut current = None;
        let mut changed = false;
        for line in &mut lines {
            if let Some(name) = line.strip_prefix("name = \"") {
                let name = name.split('"').next().unwrap_or_default();
                current = names.contains(name).then(|| name.to_owned());
                continue;
            }
            if let Some(raw) = line.strip_prefix("version = \"")
                && let Some(declared) = raw.split('"').next()
                && current.as_ref().is_some_and(|_| declared != version)
            {
                *line = format!("version = \"{version}\"");
                changed = true;
                current = None;
            }
        }
        if changed {
            crate::util::write_bytes(&path, (lines.join("\n") + "\n").as_bytes())?;
        }
    }
    Ok(version)
}

fn workspace_version(root: &Path) -> Result<String, Error> {
    let sections = read_sections(&root.join("Cargo.toml"))?;
    sections
        .get("workspace.package")
        .and_then(|table| table.get("version"))
        .map(|raw| raw.trim_matches('"').to_owned())
        .filter(|version| !version.is_empty())
        .ok_or_else(|| Error::Versions("Cargo.toml has no [workspace.package].version".to_owned()))
}

fn local_crate_names(root: &Path) -> Result<BTreeSet<String>, Error> {
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        let manifest = entry.path().join("Cargo.toml");
        let Ok(sections) = read_sections(&manifest) else {
            continue;
        };
        if let Some(name) = sections
            .get("package")
            .and_then(|table| table.get("name"))
            .map(|raw| raw.trim_matches('"'))
        {
            names.insert(name.to_owned());
        }
    }
    if names.is_empty() {
        return Err(Error::Versions(
            "no crate packages found under crates/".to_owned(),
        ));
    }
    Ok(names)
}

fn read_sections(path: &Path) -> Result<BTreeMap<String, BTreeMap<String, String>>, Error> {
    let text = std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = None;
    for line in text.lines() {
        let stripped = line.split('#').next().unwrap_or_default().trim();
        if stripped.is_empty() {
            continue;
        }
        if let Some(name) = stripped
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            current = Some(name.to_owned());
            tables.entry(name.to_owned()).or_default();
            continue;
        }
        let Some(table) = current.as_ref() else {
            continue;
        };
        if let Some((key, value)) = stripped.split_once('=') {
            tables
                .get_mut(table)
                .expect("table was inserted")
                .insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    Ok(tables)
}

fn quoted_value(raw: &str, key: &str) -> Option<String> {
    let start = raw.find(&format!("{key} = "))? + key.len() + 3;
    let rest = &raw[start..];
    rest.strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .map(str::to_owned)
}

fn quoted(value: &str) -> String {
    format!("\"{value}\"")
}

fn python_version(value: &str) -> String {
    if let Some((base, rest)) = value.split_once('-')
        && let Some((label, number)) = rest.split_once('.')
    {
        let label = match label {
            "alpha" => "a",
            "beta" => "b",
            other => other,
        };
        return format!("{base}{label}{number}");
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::python_version;

    #[test]
    fn pep440_labels_are_stable() {
        assert_eq!(python_version("0.1.8-beta.1"), "0.1.8b1");
        assert_eq!(python_version("0.1.8-rc.2"), "0.1.8rc2");
        assert_eq!(python_version("0.1.8"), "0.1.8");
    }
}
