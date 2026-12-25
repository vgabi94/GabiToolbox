use super::*;
use tempfile::tempdir;
fn receipt(dir: &Path, version: &str) -> Installed {
    Installed {
        version: version.into(),
        files: file_list(dir).unwrap(),
        extra: false,
    }
}
#[test]
fn update_rollback_then_remove_preserves_user_files() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let mut app = s.catalog()?.remove(0);
    app.id = "fixture".into();
    app.folder = "fixture".into();
    let target = s.root()?.join(&app.folder);
    fs::create_dir_all(s.root()?)?;
    let stage = tempdir_in(s.root()?)?;
    let package = stage.path().join(app.binary());
    fs::write(&package, "v1")?;
    s.replace(
        &app,
        stage.path(),
        Some(receipt(stage.path(), "1.0.0")),
        false,
    )?;
    let data = target.join(".usrdata");
    fs::create_dir(&data)?;
    fs::write(data.join("playlist"), "favourite")?;
    fs::write(target.join("personal.txt"), "keep")?;
    fs::write(&package, "v2")?;
    let mut incomplete = receipt(stage.path(), "2.0.0");
    incomplete
        .files
        .insert("z-missing".into(), "missing".into());
    assert!(
        s.replace(&app, stage.path(), Some(incomplete), false)
            .is_err()
    );
    assert_eq!(fs::read_to_string(target.join(app.binary()))?, "v1");
    assert_eq!(s.registry()?.apps[&app.id].version, "1.0.0");
    s.replace(
        &app,
        stage.path(),
        Some(receipt(stage.path(), "2.0.0")),
        false,
    )?;
    assert_eq!(fs::read_to_string(target.join(app.binary()))?, "v2");
    s.uninstall(&app, false)?;
    assert!(!target.join(app.binary()).exists());
    assert_eq!(fs::read_to_string(data.join("playlist"))?, "favourite");
    assert_eq!(fs::read_to_string(target.join("personal.txt"))?, "keep");
    assert!(s.registry()?.apps.is_empty());
    Ok(())
}
#[test]
fn refuse_overwrites_and_bad_archives() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let app = s.catalog()?.remove(0);
    let dir = s.root()?.join(&app.folder);
    fs::create_dir_all(&dir)?;
    let file = dir.join(app.binary());
    fs::write(&file, "mine")?;
    fs::create_dir_all(s.root()?)?;
    let stage = tempdir_in(s.root()?)?;
    fs::write(stage.path().join(app.binary()), "other")?;
    assert!(
        s.replace(
            &app,
            stage.path(),
            Some(receipt(stage.path(), "1.0.0")),
            false
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(&file)?, "mine");
    assert!(unpack(&file, "bad.zip", &app, stage.path()).is_err());
    assert!(unpack(&file, "bad.tar.gz", &app, stage.path()).is_err());
    for p in [
        "../outside",
        "/absolute",
        "C:/elsewhere",
        "nested/../data",
        "nested/stream:file",
    ] {
        assert!(safe(Path::new(p)).is_err(), "{p}");
    }
    Ok(())
}
#[test]
fn purge_is_explicit_and_untracked_files_survive() -> Result<()> {
    let d = tempdir()?;
    let s = Store {
        home: d.path().into(),
    };
    let app = s.catalog()?.remove(0);
    fs::create_dir_all(s.root()?)?;
    let stage = tempdir_in(s.root()?)?;
    fs::write(stage.path().join(app.binary()), "bin")?;
    s.replace(
        &app,
        stage.path(),
        Some(receipt(stage.path(), "1.0.0")),
        false,
    )?;
    let dest = s.root()?.join(&app.folder);
    fs::create_dir(dest.join(".usrdata"))?;
    fs::write(dest.join(".usrdata/playlist"), "test")?;
    fs::write(dest.join("unrelated"), "unrelated")?;
    s.uninstall(&app, true)?;
    assert!(!dest.join(".usrdata").exists());
    assert!(dest.join("unrelated").exists());
    Ok(())
}
