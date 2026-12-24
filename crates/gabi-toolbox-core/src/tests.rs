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
    let apps = catalog().unwrap();
    assert!(apps.len() >= 3);
    for a in &apps {
        assert!(a.artwork.starts_with(b"\x89PNG"));
        assert!(!a.targets.is_empty());
    }
    assert!(is_newer("1.10.0", "1.9.9"));
    assert!(!is_newer("1.1.0", "1.1.0"));
}
