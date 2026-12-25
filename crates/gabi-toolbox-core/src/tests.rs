use super::*;
use std::fs;
use tempfile::tempdir;
#[test]
fn lock_and_malformed_settings_are_preserved() {
    let tmp = tempdir().unwrap();
    let s = Store {
        home: tmp.path().into(),
    };
    let guard = s.lock("operation.lock").unwrap();
    assert!(s.configure(None).is_err());
    drop(guard);
    let file = s.state().join("settings.json");
    fs::write(&file, b"{").unwrap();
    assert!(s.configure(None).is_err());
    assert_eq!(fs::read(file).unwrap(), b"{");
    assert!(
        s.edit_policy(|p| p.allowed_tools.push("unrestricted".into()))
            .is_err()
    );
    assert_eq!(s.policy().unwrap().allowed_tools.len(), 3);
}
#[test]
fn catalog_matches_real_package_patterns() {
    let list = crate::catalog::bundled().unwrap();
    let apps: Vec<_> = list.into_iter().map(|e| e.app).collect();
    let folders: std::collections::HashSet<_> =
        apps.iter().map(|a| a.folder.to_lowercase()).collect();
    assert_eq!(folders.len(), apps.len());
    assert!(apps.len() >= 3);
    for a in &apps {
        assert!(a.artwork.starts_with(b"\x89PNG"));
        assert!(!a.targets.is_empty());
    }
    assert!(is_newer("1.10.0", "1.9.9"));
    assert!(!is_newer("1.1.0", "1.1.0"));
}
#[test]
fn apps_beside_the_launcher_move_into_the_app_folder() {
    let tmp = tempdir().unwrap();
    let s = Store {
        home: tmp.path().into(),
    };
    assert_eq!(s.root().unwrap(), s.home.join(APPS));
    let mut registry = Registry::default();
    let receipt = Installed {
        version: "1.0.0".into(),
        files: Default::default(),
        extra: false,
    };
    registry.apps.insert("musicspin-nano".into(), receipt);
    s.write("installed.json", &registry).unwrap();
    let nano_bin = format!(
        "MusicSpinNano/musicspin-nano{}",
        std::env::consts::EXE_SUFFIX
    );
    // One installed app, one with only kept settings, and one folder that is not ours.
    for file in [
        nano_bin.as_str(),
        "MusicSpin/.usrdata/list",
        "VVO/holiday.jpg",
    ] {
        let path = s.home.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "keep").unwrap();
    }
    assert_eq!(s.root().unwrap(), s.home);
    // Something in the way: nothing moves and the old place stays in use.
    fs::write(s.home.join(APPS), "").unwrap();
    assert!(s.adopt_old_layout().is_err());
    assert_eq!(s.root().unwrap(), s.home);
    assert!(s.home.join("MusicSpin/.usrdata/list").exists());
    fs::remove_file(s.home.join(APPS)).unwrap();

    s.adopt_old_layout().unwrap();
    let apps = s.root().unwrap();
    assert_eq!(apps, s.home.join(APPS));
    assert!(apps.join(&nano_bin).exists());
    assert!(apps.join("MusicSpin/.usrdata/list").exists());
    assert!(s.home.join("VVO/holiday.jpg").exists());
}
