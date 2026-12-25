use super::*;
use crate::Asset;
use tempfile::tempdir;

fn make_stage(root: &Path, files: &[(&str, &str)]) -> Result<(TempDir, PathBuf)> {
    let temp = tempdir_in(root)?;
    let dir = temp.path().join("package");
    fs::create_dir(&dir)?;
    for (name, content) in files {
        let p = dir.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(p, content)?;
    }
    Ok((temp, dir))
}

#[test]
fn install_update_and_uninstall_preserve_data_and_wipe_obsolete_files() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let mut app = s.catalog()?.remove(0);
    app.id = "fixture".into();
    app.folder = "fixture".into();
    let root = s.root()?;
    let target = root.join(&app.folder);
    fs::create_dir_all(&root)?;

    let (_t1, s1) = make_stage(&root, &[(&app.binary(), "v1"), ("old-doc.txt", "doc")])?;
    s.swap_in(&app, &s1, "1.0.0", false, false)?;
    assert_eq!(fs::read_to_string(target.join(app.binary()))?, "v1");
    assert!(has_marker(&target, &app.id));

    let data = target.join(".usrdata");
    fs::create_dir(&data)?;
    fs::write(data.join("playlist"), "favourite")?;
    fs::write(target.join("added-by-self-update.txt"), "extra")?;

    // Update replaces the entire app folder except .usrdata, wiping obsolete files.
    let (_t2, s2) = make_stage(&root, &[(&app.binary(), "v2"), ("new-doc.txt", "doc2")])?;
    s.swap_in(&app, &s2, "2.0.0", false, true)?;
    assert_eq!(fs::read_to_string(target.join(app.binary()))?, "v2");
    assert_eq!(fs::read_to_string(target.join("new-doc.txt"))?, "doc2");
    assert!(!target.join("old-doc.txt").exists());
    assert!(!target.join("added-by-self-update.txt").exists());
    assert_eq!(fs::read_to_string(data.join("playlist"))?, "favourite");

    // Uninstall keeping data leaves only .usrdata.
    s.uninstall(&app, false)?;
    assert!(!target.join(app.binary()).exists());
    assert!(!target.join("new-doc.txt").exists());
    assert_eq!(fs::read_to_string(data.join("playlist"))?, "favourite");
    assert!(s.registry()?.apps.is_empty());
    assert!(s.installed_version(&app, None).is_none());

    // Reinstall over kept .usrdata succeeds and keeps data intact.
    let (_t3, s3) = make_stage(&root, &[(&app.binary(), "v3")])?;
    s.swap_in(&app, &s3, "3.0.0", false, false)?;
    assert_eq!(fs::read_to_string(target.join(app.binary()))?, "v3");
    assert_eq!(fs::read_to_string(data.join("playlist"))?, "favourite");

    // Uninstall purging data deletes the entire app folder.
    s.uninstall(&app, true)?;
    assert!(!target.exists());
    assert!(s.registry()?.apps.is_empty());
    Ok(())
}

#[test]
fn refuse_unmanaged_folder_stale_receipt_and_bad_archives() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let app = s.catalog()?.remove(0);
    let root = s.root()?;
    let dir = root.join(&app.folder);
    fs::create_dir_all(&dir)?;
    let file = dir.join("thesis.docx");
    fs::write(&file, "mine")?;

    // Even with a stale receipt in installed.json, uninstall refuses to delete an unrelated folder.
    s.sync_registry_entry(&app.id, Some("1.0.0"), false)?;
    assert!(s.uninstall(&app, false).is_err());
    assert!(s.uninstall(&app, true).is_err());
    assert_eq!(fs::read_to_string(&file)?, "mine");

    let (_t, stage) = make_stage(&root, &[(&app.binary(), "v1")])?;
    let err = s
        .swap_in(&app, &stage, "1.0.0", false, false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("thesis.docx"), "{err}");
    assert_eq!(fs::read_to_string(&file)?, "mine");
    assert!(!dir.join(app.binary()).exists());

    assert!(unpack(&file, "bad.zip", &app, &stage).is_err());
    assert!(unpack(&file, "bad.tar.gz", &app, &stage).is_err());
    // Standalone .exe package (such as VVO) unpacks and syncs cleanly on Windows.
    let exe_stage = tempdir_in(&root)?;
    unpack(&file, "app-1.0.0-win-x64.exe", &app, exe_stage.path())?;
    assert_eq!(
        fs::read_to_string(exe_stage.path().join(app.binary()))?,
        "mine"
    );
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
fn missing_executable_remains_uninstallable_and_approved_mismatch_fails() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let app = s.catalog()?.remove(0);
    let root = s.root()?;
    let dest = root.join(&app.folder);
    fs::create_dir_all(&root)?;

    let (_t, stage) = make_stage(&root, &[(&app.binary(), "v1"), ("helper.dll", "dll")])?;
    s.swap_in(&app, &stage, "1.0.0", false, false)?;
    fs::create_dir_all(dest.join(".usrdata"))?;
    fs::write(dest.join(".usrdata/cfg"), "saved")?;

    // Simulate antivirus removing the main binary while leaving the marker and sibling files.
    fs::remove_file(dest.join(app.binary()))?;
    assert!(s.is_app_installed_in(&root, &app));
    assert_eq!(
        s.installed_version(&app, s.registry()?.apps.get(&app.id))
            .as_deref(),
        Some("1.0.0")
    );
    // Uninstall cleans up the broken install while preserving .usrdata.
    s.uninstall(&app, false)?;
    assert!(!dest.join("helper.dll").exists());
    assert_eq!(fs::read_to_string(dest.join(".usrdata/cfg"))?, "saved");

    // Mismatched approved release must fail explicitly instead of fetching latest silently.
    let bad_approved = Release {
        version: "1.0.0".into(),
        package: Asset {
            name: "wrong-asset.zip".into(),
            size: 10,
            digest: Some("sha256:abc".into()),
        },
        extra: None,
        etag: None,
    };
    let err = s
        .install(&app, false, false, Some(&bad_approved), &mut |_, _| Ok(()))
        .unwrap_err()
        .to_string();
    assert!(err.contains("Check for updates and try again"), "{err}");
    Ok(())
}

/// An app whose version is reported by its command-line binary (using rustc as a stand-in).
#[test]
fn filesystem_is_source_of_truth_and_handles_self_updates() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let mut app = s.catalog()?.remove(0);
    app.cli = Some("tool".into());
    let cli = format!("tool{}", std::env::consts::EXE_SUFFIX);
    let root = s.root()?;
    let dest = root.join(&app.folder);
    fs::create_dir_all(&root)?;

    // Legacy installed.json containing a `files` map deserializes cleanly.
    let legacy = format!(
        r#"{{"schemaVersion":1,"apps":{{"{}":{{"version":"0.9.0","files":{{"a":"deadbeef"}},"extra":false}}}}}}"#,
        app.id
    );
    fs::create_dir_all(s.state())?;
    fs::write(s.state().join("installed.json"), legacy)?;
    assert_eq!(s.registry()?.apps[&app.id].version, "0.9.0");
    // Without the binary or marker on disk, the app is not installed and changing root is allowed.
    assert!(
        s.installed_version(&app, s.registry()?.apps.get(&app.id))
            .is_none()
    );
    let custom = home.path().join("other");
    s.configure(Some(&custom))?;
    s.configure(None)?;

    let (_t1, s1) = make_stage(
        &root,
        &[(&app.binary(), "MZ 1.0.0"), (&cli, "MZ cli 1.0.0")],
    )?;
    s.swap_in(&app, &s1, "1.0.0", false, false)?;
    assert_eq!(
        s.installed_version(&app, s.registry()?.apps.get(&app.id))
            .as_deref(),
        Some("1.0.0")
    );

    // The app updates itself in-place and adds an extra file.
    let real = which_rustc();
    fs::copy(&real, dest.join(&cli))?;
    fs::create_dir_all(dest.join("docs"))?;
    fs::write(dest.join("docs/added.md"), "new doc")?;
    fs::create_dir_all(dest.join(".usrdata"))?;
    fs::write(dest.join(".usrdata/config"), "ok")?;

    let detected = s
        .installed_version(&app, s.registry()?.apps.get(&app.id))
        .unwrap();
    assert_ne!(detected, "1.0.0");

    // Updating replaces everything cleanly, removes docs/added.md, and preserves .usrdata.
    let (_t2, s2) = make_stage(
        &root,
        &[(&app.binary(), "MZ 99.0.0"), (&cli, "MZ cli 99.0.0")],
    )?;
    s.swap_in(&app, &s2, "99.0.0", false, true)?;
    assert!(!dest.join("docs").exists());
    assert_eq!(fs::read_to_string(dest.join(".usrdata/config"))?, "ok");
    assert_eq!(
        s.installed_version(&app, s.registry()?.apps.get(&app.id))
            .as_deref(),
        Some("99.0.0")
    );

    // Manually removing the folder in Explorer is reflected immediately.
    fs::remove_dir_all(&dest)?;
    assert!(
        s.installed_version(&app, s.registry()?.apps.get(&app.id))
            .is_none()
    );
    Ok(())
}

#[test]
fn crash_recovery_handles_phases_ambiguity_and_custom_root() -> Result<()> {
    let home = tempdir()?;
    let s = Store {
        home: home.path().into(),
    };
    let mut app = s.catalog()?.remove(0);
    app.id = "fixture".into();
    app.folder = "fixture".into();
    let root = s.root()?;
    fs::create_dir_all(&root)?;
    let dest = root.join(&app.folder);
    let old = root.join(format!("{OLD_PREFIX}{}", app.folder));
    let stage = root.join(format!("{STAGE_PREFIX}{}", app.folder));

    let base_txn = Txn {
        id: app.id.clone(),
        root: s.encode_txn_root(&root),
        folder: app.folder.clone(),
        binary: app.binary(),
        data: vec![".usrdata".into()],
        target_version: Some("2.0.0".into()),
        extra: false,
        keep_data: true,
        phase: Phase::Preparing,
    };

    // 1. Mid-update crash: dest moved to old, .usrdata already moved into stage.
    fs::create_dir_all(&old)?;
    fs::write(old.join(app.binary()), "v1")?;
    fs::create_dir_all(stage.join(".usrdata"))?;
    fs::write(stage.join(app.binary()), "v2")?;
    fs::write(stage.join(".usrdata/db"), "precious")?;
    s.write_txn(&base_txn)?;
    s.recover_txn()?;
    assert_eq!(fs::read_to_string(dest.join(app.binary()))?, "v1");
    assert_eq!(fs::read_to_string(dest.join(".usrdata/db"))?, "precious");
    assert!(!old.exists() && !stage.exists() && !s.has_pending_txns());

    // 2. Ambiguous (dest + old + stage): must refuse deletion and preserve everything.
    fs::create_dir_all(&old)?;
    fs::write(old.join(app.binary()), "v1")?;
    fs::create_dir_all(stage.join(".usrdata"))?;
    fs::write(stage.join(".usrdata/db"), "keep-me")?;
    s.write_txn(&base_txn)?;
    assert!(s.recover_txn().is_err());
    assert!(s.configure(Some(&home.path().join("elsewhere"))).is_err());
    assert_eq!(fs::read_to_string(stage.join(".usrdata/db"))?, "keep-me");
    assert!(old.exists() && dest.exists() && s.has_pending_txns());
    remove_path(&stage)?;

    // 2b. (dest + old, no stage) when `old` still holds saved data: must refuse deleting `old`.
    fs::create_dir_all(old.join(".usrdata"))?;
    fs::write(old.join(".usrdata/db"), "real-data")?;
    s.write_txn(&base_txn)?;
    assert!(s.recover_txn().is_err());
    assert_eq!(fs::read_to_string(old.join(".usrdata/db"))?, "real-data");
    remove_path(&old.join(".usrdata"))?;

    // 3. Post-swap crash (dest + old, no stage, data already moved out of old): commits and cleans up old.
    fs::write(dest.join(app.binary()), "v2")?;
    s.write_txn(&base_txn)?;
    s.recover_txn()?;
    assert_eq!(fs::read_to_string(dest.join(app.binary()))?, "v2");
    assert!(!old.exists() && !s.has_pending_txns());
    assert_eq!(s.registry()?.apps[&app.id].version, "2.0.0");

    // 3b. Preparing (dest only, no old/stage) with old marker version 1.0.0 must NOT commit 2.0.0.
    fs::write(dest.join(MANAGED_MARKER), format!("{}\n1.0.0\n", app.id))?;
    s.sync_registry_entry(&app.id, Some("1.0.0"), false)?;
    s.write_txn(&base_txn)?;
    s.recover_txn()?;
    assert_eq!(s.registry()?.apps[&app.id].version, "1.0.0");
    assert!(!s.has_pending_txns());

    // 4. RollingBack crash after stage already removed: does NOT commit target_version.
    fs::write(dest.join(app.binary()), "v1")?;
    s.sync_registry_entry(&app.id, Some("1.0.0"), false)?;
    s.write_txn(&Txn {
        phase: Phase::RollingBack,
        ..base_txn.clone()
    })?;
    s.recover_txn()?;
    assert_eq!(s.registry()?.apps[&app.id].version, "1.0.0");
    assert!(!s.has_pending_txns());

    // 5. Committed keep-data uninstall with no data on disk: finishes deleting old.
    remove_path(&dest.join(".usrdata"))?;
    fs::rename(&dest, &old)?;
    s.write_txn(&Txn {
        target_version: None,
        keep_data: true,
        phase: Phase::Committed,
        ..base_txn.clone()
    })?;
    s.recover_txn()?;
    assert!(!dest.exists() && !old.exists() && !s.has_pending_txns());
    assert!(!s.registry()?.apps.contains_key(&app.id));

    // 5b. Preparing (no dest, no old, no stage): clears journal when root is reachable,
    // refuses when root is missing (e.g. unplugged drive).
    s.write_txn(&base_txn)?;
    s.recover_txn()?;
    assert!(!s.has_pending_txns());
    s.write_txn(&Txn {
        root: home.path().join("missing-drive"),
        ..base_txn.clone()
    })?;
    assert!(s.recover_txn().is_err());
    assert!(s.has_pending_txns());
    Store::clear_txn_file(&s.state().join(Store::txn_rel(&app.id)));

    // 6. Legacy root (apps beside home) recovery works against original root stored in Txn.
    let legacy_old = home.path().join(format!("{OLD_PREFIX}{}", app.folder));
    let legacy_dest = home.path().join(&app.folder);
    fs::create_dir_all(&legacy_old)?;
    fs::write(legacy_old.join(app.binary()), "legacy")?;
    s.write_txn(&Txn {
        root: PathBuf::from(""),
        ..base_txn.clone()
    })?;
    s.recover_txn()?;
    assert_eq!(
        fs::read_to_string(legacy_dest.join(app.binary()))?,
        "legacy"
    );
    assert!(!legacy_old.exists());

    // 7. Per-app journals: installing app B does NOT overwrite app A's pending Committed journal.
    let mut app_b = s.catalog()?.remove(1);
    app_b.id = "other-app".into();
    app_b.folder = "other-app".into();
    fs::create_dir_all(&old)?;
    fs::write(old.join(app.binary()), "old-a")?;
    s.write_txn(&Txn {
        phase: Phase::Committed,
        ..base_txn
    })?;
    // Install app B via swap_in (which writes and clears only txns/other-app.json).
    let (_tb, sb) = make_stage(&root, &[(&app_b.binary(), "vb")])?;
    s.swap_in(&app_b, &sb, "1.0.0", false, false)?;
    assert!(root.join(&app_b.folder).join(app_b.binary()).is_file());
    // App A's journal is still intact until recovery runs and deletes A's old backup.
    assert!(s.state().join(Store::txn_rel(&app.id)).exists());
    s.recover_txn()?;
    assert!(!old.exists() && !s.has_pending_txns());
    Ok(())
}

#[test]
fn multi_entry_data_move_rolls_back_on_error() -> Result<()> {
    let dir = tempdir()?;
    let from = dir.path().join("old");
    let to = dir.path().join("stage");
    fs::create_dir_all(from.join("first"))?;
    fs::write(from.join("first/a"), "one")?;
    fs::create_dir_all(from.join("blocker"))?;
    fs::write(from.join("blocker/nested"), "two")?;
    fs::create_dir_all(&to)?;
    // Blocking file at parent of "blocker/nested" causes create_dir_all to fail after "first" moved.
    fs::write(to.join("blocker"), "not a dir")?;

    let err = move_data(&from, &to, &["first".into(), "blocker/nested".into()]).unwrap_err();
    assert!(!err.rollback_failed);
    // "first" must be rolled back into `from` cleanly.
    assert_eq!(fs::read_to_string(from.join("first/a"))?, "one");
    assert_eq!(fs::read_to_string(from.join("blocker/nested"))?, "two");
    assert!(!to.join("first").exists());
    Ok(())
}

fn which_rustc() -> PathBuf {
    let out = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let root = String::from_utf8(out.stdout).unwrap();
    Path::new(root.trim()).join(format!("bin/rustc{}", std::env::consts::EXE_SUFFIX))
}
