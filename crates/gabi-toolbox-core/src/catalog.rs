use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    env::consts,
    path::{Component, Path},
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub repo: String,
    pub folder: String,
    pub executable: String,
    pub data: Vec<String>,
    pub targets: BTreeMap<String, String>,
    pub asset: String,
    pub prefix: Option<String>,
    pub optional: Option<Extra>,
    #[serde(skip)]
    pub artwork: &'static [u8],
}
#[derive(Debug, Deserialize)]
pub struct Extra {
    pub asset: String,
    pub file: String,
}
impl App {
    pub fn target(&self) -> Option<&str> {
        self.targets
            .get(&format!("{}-{}", consts::OS, consts::ARCH))
            .map(String::as_str)
    }
    pub fn binary(&self) -> String {
        format!("{}{}", self.executable, consts::EXE_SUFFIX)
    }
    pub fn asset_name(&self, pattern: &str, version: &str) -> Result<String> {
        Ok(pattern
            .replace("{version}", version)
            .replace("{platform}", self.target().context("Unsupported platform")?))
    }
}
pub(crate) fn safe(path: &Path) -> Result<()> {
    ensure!(!path.as_os_str().is_empty(), "Empty relative path");
    for c in path.components() {
        let Component::Normal(s) = c else {
            anyhow::bail!("Unsafe path {}", path.display())
        };
        let s = s.to_str().context("Non-UTF8 path")?;
        ensure!(
            !s.contains([':', '/', '\\']) && !s.ends_with(['.', ' ']),
            "Invalid path segment {s}"
        );
    }
    Ok(())
}
pub fn catalog() -> Result<Vec<App>> {
    let files: &[(&str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
    let mut folders = HashSet::new();
    files
        .iter()
        .map(|&(stem, json, artwork)| {
            let mut a: App = serde_json::from_str(json)
                .with_context(|| format!("Invalid catalog entry {stem}"))?;
            ensure!(
                stem == a.id && folders.insert(a.folder.to_lowercase()),
                "Duplicate folder or incorrect ID: {stem}"
            );
            for s in [&a.id, &a.folder, &a.executable, &a.repo] {
                ensure!(
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
                    "Invalid identifier: {s}"
                );
            }
            for s in a
                .data
                .iter()
                .chain(&a.prefix)
                .chain(a.optional.iter().map(|x| &x.file))
            {
                safe(Path::new(s))?
            }
            ensure!(
                !a.targets.is_empty()
                    && a.asset.contains("{version}")
                    && a.asset.contains("{platform}"),
                "Incomplete package metadata: {stem}"
            );
            a.artwork = artwork;
            Ok(a)
        })
        .collect()
}
