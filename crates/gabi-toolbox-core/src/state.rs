use crate::{
    App,
    install::{MANAGED_MARKER, has_marker},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

/// Folder for installed apps beside the launcher, unless the user picks another one.
pub const APPS: &str = "app";

#[derive(Debug, Clone)]
pub struct Store {
    pub home: PathBuf,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub schema_version: u8,
    pub root: Option<PathBuf>,
    pub configured: bool,
    pub check_on_startup: bool,
    pub theme: Theme,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            root: None,
            configured: false,
            check_on_startup: true,
            theme: Theme::System,
        }
    }
}
pub const TOOLS: [&str; 7] = [
    "list_apps",
    "app_status",
    "check_updates",
    "install",
    "update",
    "open",
    "uninstall",
];
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    pub schema_version: u8,
    pub enabled: bool,
    pub allowed_tools: Vec<String>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            schema_version: 1,
            enabled: true,
            allowed_tools: TOOLS[..3].iter().map(|s| s.to_string()).collect(),
        }
    }
}
impl Policy {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.schema_version == 1
                && self
                    .allowed_tools
                    .iter()
                    .all(|s| TOOLS.contains(&s.as_str())),
            "Unsupported MCP configuration"
        );
        Ok(())
    }
    pub fn allows(&self, tool: &str) -> bool {
        self.enabled && self.allowed_tools.iter().any(|s| s == tool)
    }
}
/// Fallback receipt for an installed app. `files` is kept empty for backward compatibility
/// with older running launcher/MCP instances that expect the field to exist.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Installed {
    pub version: String,
    #[serde(default)]
    pub files: BTreeMap<PathBuf, String>,
    #[serde(default)]
    pub extra: bool,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    pub schema_version: u8,
    pub apps: BTreeMap<String, Installed>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            schema_version: 1,
            apps: BTreeMap::new(),
        }
    }
}
impl Store {
    pub fn portable() -> Result<Self> {
        let store = Self {
            home: std::env::current_exe()?
                .parent()
                .context("Missing executable directory")?
                .into(),
        };
        store.settle_launcher();
        // Recover interrupted transactions BEFORE migrating legacy folders so the journal
        // always runs against the original layout.
        let _ = store.recover_txn();
        let _ = store.adopt_old_layout();
        Ok(store)
    }
    pub fn state(&self) -> PathBuf {
        self.home.join(".usrdata")
    }
    pub fn lock(&self, name: &str) -> Result<File> {
        fs::create_dir_all(self.state())
            .context("Cannot write launcher state beside executable")?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.state().join(name))?;
        file.try_lock()
            .context("Another Toolbox operation is in progress")?;
        Ok(file)
    }
    pub(crate) fn load<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        let p = self.state().join(name);
        match fs::read(&p) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).with_context(|| format!("Invalid {}", p.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub(crate) fn write<T: Serialize>(&self, name: &str, t: &T) -> Result<()> {
        fs::create_dir_all(self.state())?;
        let mut tmp = NamedTempFile::new_in(self.state())?;
        serde_json::to_writer_pretty(&mut tmp, t)?;
        tmp.as_file().sync_all()?;
        tmp.persist(self.state().join(name))?;
        Ok(())
    }
    pub fn settings(&self) -> Result<Settings> {
        let s: Settings = self.load("settings.json")?;
        ensure!(
            s.schema_version == 1 && s.root.as_ref().is_none_or(|r| r.is_absolute()),
            "Invalid settings"
        );
        Ok(s)
    }
    pub fn root(&self) -> Result<PathBuf> {
        match self.settings()?.root {
            Some(root) => Ok(root),
            None => self.default_root(),
        }
    }
    /// Canonical check matching `installed_version_in`: true when the app is managed or its
    /// executable version is detectable on disk.
    pub fn is_app_installed_in(&self, root: &Path, app: &App) -> bool {
        let receipt = self
            .registry()
            .ok()
            .and_then(|mut r| r.apps.remove(&app.id));
        self.installed_version_in(root, app, receipt.as_ref())
            .is_some()
    }
    /// Non-recursive check used while loading the catalog to see whether an app is on disk.
    pub(crate) fn is_installed_on_disk(&self, app: &App) -> bool {
        if let Ok(settings) = self.settings()
            && let Some(root) = settings.root
        {
            return self.is_app_installed_in(&root, app);
        }
        self.is_app_installed_in(&self.home.join(APPS), app)
            || self.is_app_installed_in(&self.home, app)
    }
    /// Early versions kept apps directly beside the launcher. Such a copy stays in use
    /// until `adopt_old_layout` has moved it.
    pub fn default_root(&self) -> Result<PathBuf> {
        let old = self.old_layout()?.iter().any(|(_, installed)| *installed);
        Ok(if old {
            self.home.clone()
        } else {
            self.home.join(APPS)
        })
    }
    /// Folders left from the old layout, and whether their app is installed.
    fn old_layout(&self) -> Result<Vec<(String, bool)>> {
        let mut found = vec![];
        let registry = self.registry()?;
        for app in self.catalog()? {
            let dir = self.home.join(&app.folder);
            if !dir.is_dir() || self.home.join(APPS).join(&app.folder).exists() {
                continue;
            }
            let installed = registry.apps.contains_key(&app.id)
                && (dir.join(app.binary()).is_file() || has_marker(&dir, &app.id));
            // Settings kept after an uninstall move as well, but nobody else's folder does.
            let mut ours = true;
            for entry in fs::read_dir(&dir)? {
                let name = entry?.file_name();
                ours &= app.data.iter().any(|d| name == d.as_str()) || name == MANAGED_MARKER;
            }
            if installed || ours {
                found.push((app.folder, installed));
            }
        }
        Ok(found)
    }
    /// Move apps from beside the launcher into its app folder: all of them, or none when
    /// one is in use. The next start tries again.
    pub(crate) fn adopt_old_layout(&self) -> Result<()> {
        if self.settings()?.root.is_some()
            || self.has_pending_txns()
            || self.old_layout()?.is_empty()
        {
            return Ok(());
        }
        let _guard = self.lock("operation.lock")?;
        let apps = self.home.join(APPS);
        let mut moves = vec![];
        for (folder, _) in self.old_layout()? {
            crate::install::check_path_below(&self.home, Path::new(&folder))?;
            moves.push((self.home.join(&folder), apps.join(&folder)));
        }
        let unused = tempfile::tempdir_in(self.state())?;
        crate::install::transact(moves, unused, || Ok(()))?;
        Ok(())
    }
    pub fn registry(&self) -> Result<Registry> {
        let r: Registry = self.load("installed.json")?;
        ensure!(r.schema_version == 1, "Unknown installation schema");
        Ok(r)
    }
    pub fn policy(&self) -> Result<Policy> {
        let p: Policy = self.load("mcp.json")?;
        p.validate()?;
        Ok(p)
    }
    pub fn edit_policy(&self, edit: impl FnOnce(&mut Policy)) -> Result<Policy> {
        let _guard = self.lock("policy.lock")?;
        let mut p = self.policy()?;
        edit(&mut p);
        p.validate()?;
        self.write("mcp.json", &p)?;
        Ok(p)
    }
    pub fn preferences(&self, theme: Theme, check: bool) -> Result<()> {
        let _guard = self.lock("operation.lock")?;
        let mut s = self.settings()?;
        s.theme = theme;
        s.check_on_startup = check;
        self.write("settings.json", &s)
    }
    pub fn configure(&self, root: Option<&Path>) -> Result<PathBuf> {
        let _guard = self.lock("operation.lock")?;
        let mut s = self.settings()?;
        self.recover_txn_locked(None)?;
        ensure!(
            !self.has_pending_txns(),
            "Finish pending recovery before changing the apps folder."
        );
        let root = root.map(std::path::absolute).transpose()?;
        let default = self.default_root()?;
        let path = root.as_deref().unwrap_or(&default);
        let current = s.root.as_deref().unwrap_or(&default);
        let any_installed = self
            .catalog()?
            .iter()
            .any(|a| self.is_app_installed_in(current, a));
        ensure!(
            !any_installed || path == current,
            "Uninstall managed apps before changing the folder. Kept data stays in the old location."
        );
        fs::create_dir_all(path)?;
        NamedTempFile::new_in(path).context("Folder is not writable")?;
        s.configured = true;
        s.root = root;
        self.write("settings.json", &s)?;
        self.root()
    }
}
