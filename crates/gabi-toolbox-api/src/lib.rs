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
}
impl Toolbox {
    pub fn portable() -> Result<Self> {
        Self::new(Store::portable()?)
    }
    pub fn new(store: Store) -> Result<Self> {
        Ok(Self {
            store,
            apps: catalog()?,
        })
    }
    pub fn app(&self, id: &str) -> Result<&App> {
        self.apps
            .iter()
            .find(|a| a.id == id)
            .context("Unknown app ID")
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
                    .is_some_and(|(v, r)| is_newer(&r.version, v));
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
            List => json!({"apps":self.list()?,"root":store.root()?}),
            Status(id) => json!(
                self.list()?
                    .into_iter()
                    .find(|s| s.id == id)
                    .context("Unknown app ID")?
            ),
            Check(id) => {
                let apps = match id {
                    Some(id) => vec![self.app(&id)?],
                    None => self.apps.iter().filter(|a| a.target().is_some()).collect(),
                };
                let mut errors = vec![];
                for a in apps {
                    if let Err(e) = store.check(a) {
                        errors.push(format!("{}: {e:#}", a.name));
                    }
                }
                ensure!(errors.is_empty(), "{}", errors.join(", "));
                json!({"apps":self.list()?})
            }
            Install(id, extra) => {
                let a = self.app(&id)?;
                ensure!(!extra || a.optional.is_some(), "No optional CLI");
                json!({"installed":id,"version":store.install(a,false,extra,cb)?})
            }
            Update(id) => {
                json!({"updated":id,"version":store.install(self.app(&id)?,true,false,cb)?})
            }
            Open(id) => {
                store.launch(self.app(&id)?)?;
                json!({"opened":id})
            }
            Uninstall(id, purge) => {
                store.uninstall(self.app(&id)?, purge)?;
                json!({"uninstalled":id,"keptData":!purge})
            }
        })
    }
}
