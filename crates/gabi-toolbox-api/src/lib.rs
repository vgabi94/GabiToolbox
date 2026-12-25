use anyhow::{Context, Result, ensure};
pub use gabi_toolbox_core::*;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;

pub struct Toolbox {
    pub store: Store,
    pub apps: Vec<App>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub id: String,
    pub name: String,
    pub supported: bool,
    pub folder: PathBuf,
    pub installed: Option<String>,
    pub latest: Option<Release>,
    pub update_available: bool,
    pub present: bool,
}
#[derive(Clone, Debug)]
pub enum Action {
    List,
    Status(String),
    Check(Option<String>),
    Install(String, bool),
    Update(String),
    Open(String),
    Uninstall(String, bool),
    UpdateLauncher,
}
impl Toolbox {
    pub fn portable() -> Result<Self> {
        Self::new(Store::portable()?)
    }
    pub fn new(store: Store) -> Result<Self> {
        let apps = store.catalog()?;
        Ok(Self { store, apps })
    }
    pub fn app(&self, id: &str) -> Result<&App> {
        self.apps
            .iter()
            .find(|a| a.id == id)
            .context("Unknown app ID")
    }
    /// An app that is still on the list, so it can be installed and updated.
    fn current(&self, id: &str) -> Result<&App> {
        let app = self.app(id)?;
        ensure!(!app.retired, "{} is no longer on the app list", app.name);
        Ok(app)
    }
    pub fn list(&self) -> Result<Vec<Status>> {
        let root = self.store.root()?;
        let reg = self.store.registry()?;
        let cache = self.store.cache()?;
        Ok(self
            .apps
            .iter()
            .map(|a| {
                let installed = reg.apps.get(&a.id).map(|p| p.version.clone());
                let latest = cache.get(&a.id).cloned();
                let folder = root.join(&a.folder);
                let update_available = installed
                    .as_deref()
                    .zip(latest.as_ref())
                    .is_some_and(|(v, r)| !a.retired && is_newer(&r.version, v));
                Status {
                    id: a.id.clone(),
                    name: a.name.clone(),
                    supported: a.target().is_some(),
                    present: folder.join(a.binary()).is_file(),
                    installed,
                    latest,
                    update_available,
                    folder,
                }
            })
            .collect())
    }
    pub fn execute(&self, action: Action, cb: &mut Progress<'_>) -> Result<Value> {
        use Action::*;
        let store = &self.store;
        Ok(match action {
            List => json!({"apps":self.list()?,"root":store.root()?,"launcher":store.launcher()?}),
            Status(id) => json!(
                self.list()?
                    .into_iter()
                    .find(|s| s.id == id)
                    .context("Unknown app ID")?
            ),
            Check(id) => {
                let all = id.is_none();
                let mut errors = vec![];
                let mut skipped = vec![];
                if all {
                    match store.sync_catalog() {
                        Ok(problems) => skipped = problems,
                        Err(e) => errors.push(format!("App list: {e:#}")),
                    }
                }
                // The list may have changed just now.
                let fresh = Self::new(store.clone())?;
                let apps = match id {
                    Some(id) => vec![fresh.current(&id)?],
                    None => fresh
                        .apps
                        .iter()
                        .filter(|a| a.target().is_some() && !a.retired)
                        .collect(),
                };
                for a in apps {
                    if let Err(e) = store.check(a) {
                        errors.push(format!("{}: {e:#}", a.name));
                    }
                }
                if all && let Err(e) = store.check_launcher() {
                    errors.push(format!("{TITLE}: {e:#}"));
                }
                ensure!(errors.is_empty(), "{}", errors.join(", "));
                json!({"apps":fresh.list()?,"launcher":store.launcher()?,"skipped":skipped})
            }
            Install(id, extra) => {
                let a = self.current(&id)?;
                ensure!(!extra || a.optional.is_some(), "No optional CLI");
                json!({"installed":id,"version":store.install(a,false,extra,cb)?})
            }
            Update(id) => {
                json!({"updated":id,"version":store.install(self.current(&id)?,true,false,cb)?})
            }
            Open(id) => {
                store.launch(self.app(&id)?)?;
                json!({"opened":id})
            }
            Uninstall(id, purge) => {
                store.uninstall(self.app(&id)?, purge)?;
                json!({"uninstalled":id,"keptData":!purge})
            }
            UpdateLauncher => {
                json!({"updated":LAUNCHER,"version":store.update_launcher(cb)?,"restartRequired":true})
            }
        })
    }
}
