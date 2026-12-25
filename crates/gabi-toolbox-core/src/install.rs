use crate::{
    App, Installed, Progress, Release, Store, download, is_newer, safe, validate_approved, version,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    process::Command,
    time::Duration,
};
use tempfile::{TempDir, tempdir_in};
use walkdir::WalkDir;

pub(crate) const TXNS_DIR: &str = "txns";
const LEGACY_TXN: &str = "txn.json";
pub(crate) const MANAGED_MARKER: &str = ".toolbox-managed";
const STAGE_PREFIX: &str = ".toolbox-stage-";
const OLD_PREFIX: &str = ".toolbox-old-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    /// Before the swap commits. Crash recovery rolls back cleanly.
    Preparing,
    /// Swap committed (or purge/no-data uninstall moved `dest` aside). Only registry sync + cleanup remain.
    Committed,
    /// Rollback started; never treat this transaction as committed.
    RollingBack,
}

/// Durable per-app journal for a whole-folder install, update, or uninstall.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Txn {
    id: String,
    /// Relative to `store.home` when inside `store.home`, or absolute for a custom root.
    root: PathBuf,
    folder: String,
    binary: String,
    data: Vec<String>,
    target_version: Option<String>,
    extra: bool,
    keep_data: bool,
    phase: Phase,
}

#[derive(Debug)]
struct MoveError {
    cause: anyhow::Error,
    rollback_failed: bool,
}

fn read_marker(dir: &Path) -> Option<(String, Option<String>)> {
    check_path_below(dir, Path::new(MANAGED_MARKER)).ok()?;
    let text = fs::read_to_string(dir.join(MANAGED_MARKER)).ok()?;
    let mut lines = text.lines();
    let id = lines.next()?.trim().to_owned();
    let ver = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some((id, ver))
}

/// Returns true if `dir` carries the launcher's ownership marker for `id`.
pub(crate) fn has_marker(dir: &Path, id: &str) -> bool {
    read_marker(dir).is_some_and(|(found, _)| found == id)
}

/// Returns the version recorded in `.toolbox-managed` when the marker matches `id`.
fn marker_version(dir: &Path, id: &str) -> Option<String> {
    let (found, ver) = read_marker(dir)?;
    (found == id).then_some(ver).flatten()
}

pub(crate) fn unpack(source: &Path, name: &str, a: &App, dir: &Path) -> Result<()> {
    let mut available = 2_000_000_000u64;
    let mut extract = |path: &Path, from: &mut dyn Read, exec: bool| -> Result<()> {
        let path = path.strip_prefix(".").unwrap_or(path);
        safe(path)?;
        let rel = if let Some(prefix) = &a.prefix {
            path.strip_prefix(prefix)?
        } else {
            path
        };
        safe(rel)?;
        let dest = dir.join(rel);
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut out = File::create_new(&dest)?;
        let len = io::copy(&mut from.take(available + 1), &mut out)?;
        ensure!(len <= available, "Archive exceeds extraction limit");
        available -= len;
        #[cfg(unix)]
        if exec {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        #[cfg(not(unix))]
        let _ = exec;
        out.sync_all()?;
        Ok(())
    };
    let file = File::open(source)?;
    if name.ends_with(".zip") {
        let mut z = zip::ZipArchive::new(file)?;
        ensure!(z.len() < 30000, "Too many files");
        for i in 0..z.len() {
            let mut e = z.by_index(i)?;
            if e.is_dir() {
                continue;
            }
            ensure!(!e.is_symlink(), "Unexpected symlink");
            let rel = e.enclosed_name().context("Unsafe archive entry")?;
            extract(&rel, &mut e, false)?;
        }
    } else if name.ends_with(".tar.gz") {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for (idx, item) in archive.entries()?.enumerate() {
            let mut e = item?;
            let kind = e.header().entry_type();
            if kind.is_dir() {
                continue;
            }
            ensure!(kind.is_file() && idx < 30000, "Unsupported archive entry");
            let path = e.path()?.into_owned();
            let exec = e.header().mode()? & 0o111 != 0;
            extract(&path, &mut e, exec)?;
        }
    } else if name.ends_with(".exe") {
        let mut src = file;
        let dest = dir.join(a.binary());
        let mut out = File::create_new(&dest)?;
        io::copy(&mut src, &mut out)?;
        out.sync_all()?;
    } else {
        bail!("Unknown package type")
    }
    ensure!(
        dir.join(a.binary()).is_file(),
        "Release is missing {}",
        a.binary()
    );
    Ok(())
}

pub(crate) fn file_list(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(dir).min_depth(1) {
        let entry = entry?;
        if entry.file_type().is_file() {
            files.push(entry.path().strip_prefix(dir)?.to_owned());
        }
    }
    files.sort();
    Ok(files)
}

fn ensure_not_link(path: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        !meta.is_symlink(),
        "Refusing to follow a link at {}",
        path.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "Refusing reparse point {}",
            path.display()
        );
    }
    Ok(())
}

/// Refuse redirections through symlinks or Windows junctions for every component of `rel`
/// inside `dir`, without rejecting a user-chosen symlinked root `dir` itself.
pub(crate) fn check_path_below(dir: &Path, rel: &Path) -> Result<()> {
    safe(rel)?;
    let mut dest = dir.to_path_buf();
    for part in rel.iter() {
        dest.push(part);
        ensure_not_link(&dest)?;
    }
    Ok(())
}

/// Rename files in order, then commit. Any failure renames them back in reverse order.
/// The backup folder is kept only when that fails too.
pub(crate) fn transact(
    moves: Vec<(PathBuf, PathBuf)>,
    backup: TempDir,
    commit: impl FnOnce() -> Result<()>,
) -> Result<TempDir> {
    let mut done = 0;
    let apply = || -> Result<()> {
        for (src, dst) in &moves {
            fs::create_dir_all(dst.parent().unwrap())?;
            fs::rename(src, dst).with_context(|| {
                format!("Cannot move {}. Close the app and retry.", src.display())
            })?;
            done += 1;
        }
        commit()
    };
    if let Err(e) = apply() {
        let mut failures = false;
        for (src, dst) in moves[..done].iter().rev() {
            failures |= fs::rename(dst, src).is_err()
        }
        if failures {
            let saved = backup.keep();
            bail!("{e:#}. Recovery files: {}", saved.display())
        }
        return Err(e);
    }
    Ok(backup)
}

fn norm_parts(p: &Path) -> Vec<String> {
    p.components()
        .filter_map(|c| match c {
            Component::Normal(s) => {
                let s = s.to_string_lossy();
                #[cfg(windows)]
                let s = s.to_ascii_lowercase();
                #[cfg(not(windows))]
                let s = s.into_owned();
                Some(s)
            }
            _ => None,
        })
        .collect()
}

fn path_eq(a: &Path, b: &Path) -> bool {
    norm_parts(a) == norm_parts(b)
}

fn path_starts_with(path: &Path, prefix: &Path) -> bool {
    let (p, pre) = (norm_parts(path), norm_parts(prefix));
    p.len() >= pre.len() && p[..pre.len()] == pre[..]
}

/// Confirm that an existing destination folder only contains declared user data entries.
fn ensure_only_data(dest: &Path, data: &[String]) -> Result<()> {
    let allowed: Vec<PathBuf> = data.iter().map(PathBuf::from).collect();
    fn visit(root: &Path, rel: &Path, allowed: &[PathBuf]) -> Result<()> {
        for entry in fs::read_dir(root.join(rel))? {
            let entry = entry?;
            let child_rel = rel.join(entry.file_name());
            check_path_below(root, &child_rel)?;
            if allowed.iter().any(|d| path_eq(&child_rel, d)) {
                continue;
            }
            if entry.file_type()?.is_dir()
                && allowed.iter().any(|d| path_starts_with(d, &child_rel))
            {
                visit(root, &child_rel, allowed)?;
                continue;
            }
            bail!(
                "{} already exists and is not saved app data. Move or remove it and retry.",
                root.join(&child_rel).display()
            );
        }
        Ok(())
    }
    ensure_not_link(dest)?;
    visit(dest, Path::new(""), &allowed)
}

/// Retries a directory rename briefly on Windows PermissionDenied (e.g. transient AV scan).
fn rename_retry(from: &Path, to: &Path) -> io::Result<()> {
    for attempt in 0..4 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && attempt < 3 => {
                std::thread::sleep(Duration::from_millis(50 * (attempt + 1)));
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

fn remove_path(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.is_dir() && !meta.is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn any_data_exists(dir: &Path, data: &[String]) -> Result<bool> {
    for rel in data {
        if dir.join(rel).try_exists()? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Move declared `data` entries from `from` to `to`. Any failure after moving one or more
/// entries attempts to roll back all moved entries and reports whether rollback succeeded.
fn move_data(
    from: &Path,
    to: &Path,
    data: &[String],
) -> std::result::Result<Vec<String>, MoveError> {
    let mut moved: Vec<String> = Vec::new();
    let step = |rel: &str| -> Result<bool> {
        check_path_below(from, Path::new(rel))?;
        check_path_below(to, Path::new(rel))?;
        let src = from.join(rel);
        if !src.try_exists()? {
            return Ok(false);
        }
        let dst = to.join(rel);
        if dst.try_exists()? {
            remove_path(&dst)?;
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        rename_retry(&src, &dst)?;
        Ok(true)
    };
    for rel in data {
        match step(rel) {
            Ok(true) => moved.push(rel.clone()),
            Ok(false) => (),
            Err(cause) => {
                let mut rollback_failed = false;
                for done in moved.iter().rev() {
                    let back_src = to.join(done);
                    let back_dst = from.join(done);
                    let ok = back_dst
                        .parent()
                        .map_or(Ok(()), fs::create_dir_all)
                        .and_then(|()| rename_retry(&back_src, &back_dst))
                        .is_ok();
                    if !ok {
                        rollback_failed = true;
                    }
                }
                return Err(MoveError {
                    cause,
                    rollback_failed,
                });
            }
        }
    }
    Ok(moved)
}

/// Move any `data` entries present in `stage` (and not already in `old`) back into `old`.
fn return_data(stage: &Path, old: &Path, data: &[String]) -> Result<()> {
    for rel in data {
        check_path_below(stage, Path::new(rel))?;
        check_path_below(old, Path::new(rel))?;
        let in_stage = stage.join(rel);
        let in_old = old.join(rel);
        if in_stage.try_exists()? && !in_old.try_exists()? {
            if let Some(parent) = in_old.parent() {
                fs::create_dir_all(parent)?;
            }
            rename_retry(&in_stage, &in_old)?;
        }
    }
    Ok(())
}

impl Store {
    fn encode_txn_root(&self, root: &Path) -> PathBuf {
        root.strip_prefix(&self.home)
            .map(Path::to_path_buf)
            .unwrap_or_else(|_| root.to_path_buf())
    }

    fn resolve_txn_root(&self, root: &Path) -> PathBuf {
        if root.is_absolute() {
            root.to_path_buf()
        } else {
            self.home.join(root)
        }
    }

    fn txn_rel(id: &str) -> String {
        format!("{TXNS_DIR}/{id}.json")
    }

    fn write_txn(&self, txn: &Txn) -> Result<()> {
        let dir = self.state().join(TXNS_DIR);
        fs::create_dir_all(&dir)?;
        self.write(&Self::txn_rel(&txn.id), txn)
    }

    fn write_txn_at(&self, path: &Path, txn: &Txn) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer_pretty(&mut tmp, txn)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }

    fn clear_txn_file(path: &Path) {
        let _ = fs::remove_file(path);
    }

    fn pending_txn_paths(&self) -> Vec<PathBuf> {
        let mut list = Vec::new();
        let legacy = self.state().join(LEGACY_TXN);
        if legacy.exists() {
            list.push(legacy);
        }
        if let Ok(entries) = fs::read_dir(self.state().join(TXNS_DIR)) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().is_some_and(|e| e == "json") {
                    list.push(p);
                }
            }
        }
        list.sort();
        list
    }

    pub(crate) fn has_pending_txns(&self) -> bool {
        !self.pending_txn_paths().is_empty()
    }

    fn sync_registry_entry(&self, id: &str, version: Option<&str>, extra: bool) -> Result<()> {
        let mut reg = self.registry()?;
        match version {
            Some(v) => {
                reg.apps.insert(
                    id.to_owned(),
                    Installed {
                        version: v.to_owned(),
                        extra,
                        files: BTreeMap::new(),
                    },
                );
            }
            None => {
                reg.apps.remove(id);
            }
        }
        self.write("installed.json", &reg)
    }

    /// Recover all folder swaps interrupted by a crash or power loss.
    pub fn recover_txn(&self) -> Result<()> {
        if !self.has_pending_txns() {
            return Ok(());
        }
        let _guard = self.lock("operation.lock")?;
        self.recover_txn_locked(None)
    }

    pub(crate) fn recover_txn_locked(&self, for_folder: Option<&str>) -> Result<()> {
        let mut first_err: Option<anyhow::Error> = None;
        for txn_path in self.pending_txn_paths() {
            if let Err(err) = self.recover_one(&txn_path, for_folder) {
                let matches_target = for_folder.is_some_and(|folder| {
                    fs::read(&txn_path)
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Txn>(&b).ok())
                        .is_some_and(|t| t.folder == folder)
                });
                if for_folder.is_none() || matches_target {
                    first_err.get_or_insert(err);
                }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn recover_one(&self, txn_path: &Path, for_folder: Option<&str>) -> Result<()> {
        let bytes = match fs::read(txn_path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut txn: Txn = serde_json::from_slice(&bytes).context("Invalid transaction journal")?;
        safe(Path::new(&txn.folder))?;
        safe(Path::new(&txn.binary))?;
        for rel in &txn.data {
            safe(Path::new(rel))?;
        }
        let root = self.resolve_txn_root(&txn.root);
        let old_name = format!("{OLD_PREFIX}{}", txn.folder);
        let stage_name = format!("{STAGE_PREFIX}{}", txn.folder);
        check_path_below(&root, Path::new(&txn.folder))?;
        check_path_below(&root, Path::new(&old_name))?;
        check_path_below(&root, Path::new(&stage_name))?;
        let dest = root.join(&txn.folder);
        let old = root.join(&old_name);
        let stage = root.join(&stage_name);
        let (has_dest, has_old, has_stage) =
            (dest.try_exists()?, old.try_exists()?, stage.try_exists()?);

        let finish_committed = |txn: &Txn| -> Result<()> {
            if has_old && txn.keep_data && any_data_exists(&old, &txn.data)? {
                bail!(
                    "Backup folder {} still contains saved app data. Inspect {} and {} before retrying so no data is lost.",
                    old.display(),
                    dest.display(),
                    old.display()
                );
            }
            self.sync_registry_entry(&txn.id, txn.target_version.as_deref(), txn.extra)?;
            let old_res = remove_path(&old);
            let stage_res = remove_path(&stage);
            version::invalidate(&dest);
            if old_res.is_ok() && stage_res.is_ok() {
                Self::clear_txn_file(txn_path);
                return Ok(());
            }
            if for_folder == Some(txn.folder.as_str()) {
                let err = old_res.err().or_else(|| stage_res.err()).unwrap();
                return Err(err).with_context(|| {
                    format!(
                        "Could not remove backup folder {} from an earlier operation. Close the app and retry.",
                        old.display()
                    )
                });
            }
            Ok(())
        };

        match txn.phase {
            Phase::Committed => finish_committed(&txn),
            Phase::RollingBack => {
                if !has_dest && has_old {
                    if has_stage {
                        return_data(&stage, &old, &txn.data)?;
                    }
                    rename_retry(&old, &dest)?;
                    remove_path(&stage)?;
                    version::invalidate(&dest);
                    Self::clear_txn_file(txn_path);
                    Ok(())
                } else if has_dest && !has_old {
                    if has_stage && any_data_exists(&stage, &txn.data)? {
                        bail!(
                            "Interrupted rollback left saved data in {}. Resolve it before retrying.",
                            stage.display()
                        );
                    }
                    remove_path(&stage)?;
                    version::invalidate(&dest);
                    Self::clear_txn_file(txn_path);
                    Ok(())
                } else if has_dest && has_old {
                    bail!(
                        "Interrupted update left both {} and {}. Inspect them before retrying so no data is lost.",
                        dest.display(),
                        old.display()
                    );
                } else {
                    if has_stage && any_data_exists(&stage, &txn.data)? {
                        bail!(
                            "Interrupted rollback left saved data in {}. Resolve it before retrying.",
                            stage.display()
                        );
                    }
                    remove_path(&stage)?;
                    Self::clear_txn_file(txn_path);
                    Ok(())
                }
            }
            Phase::Preparing => match (has_dest, has_old, has_stage) {
                (true, true, true) => {
                    bail!(
                        "Interrupted operation left {}, {}, and {} on disk. Inspect them before retrying so no data is lost.",
                        dest.display(),
                        old.display(),
                        stage.display()
                    );
                }
                (true, true, false) => {
                    if txn.keep_data && any_data_exists(&old, &txn.data)? {
                        bail!(
                            "Interrupted operation left saved data in {} alongside {}. Inspect both before retrying so no data is lost.",
                            old.display(),
                            dest.display()
                        );
                    }
                    // `stage -> dest` committed just before the phase was persisted.
                    txn.phase = Phase::Committed;
                    self.write_txn_at(txn_path, &txn)?;
                    finish_committed(&txn)
                }
                (true, false, true) => {
                    // Crashed before moving `dest` aside; discard unused staging folder.
                    if any_data_exists(&stage, &txn.data)? {
                        bail!(
                            "Staging folder {} unexpectedly contains saved data. Inspect it before retrying.",
                            stage.display()
                        );
                    }
                    remove_path(&stage)?;
                    Self::clear_txn_file(txn_path);
                    Ok(())
                }
                (true, false, false) => {
                    // Only commit if `dest`'s marker matches the exact target version (so an
                    // older install whose update never started is never recorded as the new version).
                    if let Some(ver) = &txn.target_version
                        && marker_version(&dest, &txn.id).as_deref() == Some(ver.as_str())
                    {
                        txn.phase = Phase::Committed;
                        self.write_txn_at(txn_path, &txn)?;
                        return finish_committed(&txn);
                    }
                    Self::clear_txn_file(txn_path);
                    Ok(())
                }
                (false, true, _) => {
                    // Transition to RollingBack BEFORE moving data so a crash mid-rollback never commits.
                    txn.phase = Phase::RollingBack;
                    self.write_txn_at(txn_path, &txn)?;
                    if has_stage {
                        return_data(&stage, &old, &txn.data)?;
                    }
                    rename_retry(&old, &dest)?;
                    remove_path(&stage)?;
                    version::invalidate(&dest);
                    Self::clear_txn_file(txn_path);
                    Ok(())
                }
                (false, false, true) => {
                    if any_data_exists(&stage, &txn.data)? {
                        bail!(
                            "Interrupted operation left saved data in {}. Inspect it before retrying.",
                            stage.display()
                        );
                    }
                    remove_path(&stage)?;
                    Self::clear_txn_file(txn_path);
                    Ok(())
                }
                (false, false, false) => {
                    ensure!(
                        root.is_dir(),
                        "Apps folder {} is not reachable; reconnect it to finish recovery.",
                        root.display()
                    );
                    Self::clear_txn_file(txn_path);
                    Ok(())
                }
            },
        }
    }

    pub fn launch(&self, a: &App) -> Result<()> {
        let _g = self.lock("operation.lock")?;
        let root = self.root()?;
        check_path_below(&root, Path::new(&a.folder))?;
        let dir = root.join(&a.folder);
        let bin = a.binary();
        check_path_below(&dir, Path::new(&bin))?;
        ensure!(dir.join(&bin).is_file(), "{} is not installed", a.name);
        Command::new(dir.join(bin))
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(())
    }

    pub fn install(
        &self,
        a: &App,
        update: bool,
        extra: bool,
        approved: Option<&Release>,
        progress: &mut Progress<'_>,
    ) -> Result<String> {
        let _guard = self.lock("operation.lock")?;
        self.recover_txn_locked(Some(&a.folder))?;
        let root = self.root()?;
        fs::create_dir_all(&root)?;
        check_path_below(&root, Path::new(&a.folder))?;
        let dest = root.join(&a.folder);
        let reg = self.registry()?;
        let installed_present = dest.join(a.binary()).is_file();
        let current_ver = self.installed_version_in(&root, a, reg.apps.get(&a.id));
        ensure!(
            update == (installed_present && current_ver.is_some()),
            if update {
                "App is not installed"
            } else {
                "App is already installed"
            }
        );
        if !update && dest.try_exists()? {
            ensure!(
                dest.is_dir(),
                "{} already exists and is not a folder. Move or remove it and retry.",
                dest.display()
            );
            ensure_only_data(&dest, &a.data)?;
        }
        let extra = if update {
            a.optional
                .as_ref()
                .is_some_and(|opt| dest.join(&opt.file).is_file())
        } else {
            extra
        };
        let release = match approved {
            Some(rel) => {
                validate_approved(a, rel, extra).map_err(|_| {
                    anyhow::anyhow!(
                        "The release metadata changed. Check for updates and try again."
                    )
                })?;
                rel.clone()
            }
            None => self.check(a)?,
        };
        if let Some(old_ver) = &current_ver {
            ensure!(is_newer(&release.version, old_ver), "Already up to date");
        }
        let total = release.size(extra);
        progress(0, total)?;
        let temp = tempdir_in(&root)?;
        let unpacked = temp.path().join("package");
        fs::create_dir(&unpacked)?;
        let mut source = tempfile::NamedTempFile::new_in(temp.path())?;
        download(
            a,
            &release,
            &release.package,
            source.as_file_mut(),
            0,
            total,
            progress,
        )?;
        unpack(source.path(), &release.package.name, a, &unpacked)?;
        if extra {
            let asset = release.extra.as_ref().context("No optional component")?;
            let opt_file = unpacked.join(&a.optional.as_ref().unwrap().file);
            let mut out = File::create_new(&opt_file)?;
            download(
                a,
                &release,
                asset,
                &mut out,
                release.package.size,
                total,
                progress,
            )?;
            out.sync_all()?;
        }
        progress(total, total)?;
        self.swap_in(a, &unpacked, &release.version, extra, update)?;
        Ok(release.version)
    }

    /// Whole-folder atomic install/update: moves `unpacked` into place while preserving `a.data`.
    fn swap_in(
        &self,
        a: &App,
        unpacked: &Path,
        new_version: &str,
        extra: bool,
        update: bool,
    ) -> Result<()> {
        let root = self.root()?;
        let dest = root.join(&a.folder);
        let old_name = format!("{OLD_PREFIX}{}", a.folder);
        let stage_name = format!("{STAGE_PREFIX}{}", a.folder);
        check_path_below(&root, Path::new(&a.folder))?;
        check_path_below(&root, Path::new(&old_name))?;
        check_path_below(&root, Path::new(&stage_name))?;
        for rel in &a.data {
            check_path_below(&dest, Path::new(rel))?;
        }
        if !update && dest.try_exists()? {
            ensure!(
                dest.is_dir(),
                "{} already exists and is not a folder. Move or remove it and retry.",
                dest.display()
            );
            ensure_only_data(&dest, &a.data)?;
        }
        let stage = root.join(&stage_name);
        let old = root.join(&old_name);
        // Check backup folder BEFORE touching stage so orphaned data in stage is never deleted.
        ensure!(
            !old.try_exists()?,
            "Previous backup folder {} still exists.",
            old.display()
        );
        if stage.try_exists()? {
            ensure!(
                !any_data_exists(&stage, &a.data)?,
                "Previous staging folder {} contains saved app data. Inspect it before retrying.",
                stage.display()
            );
            remove_path(&stage)?;
        }

        // Write ownership marker (app id + target version) and close handle before rename.
        {
            let mut marker = File::create(unpacked.join(MANAGED_MARKER))?;
            io::Write::write_all(&mut marker, format!("{}\n{new_version}\n", a.id).as_bytes())?;
            marker.sync_all()?;
        }

        rename_retry(unpacked, &stage)?;

        let txn_path = self.state().join(Self::txn_rel(&a.id));
        let mut txn = Txn {
            id: a.id.clone(),
            root: self.encode_txn_root(&root),
            folder: a.folder.clone(),
            binary: a.binary(),
            data: a.data.clone(),
            target_version: Some(new_version.to_owned()),
            extra,
            keep_data: true,
            phase: Phase::Preparing,
        };
        if let Err(e) = self.write_txn(&txn) {
            let _ = remove_path(&stage);
            return Err(e);
        }

        let had_dest = dest.try_exists()?;
        if had_dest {
            if let Err(e) = rename_retry(&dest, &old) {
                let _ = remove_path(&stage);
                Self::clear_txn_file(&txn_path);
                return Err(e).with_context(|| {
                    format!("Cannot update {}. Close the app and retry.", a.name)
                });
            }
            if let Err(move_err) = move_data(&old, &stage, &a.data) {
                txn.phase = Phase::RollingBack;
                let _ = self.write_txn(&txn);
                if !move_err.rollback_failed && rename_retry(&old, &dest).is_ok() {
                    let _ = remove_path(&stage);
                    Self::clear_txn_file(&txn_path);
                }
                return Err(move_err.cause).context("Could not preserve app data during update");
            }
        }

        if let Err(e) = rename_retry(&stage, &dest) {
            txn.phase = Phase::RollingBack;
            let _ = self.write_txn(&txn);
            let restored = if had_dest {
                return_data(&stage, &old, &a.data).is_ok() && rename_retry(&old, &dest).is_ok()
            } else {
                true
            };
            if restored {
                let _ = remove_path(&stage);
                Self::clear_txn_file(&txn_path);
            }
            return Err(e).with_context(|| format!("Could not activate {}", a.name));
        }

        txn.phase = Phase::Committed;
        self.write_txn(&txn)?;
        let reg_res = self.sync_registry_entry(&a.id, Some(new_version), extra);
        let cleaned = !had_dest || remove_path(&old).is_ok();
        if reg_res.is_ok() && cleaned {
            Self::clear_txn_file(&txn_path);
        }
        version::invalidate(&dest);
        reg_res
    }

    pub fn uninstall(&self, a: &App, remove_data: bool) -> Result<()> {
        let _guard = self.lock("operation.lock")?;
        self.recover_txn_locked(Some(&a.folder))?;
        let root = self.root()?;
        let dest = root.join(&a.folder);
        let old_name = format!("{OLD_PREFIX}{}", a.folder);
        let stage_name = format!("{STAGE_PREFIX}{}", a.folder);
        check_path_below(&root, Path::new(&a.folder))?;
        check_path_below(&root, Path::new(&old_name))?;
        check_path_below(&root, Path::new(&stage_name))?;
        let owned = dest.join(a.binary()).is_file() || has_marker(&dest, &a.id);
        ensure!(owned && dest.try_exists()?, "Not installed");
        for rel in &a.data {
            check_path_below(&dest, Path::new(rel))?;
        }

        let old = root.join(&old_name);
        let stage = root.join(&stage_name);
        ensure!(
            !old.try_exists()?,
            "Previous backup folder {} still exists.",
            old.display()
        );
        if stage.try_exists()? {
            ensure!(
                !any_data_exists(&stage, &a.data)?,
                "Previous staging folder {} contains saved app data. Inspect it before retrying.",
                stage.display()
            );
            remove_path(&stage)?;
        }

        let txn_path = self.state().join(Self::txn_rel(&a.id));
        let mut txn = Txn {
            id: a.id.clone(),
            root: self.encode_txn_root(&root),
            folder: a.folder.clone(),
            binary: a.binary(),
            data: a.data.clone(),
            target_version: None,
            extra: false,
            keep_data: !remove_data,
            phase: Phase::Preparing,
        };
        self.write_txn(&txn)?;

        if let Err(e) = rename_retry(&dest, &old) {
            Self::clear_txn_file(&txn_path);
            return Err(e)
                .with_context(|| format!("Cannot uninstall {}. Close the app and retry.", a.name));
        }

        if !remove_data && any_data_exists(&old, &a.data)? {
            let preserve = fs::create_dir(&stage)
                .map_err(|e| MoveError {
                    cause: e.into(),
                    rollback_failed: false,
                })
                .and_then(|()| move_data(&old, &stage, &a.data).map(|_| ()))
                .and_then(|()| {
                    rename_retry(&stage, &dest).map_err(|e| {
                        let rollback_failed = return_data(&stage, &old, &a.data).is_err();
                        MoveError {
                            cause: e.into(),
                            rollback_failed,
                        }
                    })
                });
            if let Err(move_err) = preserve {
                txn.phase = Phase::RollingBack;
                let _ = self.write_txn(&txn);
                if !move_err.rollback_failed && rename_retry(&old, &dest).is_ok() {
                    let _ = remove_path(&stage);
                    Self::clear_txn_file(&txn_path);
                }
                return Err(move_err.cause).context("Could not preserve app data during uninstall");
            }
        }

        txn.phase = Phase::Committed;
        self.write_txn(&txn)?;
        let reg_res = self.sync_registry_entry(&a.id, None, false);
        let cleaned = remove_path(&old).is_ok();
        if reg_res.is_ok() && cleaned {
            Self::clear_txn_file(&txn_path);
        }
        version::invalidate(&dest);
        reg_res
    }
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
