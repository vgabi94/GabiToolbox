use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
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
    /// Command-line program in the package. Asked for the version where the app itself shows none.
    pub cli: Option<String>,
    pub data: Vec<String>,
    pub targets: BTreeMap<String, String>,
    pub asset: String,
    pub prefix: Option<String>,
    pub optional: Option<Extra>,
    #[serde(skip)]
    pub artwork: Vec<u8>,
    /// Taken off the list, but still installed here.
    #[serde(skip)]
    pub retired: bool,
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
/// Check one entry on its own. Entries can come from the network, so trust nothing in them.
pub(crate) fn parse(stem: &str, json: &[u8], artwork: Vec<u8>) -> Result<App> {
    let mut a: App = serde_json::from_slice(json)?;
    ensure!(stem == a.id, "The id must match the file name");
    for s in [&a.id, &a.folder, &a.executable, &a.repo]
        .into_iter()
        .chain(&a.cli)
    {
        ensure!(
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
            "Invalid identifier: {s}"
        );
    }
    ensure!(a.id != crate::LAUNCHER, "Reserved id");
    for s in a
        .data
        .iter()
        .chain(&a.prefix)
        .chain(a.optional.iter().map(|x| &x.file))
    {
        safe(Path::new(s))?
    }
    ensure!(
        !a.targets.is_empty() && a.asset.contains("{version}") && a.asset.contains("{platform}"),
        "Incomplete package metadata"
    );
    let size = |at| u32::from_be_bytes(artwork[at..at + 4].try_into().unwrap());
    ensure!(
        artwork.len() > 24
            && artwork.starts_with(b"\x89PNG\r\n\x1a\n")
            && (1..=2048).contains(&size(16))
            && (1..=2048).contains(&size(20)),
        "The picture must be a PNG of 592 x 256 pixels"
    );
    a.artwork = artwork;
    Ok(a)
}
/// An app together with the file it was read from.
pub(crate) struct Entry {
    pub app: App,
    pub json: Vec<u8>,
}
/// The list this launcher was built with, for the first start and for use offline.
pub(crate) fn bundled() -> Result<Vec<Entry>> {
    let files: &[(&str, &[u8], &[u8])] = include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
    files
        .iter()
        .map(|&(stem, json, artwork)| {
            let app = parse(stem, json, artwork.to_vec())
                .with_context(|| format!("Invalid catalog entry {stem}"))?;
            let json = json.to_vec();
            Ok(Entry { app, json })
        })
        .collect()
}
