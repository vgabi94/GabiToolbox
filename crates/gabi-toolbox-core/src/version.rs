//! Finds the version of an installed app from the files on disk.
use crate::{
    App, Installed, Store,
    install::{check_path_below, has_marker},
};
use std::{
    collections::HashMap,
    env::consts::EXE_SUFFIX,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{LazyLock, Mutex, mpsc},
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Probe {
    Version(String),
    Unsupported,
    Transient,
}

struct SeenEntry {
    time: SystemTime,
    size: u64,
    version: Option<String>,
    /// Transient probe failures (e.g. a hanging CLI) expire after a cooldown so they neither
    /// freeze the UI every 2 seconds nor stay stuck permanently.
    expires: Option<Instant>,
}

/// The list is read every few seconds, so look into each program only when it changes.
type Seen = HashMap<PathBuf, SeenEntry>;
static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(Default::default);

const TRANSIENT_COOLDOWN: Duration = Duration::from_secs(60);

/// Checks the cache without holding the lock during `find()`.
fn once(path: &Path, find: impl FnOnce() -> Probe) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let (time, size) = (meta.modified().ok()?, meta.len());
    let now = Instant::now();
    {
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = seen.get(path)
            && (entry.time, entry.size) == (time, size)
            && entry.expires.is_none_or(|exp| now < exp)
        {
            return entry.version.clone();
        }
    }
    let result = find();
    let (cached, expires) = match result {
        Probe::Version(v) => (Some(v), None),
        Probe::Unsupported => (None, None),
        Probe::Transient => (None, Some(Instant::now() + TRANSIENT_COOLDOWN)),
    };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.insert(
        path.into(),
        SeenEntry {
            time,
            size,
            version: cached.clone(),
            expires,
        },
    );
    cached
}

/// Drop cached version lookups for a folder that was just replaced or removed.
pub(crate) fn invalidate(dir: &Path) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.retain(|path, _| !path.starts_with(dir));
}

impl Store {
    /// Returns the installed version when the app is installed in the current root, or None.
    pub fn installed_version(&self, a: &App, receipt: Option<&Installed>) -> Option<String> {
        let root = self.root().ok()?;
        self.installed_version_in(&root, a, receipt)
    }

    pub fn installed_version_in(
        &self,
        root: &Path,
        a: &App,
        receipt: Option<&Installed>,
    ) -> Option<String> {
        if check_path_below(root, Path::new(&a.folder)).is_err() {
            return None;
        }
        let dir = root.join(&a.folder);
        let bin = a.binary();
        if check_path_below(&dir, Path::new(&bin)).is_err() {
            return None;
        }
        let main = dir.join(&bin);
        let marked = has_marker(&dir, &a.id);
        let main_present = main.is_file();
        if !main_present {
            // Broken managed install (e.g. antivirus removed the binary): still report it so
            // the UI shows "Executable missing" and offers Uninstall.
            return marked.then(|| {
                receipt
                    .map(|r| r.version.clone())
                    .unwrap_or_else(|| "unknown".into())
            });
        }
        if let Some(version) = once(&main, || match stamp(&main) {
            Some(v) => Probe::Version(v),
            None => Probe::Unsupported,
        }) {
            return Some(version);
        }
        // Only execute a CLI probe for launcher-managed installations after link validation.
        if (marked || receipt.is_some())
            && let Some(cli_name) = &a.cli
        {
            let cli_file = format!("{cli_name}{EXE_SUFFIX}");
            if check_path_below(&dir, Path::new(&cli_file)).is_ok() {
                let cli = dir.join(cli_file);
                if cli.is_file()
                    && let Some(version) = once(&cli, || ask(&cli))
                {
                    return Some(version);
                }
            }
        }
        receipt
            .map(|r| r.version.clone())
            .or_else(|| marked.then(|| "unknown".into()))
    }
}

/// Pick the version out of "CleanSync 0.1.0" or "1.2.0+7a97c5f".
fn parse(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let mut v = semver::Version::parse(word.trim_start_matches('v')).ok()?;
        v.build = semver::BuildMetadata::EMPTY;
        Some(v.to_string())
    })
}

fn ask(cli: &Path) -> Probe {
    const TIMEOUT: Duration = Duration::from_secs(2);
    let mut command = Command::new(cli);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            return match e.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied => {
                    Probe::Unsupported
                }
                _ => Probe::Transient,
            };
        }
    };
    // Drain stdout in a separate thread so a full pipe or inherited grandchild handle cannot
    // deadlock or outlive the deadline.
    let (tx, rx) = mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = out.take(4096).read_to_string(&mut text);
            let _ = tx.send(text);
        });
    }
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Probe::Transient;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return Probe::Transient,
        }
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(remaining.max(Duration::from_millis(100))) {
        Ok(text) => match parse(&text) {
            Some(v) => Probe::Version(v),
            None => Probe::Unsupported,
        },
        Err(_) => Probe::Transient,
    }
}

/// The version Windows shows in the properties of a program.
#[cfg(windows)]
fn stamp(exe: &Path) -> Option<String> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let root = [u16::from(b'\\'), 0];
    // SAFETY: both strings end in zero, the buffer has the size Windows asked for, and the
    // value is copied out of the buffer only after its size was checked.
    let info = unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        let mut data = vec![0u8; size as usize];
        if size == 0 || GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let (mut value, mut len) = (ptr::null_mut(), 0);
        if VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut value, &mut len) == 0
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        value.cast::<VS_FIXEDFILEINFO>().read_unaligned()
    };
    let (high, low) = (info.dwProductVersionMS, info.dwProductVersionLS);
    let version = format!("{}.{}.{}", high >> 16, high & 0xffff, low >> 16);
    (version != "0.0.0").then_some(version)
}

#[cfg(not(windows))]
fn stamp(_: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_are_read_from_program_output() {
        for (text, version) in [
            ("CleanSync 0.1.0\n", Some("0.1.0")),
            ("music-spin-nano 1.1.0", Some("1.1.0")),
            ("1.2.0+7a97c5fa146a\r\n", Some("1.2.0")),
            ("tool v2.0.1", Some("2.0.1")),
            ("no version here", None),
        ] {
            assert_eq!(parse(text).as_deref(), version, "{text}");
        }
    }
    #[test]
    fn programs_are_asked_and_looked_into_once() {
        let rustc = PathBuf::from(format!("rustc{EXE_SUFFIX}"));
        assert!(matches!(ask(&rustc), Probe::Version(_)));
        assert_eq!(ask(Path::new("no-such-program")), Probe::Unsupported);
        let file = tempfile::NamedTempFile::new().unwrap();
        let find = |p: Probe| once(file.path(), || p);
        // Transient failures are throttled by cooldown so a hanging CLI cannot freeze refresh loops.
        assert_eq!(find(Probe::Transient), None);
        assert_eq!(find(Probe::Version("0.1.0".into())), None);
        // Once the file changes (or cooldown expires), probing runs again.
        fs::write(file.path(), "v1").unwrap();
        assert_eq!(
            find(Probe::Version("1.0.0".into())).as_deref(),
            Some("1.0.0")
        );
        assert_eq!(
            find(Probe::Version("2.0.0".into())).as_deref(),
            Some("1.0.0")
        );
        fs::write(file.path(), "changed").unwrap();
        assert_eq!(
            find(Probe::Version("2.0.0".into())).as_deref(),
            Some("2.0.0")
        );
    }
    #[cfg(windows)]
    #[test]
    fn windows_programs_carry_their_version() {
        let system = std::env::var_os("SystemRoot").unwrap();
        let version = stamp(&Path::new(&system).join("System32/cmd.exe")).unwrap();
        assert!(semver::Version::parse(&version).unwrap().major >= 10);
        assert_eq!(stamp(Path::new("Cargo.toml")), None);
    }
}
