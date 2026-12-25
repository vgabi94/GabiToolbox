use crate::{App, Installed, Progress, Store, download, safe};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{TempDir, tempdir_in};
use walkdir::WalkDir;

fn hash(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    io::copy(&mut File::open(path)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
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
        fs::copy(source, dir.join(a.binary()))?;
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

pub(crate) fn file_list(dir: &Path) -> Result<BTreeMap<PathBuf, String>> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(dir).min_depth(1) {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type().is_file() {
            files.insert(path.strip_prefix(dir)?.to_owned(), hash(path)?);
        }
    }
    Ok(files)
}

// Refuse redirections through symlinks or Windows junctions in a managed folder.
pub(crate) fn check_path(dir: &Path, rel: &Path) -> Result<()> {
    safe(rel)?;
    let mut dest = dir.to_path_buf();
    for part in std::iter::once(Path::new("")).chain(rel.iter().map(Path::new)) {
        dest.push(part);
        let meta = match fs::symlink_metadata(&dest) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        ensure!(
            !meta.is_symlink(),
            "Refusing to follow a link at {}",
            dest.display()
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "Refusing reparse point {}",
                dest.display()
            );
        }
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

impl Store {
    pub fn launch(&self, a: &App) -> Result<()> {
        let _g = self.lock("operation.lock")?;
        let dir = self.root()?.join(&a.folder);
        let reg = self.registry()?;
        let entry = reg.apps.get(&a.id).context("Not installed")?;
        let bin = a.binary();
        check_path(&dir, Path::new(&bin))?;
        ensure!(
            entry.files.contains_key(Path::new(&bin)),
            "Unmanaged executable"
        );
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
        progress: &mut Progress<'_>,
    ) -> Result<String> {
        let _guard = self.lock("operation.lock")?;
        let root = self.root()?;
        fs::create_dir_all(&root)?;
        let reg = self.registry()?;
        let prev = reg.apps.get(&a.id);
        ensure!(
            update == prev.is_some(),
            "App is already installed or not available for update"
        );
        let extra = prev.map_or(extra, |p| p.extra);
        let release = self.check(a)?;
        if let Some(old) = prev {
            ensure!(
                semver::Version::parse(&release.version)? > semver::Version::parse(&old.version)?,
                "Already up to date"
            );
        }
        let total = release.size(extra);
        progress(0, total)?;
        let temp = tempdir_in(&root)?;
        let stage = temp.path().join("package");
        fs::create_dir(&stage)?;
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
        unpack(source.path(), &release.package.name, a, &stage)?;
        if extra {
            let asset = release.extra.as_ref().context("No optional component")?;
            let mut out = File::create_new(stage.join(&a.optional.as_ref().unwrap().file))?;
            download(
                a,
                &release,
                asset,
                &mut out,
                release.package.size,
                total,
                progress,
            )?;
        }
        let new = Installed {
            version: release.version.clone(),
            files: file_list(&stage)?,
            extra,
        };
        progress(total, total)?;
        self.replace(a, &stage, Some(new), false)?;
        Ok(release.version)
    }
    pub fn uninstall(&self, a: &App, remove_data: bool) -> Result<()> {
        let _guard = self.lock("operation.lock")?;
        let stage = tempdir_in(self.root()?)?;
        self.replace(a, stage.path(), None, remove_data)
    }
    // Move only files recorded in the receipt. Roll back in reverse order on any
    // failure, including a failed registry write. Unknown files never enter trash.
    fn replace(
        &self,
        a: &App,
        stage: &Path,
        next: Option<Installed>,
        remove_data: bool,
    ) -> Result<()> {
        let mut reg = self.registry()?;
        let old = reg.apps.remove(&a.id);
        let root = self.root()?;
        let dest = root.join(&a.folder);
        check_path(&dest, Path::new(&a.binary()))?;
        let mut take = Vec::new();
        if let Some(old) = &old {
            for (rel, sum) in &old.files {
                check_path(&dest, rel)?;
                let file = dest.join(rel);
                if file.try_exists()? && hash(&file)? == *sum {
                    take.push(rel.clone())
                }
            }
        } else {
            ensure!(next.is_some(), "Not installed");
            if dest.try_exists()? {
                for entry in fs::read_dir(&dest)? {
                    let path = entry?.path();
                    let name = path.file_name().unwrap();
                    ensure!(
                        a.data.iter().any(|d| Path::new(d) == Path::new(name)),
                        "Unmanaged folder: {}",
                        dest.display()
                    );
                }
            }
        }
        if remove_data {
            ensure!(next.is_none(), "Invalid data removal");
            for path in &a.data {
                check_path(&dest, Path::new(path))?;
                if dest.join(path).try_exists()? {
                    take.push(path.into())
                }
            }
        }
        let mut put = Vec::new();
        if let Some(new) = next {
            for rel in new.files.keys() {
                check_path(&dest, rel)?;
                ensure!(
                    !dest.join(rel).try_exists()? || take.contains(rel),
                    "File exists or was modified: {}",
                    rel.display()
                );
                put.push(rel.clone());
            }
            reg.apps.insert(a.id.clone(), new);
        }
        let backup = tempdir_in(&root)?;
        let mut moves = Vec::new();
        for (from, to, paths) in [
            (dest.as_path(), backup.path(), &take),
            (stage, dest.as_path(), &put),
        ] {
            moves.extend(paths.iter().map(|rel| (from.join(rel), to.join(rel))));
        }
        let _old = transact(moves, backup, || self.write("installed.json", &reg))?;
        for rel in take {
            for parent in rel.ancestors().skip(1) {
                let _ = fs::remove_dir(dest.join(parent));
            }
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
