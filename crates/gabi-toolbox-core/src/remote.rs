//! Keeps the app list in step with the catalog folder of the launcher's GitHub repository.
use crate::{
    App, Store,
    catalog::{Entry, bundled, parse},
    launcher::package,
    release::{get, host},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
use tempfile::tempdir_in;

/// Holds the downloaded list. Apps that left it but are installed are in RETIRED below it.
const LIST: &str = "catalog";
const RETIRED: &str = "retired";
const LARGEST: u64 = 2_000_000;

#[derive(Deserialize)]
struct Listed {
    name: String,
    sha: String,
    size: u64,
}
/// Git's own name for a file with this content.
fn blob(data: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", data.len()));
    h.update(data);
    format!("{:x}", h.finalize())
}
/// Read what can be read. A damaged entry must not take the others with it.
fn read(dir: &Path, retired: bool) -> Vec<Entry> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|s| s == "json"))
        .collect();
    paths.sort_by_key(|p| p.file_stem().map(|s| s.to_owned()));
    let load = |path: PathBuf| -> Option<Entry> {
        let json = fs::read(&path).ok()?;
        let art = fs::read(path.with_extension("png")).ok()?;
        let mut app = parse(path.file_stem()?.to_str()?, &json, art).ok()?;
        app.retired = retired;
        Some(Entry { app, json })
    };
    paths.into_iter().filter_map(load).collect()
}
fn save(dir: &Path, entries: &[Entry]) -> Result<()> {
    fs::create_dir_all(dir)?;
    for e in entries {
        fs::write(dir.join(format!("{}.json", e.app.id)), &e.json)?;
        fs::write(dir.join(format!("{}.png", e.app.id)), &e.app.artwork)?;
    }
    Ok(())
}
impl Store {
    /// The downloaded list, or the built-in one, plus installed apps that left the list.
    pub fn catalog(&self) -> Result<Vec<App>> {
        Ok(self.entries()?.into_iter().map(|e| e.app).collect())
    }
    fn entries(&self) -> Result<Vec<Entry>> {
        let dir = self.state().join(LIST);
        let mut list = read(&dir, false);
        if list.is_empty() {
            list = bundled()?;
        }
        let registry = self.registry()?;
        for old in read(&dir.join(RETIRED), true) {
            let known = list.iter().any(|e| e.app.id == old.app.id);
            if !known && registry.apps.contains_key(&old.app.id) {
                list.push(old);
            }
        }
        Ok(list)
    }
    /// Changes when a new list has been stored.
    pub fn catalog_stamp(&self) -> Option<SystemTime> {
        fs::metadata(self.state().join(LIST)).ok()?.modified().ok()
    }
    /// Fetch the list. Returns the entries that could not be used, with the reason.
    pub fn sync_catalog(&self) -> Result<Vec<String>> {
        let repo = package()?.repo;
        let url = format!(
            "{}/repos/vgabi94/{repo}/contents/catalog",
            host("api.github.com")
        );
        let listed: Vec<Listed> = match get(&url, 25) {
            // Nothing is published yet.
            Err(e) if matches!(e.downcast_ref(), Some(ureq::Error::StatusCode(404))) => {
                return Ok(vec![]);
            }
            body => serde_json::from_slice(&body?.read_to_vec()?)?,
        };
        self.apply_catalog(listed, |name| {
            let url = format!(
                "{}/vgabi94/{repo}/HEAD/catalog/{name}",
                host("raw.githubusercontent.com")
            );
            Ok(get(&url, 60)?.read_to_vec()?)
        })
    }
    fn apply_catalog(
        &self,
        listed: Vec<Listed>,
        fetch: impl Fn(&str) -> Result<Vec<u8>>,
    ) -> Result<Vec<String>> {
        let _guard = self.lock("catalog.lock")?;
        let registry = self.registry()?;
        let mut current: BTreeMap<String, Entry> = BTreeMap::new();
        for e in self.entries()? {
            current.insert(e.app.id.clone(), e);
        }
        let mut names: BTreeMap<String, [Option<Listed>; 2]> = BTreeMap::new();
        for file in listed {
            let Some((stem, kind)) = file.name.rsplit_once('.') else {
                continue;
            };
            let at = match kind {
                "json" => 0,
                "png" => 1,
                _ => continue,
            };
            let stem = stem.to_owned();
            names.entry(stem).or_default()[at] = Some(file);
        }
        ensure!(!names.is_empty(), "The online app list is empty");

        let mut retired: Vec<Entry> = vec![];
        for id in registry.apps.keys().filter(|id| !names.contains_key(*id)) {
            retired.extend(current.remove(id));
        }
        // Two apps must never share a folder.
        let mut folders: HashSet<String> = retired
            .iter()
            .map(|e| e.app.folder.to_lowercase())
            .collect();
        let mut problems = vec![];
        let mut next: Vec<Entry> = vec![];
        for (stem, [json, art]) in names {
            let old = current.remove(&stem);
            let load = |file: Option<Listed>, have: Option<&Vec<u8>>| -> Result<Vec<u8>> {
                let file = file.context("It needs both a JSON and a PNG file")?;
                if let Some(data) = have
                    && blob(data) == file.sha
                {
                    return Ok(data.clone());
                }
                ensure!(file.size <= LARGEST, "{} is too large", file.name);
                let data = fetch(&file.name)?;
                ensure!(
                    blob(&data) == file.sha,
                    "{} is still being published. Check again later",
                    file.name
                );
                Ok(data)
            };
            let new = || -> Result<Entry> {
                let json = load(json, old.as_ref().map(|e| &e.json))?;
                let art = load(art, old.as_ref().map(|e| &e.app.artwork))?;
                let app = parse(&stem, &json, art)?;
                ensure!(
                    !folders.contains(&app.folder.to_lowercase()),
                    "Another app uses the folder {}",
                    app.folder
                );
                if registry.apps.contains_key(&stem) {
                    ensure!(
                        old.as_ref().is_some_and(|e| e.app.folder == app.folder),
                        "The folder of an installed app cannot change"
                    );
                }
                Ok(Entry { app, json })
            };
            let entry = match new() {
                Ok(entry) => Some(entry),
                // No connection says nothing about the entry itself.
                Err(e) if e.downcast_ref::<ureq::Error>().is_some() => return Err(e),
                Err(e) => {
                    problems.push(format!("{stem}: {e:#}"));
                    old.filter(|e| !folders.contains(&e.app.folder.to_lowercase()))
                }
            };
            if let Some(e) = entry {
                folders.insert(e.app.folder.to_lowercase());
                next.push(e);
            }
        }
        ensure!(
            !next.is_empty(),
            "The online app list has no usable entry. {}",
            problems.join(", ")
        );
        self.store_catalog(&next, &retired)?;
        Ok(problems)
    }
    /// Swap the whole folder, so readers never see half of a new list.
    fn store_catalog(&self, next: &[Entry], retired: &[Entry]) -> Result<()> {
        let dir = self.state().join(LIST);
        let same = |old: Vec<Entry>, new: &[Entry]| {
            old.len() == new.len()
                && old
                    .iter()
                    .zip(new)
                    .all(|(a, b)| a.json == b.json && a.app.artwork == b.app.artwork)
        };
        if same(read(&dir, false), next) && same(read(&dir.join(RETIRED), true), retired) {
            return Ok(());
        }
        let temp = tempdir_in(self.state())?;
        let new = temp.path().join("new");
        save(&new, next)?;
        save(&new.join(RETIRED), retired)?;
        let old = temp.path().join("old");
        let had = dir.is_dir();
        if had {
            fs::rename(&dir, &old)?;
        }
        if let Err(e) = fs::rename(&new, &dir) {
            if had {
                fs::rename(&old, &dir)?;
            }
            return Err(e.into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
