//! Updates the launcher's own files. Nothing here runs without a request from the user.
use crate::{
    APPS, App, FetchError, Progress, Release, Store, VERSION, download,
    install::{check_path_below, file_list, transact, unpack},
    is_newer, validate_approved,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    env::consts,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::{TempDir, tempdir_in};

pub const LAUNCHER: &str = "gabi-toolbox";
/// Records the version on disk after an update, so running copies know they are outdated.
const MARKER: &str = "launcher.json";
/// Holds the staged package and the replaced files. Windows cannot delete a running
/// program, so the old executables stay here until the next start.
const WORK: &str = "launcher-update";

#[derive(Clone, Debug, Serialize)]
pub struct Launcher {
    /// Version of the running program.
    pub version: String,
    /// Version of the files on disk.
    pub installed: String,
    pub latest: Option<Release>,
    pub update_available: bool,
    pub restart_required: bool,
}
pub(crate) fn package() -> Result<App> {
    serde_json::from_str(include_str!("../launcher.json")).context("Invalid launcher entry")
}
pub fn release_notes(version: &str) -> String {
    format!("https://github.com/vgabi94/GabiToolbox/releases/tag/v{version}")
}
impl Store {
    pub fn launcher(&self) -> Result<Launcher> {
        let installed: Option<String> = self.load(MARKER)?;
        let installed = installed.unwrap_or_else(|| VERSION.into());
        let latest = self.cache()?.remove(LAUNCHER);
        Ok(Launcher {
            version: VERSION.into(),
            update_available: latest
                .as_ref()
                .is_some_and(|r| is_newer(&r.version, &installed)),
            restart_required: installed != VERSION,
            installed,
            latest,
        })
    }
    /// A program that has just started is the version on disk, whatever the marker says.
    /// This corrects the marker after someone replaces the files by hand.
    pub(crate) fn settle_launcher(&self) {
        if let Ok(Some(v)) = self.load::<Option<String>>(MARKER)
            && v != VERSION
        {
            let _ = self.write(MARKER, &VERSION);
        }
    }
    /// Returns None while the launcher has no published release.
    pub fn check_launcher(&self) -> Result<Option<Release>> {
        let app = package()?;
        if app.target().is_none() {
            return Ok(None);
        }
        match self.check(&app) {
            Err(e) if matches!(e.downcast_ref(), Some(FetchError::NotFound)) => {
                let _guard = self.lock("cache.lock")?;
                let mut cache = self.cache()?;
                if cache.remove(LAUNCHER).is_some() {
                    self.write("releases.json", &cache)?;
                }
                Ok(None)
            }
            found => found.map(Some),
        }
    }
    pub fn update_launcher(
        &self,
        approved: Option<&Release>,
        progress: &mut Progress<'_>,
    ) -> Result<String> {
        let _guard = self.lock("operation.lock")?;
        let app = package()?;
        let release = match approved {
            Some(rel) => {
                validate_approved(&app, rel, false).map_err(|_| {
                    anyhow::anyhow!(
                        "The release metadata changed. Check for updates and try again."
                    )
                })?;
                rel.clone()
            }
            None => self
                .check_launcher()?
                .context("No launcher release is available")?,
        };
        ensure!(
            is_newer(&release.version, &self.launcher()?.installed),
            "Already up to date"
        );
        let total = release.size(false);
        progress(0, total)?;
        let work = self.state().join(WORK);
        fs::create_dir_all(&work)?;
        let temp = tempdir_in(&work)?;
        let stage = temp.path().join("package");
        fs::create_dir(&stage)?;
        let mut source = tempfile::NamedTempFile::new_in(temp.path())?;
        let out = source.as_file_mut();
        download(&app, &release, &release.package, out, 0, total, progress)?;
        unpack(source.path(), &release.package.name, &app, &stage)?;
        progress(total, total)?;
        self.activate(&app, &stage, &release.version)?;
        Ok(release.version)
    }
    /// Swap in every staged file, or put all the old ones back.
    fn activate(&self, app: &App, stage: &Path, version: &str) -> Result<()> {
        let cli = format!("{LAUNCHER}-cli{}", consts::EXE_SUFFIX);
        ensure!(stage.join(&cli).is_file(), "Release is missing {cli}");
        // Apps and settings share this folder, so a package must never reach into them.
        let mut reserved = vec![".usrdata".to_owned(), APPS.to_owned()];
        reserved.extend(self.catalog()?.into_iter().map(|a| a.folder));
        let mut files: Vec<PathBuf> = file_list(stage)?;
        for rel in &files {
            check_path_below(&self.home, rel)?;
            let top = rel.iter().next().unwrap().to_string_lossy();
            ensure!(
                !reserved.iter().any(|r| r.eq_ignore_ascii_case(&top)),
                "Release contains the reserved folder {top}"
            );
        }
        // The desktop app goes last, so an interrupted update still leaves it startable.
        let main = PathBuf::from(app.binary());
        files.sort_by_key(|rel| *rel == main);
        let backup = tempdir_in(stage.parent().unwrap().parent().unwrap())?;
        let mut moves = Vec::new();
        for rel in &files {
            let dest = self.home.join(rel);
            if dest.try_exists()? {
                moves.push((dest.clone(), backup.path().join(rel)));
            }
            moves.push((stage.join(rel), dest));
        }
        let old: TempDir = transact(moves, backup, || self.write(MARKER, &version))?;
        drop(old);
        Ok(())
    }
    /// Remove what earlier updates had to leave behind.
    pub fn clean_launcher_update(&self) {
        let work = self.state().join(WORK);
        if work.is_dir()
            && let Ok(_guard) = self.lock("operation.lock")
        {
            let _ = fs::remove_dir_all(work);
        }
    }
    pub fn restart_launcher(&self) -> Result<()> {
        Command::new(self.home.join(package()?.binary()))
            .current_dir(&self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start the new version. Close this window and open it again")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const NEW: &str = "99.0.0";
    fn release_in(store: &Store, files: &[&str]) -> Result<(TempDir, PathBuf)> {
        let work = store.state().join(WORK);
        fs::create_dir_all(&work)?;
        let temp = tempdir_in(&work)?;
        let stage = temp.path().join("package");
        for name in files {
            let path = stage.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, "new")?;
        }
        Ok((temp, stage))
    }
    #[test]
    fn launcher_update_replaces_only_its_files_and_rolls_back() -> Result<()> {
        let home = tempdir()?;
        let s = Store {
            home: home.path().into(),
        };
        let app = package()?;
        let gui = app.binary();
        let cli = format!("{LAUNCHER}-cli{}", consts::EXE_SUFFIX);
        let read = |name: &str| fs::read_to_string(s.home.join(name)).unwrap();
        fs::create_dir_all(s.home.join("MusicSpin"))?;
        fs::create_dir_all(s.state())?;
        for name in [&gui, &cli, "MusicSpin/app", ".usrdata/settings", "mine.txt"] {
            fs::write(s.home.join(name), "old")?;
        }
        assert!(!s.launcher()?.restart_required);

        for bad in [".usrdata/settings", "musicspin/app", "App/x"] {
            let (_temp, stage) = release_in(&s, &[&gui, &cli, bad])?;
            assert!(s.activate(&app, &stage, NEW).is_err(), "{bad}");
        }
        let (_temp, stage) = release_in(&s, &[&gui])?;
        assert!(s.activate(&app, &stage, NEW).is_err());

        // A folder in place of the marker makes the very last step fail.
        let marker = s.state().join(MARKER);
        fs::create_dir(&marker)?;
        let (_temp, stage) = release_in(&s, &[&gui, &cli, "assets/added"])?;
        assert!(s.activate(&app, &stage, NEW).is_err());
        assert_eq!((read(&gui), read(&cli)), ("old".into(), "old".into()));
        assert!(!s.home.join("assets/added").exists());
        fs::remove_dir(&marker)?;

        let (_temp, stage) = release_in(&s, &[&gui, &cli, "assets/added"])?;
        s.activate(&app, &stage, NEW)?;
        for name in [&gui, &cli, "assets/added"] {
            assert_eq!(read(name), "new");
        }
        for name in ["MusicSpin/app", ".usrdata/settings", "mine.txt"] {
            assert_eq!(read(name), "old");
        }
        let state = s.launcher()?;
        assert!(state.restart_required && !state.update_available);
        assert_eq!(state.installed, NEW);
        s.settle_launcher();
        assert!(!s.launcher()?.restart_required);
        s.clean_launcher_update();
        assert!(!s.state().join(WORK).exists());
        Ok(())
    }
}
