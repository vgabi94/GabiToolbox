use super::*;
use gabi_toolbox_api::{Store, Theme as Pref};
#[test]
fn desktop_views_render_without_system_fonts_or_network() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store {
        home: dir.path().to_path_buf(),
    };
    store.preferences(Pref::Dark, false).unwrap();
    let ctx = Context::default();
    let mut desktop = Desktop::new(&ctx, Toolbox::new(store).unwrap()).unwrap();
    assert!(desktop.job.is_none());
    assert!(matches!(desktop.dialog, Some(Dialog::Folder(None))));
    for scale in [1., 1.5, 2.] {
        for (width, theme) in [(1000., Pref::Dark), (540., Pref::Light)] {
            apply(&ctx, theme);
            for dialog in [
                None,
                Some(Dialog::Folder(None)),
                Some(Dialog::Install(0, false)),
                Some(Dialog::Remove(1, true)),
                Some(Dialog::About),
                Some(Dialog::Agents(Policy::default())),
                Some(Dialog::License),
                Some(Dialog::Notices { font_open: false }),
            ] {
                desktop.dialog = dialog;
                for _ in 0..2 {
                    let mut raw = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 612.))),
                        ..Default::default()
                    };
                    raw.viewports
                        .get_mut(&raw.viewport_id)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    let mut out = ctx.run_ui(raw, |ui| desktop.render(ui));
                    out.textures_delta.clear();
                    assert!(!out.shapes.is_empty());
                }
            }
        }
    }
}
#[test]
fn launcher_update_waits_for_the_user_and_cannot_be_closed_halfway() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store {
        home: dir.path().to_path_buf(),
    };
    store.preferences(Pref::Dark, false).unwrap();
    store.configure(None).unwrap();
    let state = store.state();
    let offer = r#"{"gabi-toolbox":{"version":"99.0.0","package":{"name":"x","size":1,"digest":null},"extra":null}}"#;
    std::fs::write(state.join("releases.json"), offer).unwrap();
    let ctx = Context::default();
    let mut app = Desktop::new(&ctx, Toolbox::new(store).unwrap()).unwrap();
    let show = |app: &mut Desktop, width: f32, events: Vec<Event>| {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 612.))),
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| app.render(ui)).textures_delta.clear();
    };
    let escape = || Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    // An offer alone starts nothing.
    assert_eq!(app.launcher_label(true).unwrap(), "Update to 99.0.0");
    show(&mut app, 1000., vec![]);
    assert!(app.job.is_none() && app.dialog.is_none());
    // Escape means later.
    app.dialog = Some(Dialog::Launcher);
    show(&mut app, 540., vec![]);
    show(&mut app, 540., vec![escape()]);
    assert!(app.job.is_none() && app.dialog.is_none());
    // While it runs, the dialog stays. Afterwards it reports the failure.
    let (tx, rx) = mpsc::channel();
    app.job = Some(Job {
        id: Some(LAUNCHER.into()),
        silent: false,
        is_check: false,
        cancel: Default::default(),
        percent: Default::default(),
        rx,
    });
    app.dialog = Some(Dialog::Launcher);
    show(&mut app, 1000., vec![]);
    show(&mut app, 1000., vec![escape()]);
    assert!(matches!(app.dialog, Some(Dialog::Launcher)));
    tx.send(Err("offline".into())).unwrap();
    app.tick(&ctx);
    assert_eq!(app.launcher_title(), "Update failed");
    assert!(app.error.is_none());
    show(&mut app, 1000., vec![]);
    show(&mut app, 1000., vec![escape()]);
    assert!(app.dialog.is_none() && app.launcher_error.is_none());
    // Another copy, such as the CLI, installed the update.
    std::fs::write(state.join("launcher.json"), "\"99.0.0\"").unwrap();
    app.refresh();
    assert_eq!(app.launcher_label(true).unwrap(), "Restart to update");
    app.dialog = Some(Dialog::Launcher);
    show(&mut app, 540., vec![]);
    assert!(app.dialog.is_some());
}
#[test]
fn new_app_list_reaches_an_open_window() {
    let d = tempfile::tempdir().unwrap();
    let s = Store {
        home: d.path().into(),
    };
    s.preferences(Pref::Dark, false).unwrap();
    let mut app = Desktop::new(&Context::default(), Toolbox::new(s.clone()).unwrap()).unwrap();
    let count = app.rows.len();
    let last = &app.api.apps[count - 1];
    app.dialog = Some(Dialog::Install(count - 1, false));
    // A stored list with a new app in front and the open dialog's app behind it.
    let list = s.state().join("catalog");
    std::fs::create_dir_all(&list).unwrap();
    let json = std::fs::read_to_string(format!(
        "{}/../../catalog/{}.json",
        env!("CARGO_MANIFEST_DIR"),
        last.id
    ))
    .unwrap();
    let mut damaged = last.artwork.clone();
    damaged.truncate(40);
    let new = json
        .replace(&format!("\"{}\"", last.id), "\"aaa\"")
        .replace(
            &format!("\"folder\": \"{}\"", last.folder),
            "\"folder\": \"Aaa\"",
        );
    std::fs::write(list.join("aaa.json"), new).unwrap();
    std::fs::write(list.join("aaa.png"), damaged).unwrap();
    std::fs::write(list.join(format!("{}.json", last.id)), json).unwrap();
    std::fs::write(list.join(format!("{}.png", last.id)), &last.artwork).unwrap();
    let id = last.id.clone();
    app.refresh();
    let shown: Vec<_> = app.rows.iter().map(|r| r.id.clone()).collect();
    assert_eq!(shown, ["aaa".to_owned(), id]);
    assert_eq!(app.art.len(), 2);
    assert!(matches!(app.dialog, Some(Dialog::Install(1, false))));
}
#[test]
fn cli_settings_visible_in_running_desktop() {
    let d = tempfile::tempdir().unwrap();
    let s = Store {
        home: d.path().into(),
    };
    s.preferences(Pref::Light, false).unwrap();
    let mut app = Desktop::new(&Context::default(), Toolbox::new(s.clone()).unwrap()).unwrap();
    s.edit_policy(|p| p.enabled = false).unwrap();
    app.agents();
    assert!(matches!(
        app.dialog,
        Some(Dialog::Agents(Policy { enabled: false, .. }))
    ));
    let root = s.home.join("custom");
    s.configure(Some(&root)).unwrap();
    app.refresh();
    assert_eq!(app.root, root);
}

#[test]
fn window_edges_resize_and_content_does_not() {
    use ResizeDirection::*;
    let window = Rect::from_min_size(Pos2::ZERO, vec2(1000., 612.));
    for (x, y, edge) in [
        (2., 300., Some(West)),
        (998., 300., Some(East)),
        (500., 2., Some(North)),
        (500., 610., Some(South)),
        (3., 10., Some(NorthWest)),
        (990., 3., Some(NorthEast)),
        (10., 610., Some(SouthWest)),
        (998., 605., Some(SouthEast)),
        (12., 12., None),
        (500., 300., None),
        (-1., 300., None),
    ] {
        assert_eq!(resize_edge(window, pos2(x, y)), edge, "{x}, {y}");
    }
}

#[test]
fn drawn_controls_answer_mouse_and_keyboard() {
    // One control per row, so row `n` is clicked at y = 40 n + 20.
    fn frame(ctx: &Context, events: Vec<Event>, on: &mut [bool; 3], clicks: &mut usize) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 400.))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let mut row = |n: usize, add: &mut dyn FnMut(&mut Ui)| {
                let rect = Rect::from_min_size(pos2(0., 40. * n as f32 + 8.), vec2(400., 80.));
                ui.scope_builder(UiBuilder::new().id_salt(n).max_rect(rect), add);
            };
            let font = FontId::proportional(15.);
            row(0, &mut |ui| {
                controls::check(ui, &mut on[0], "Check", font.clone());
            });
            row(1, &mut |ui| {
                controls::switch(ui, &mut on[1], "Switch");
            });
            row(2, &mut |ui| {
                ui.disable();
                controls::check(ui, &mut on[2], "Disabled", font.clone());
            });
            row(3, &mut |ui| {
                *clicks += controls::choice(ui, false, "Title", "Detail").clicked() as usize;
            });
        });
        out.textures_delta.clear();
    }
    let dir = tempfile::tempdir().unwrap();
    let store = Store {
        home: dir.path().to_path_buf(),
    };
    store.preferences(Pref::Dark, false).unwrap();
    let ctx = Context::default();
    // Installs the fonts and theme that the controls use.
    let _desktop = Desktop::new(&ctx, Toolbox::new(store).unwrap()).unwrap();
    let (mut on, mut clicks) = ([false; 3], 0);
    frame(&ctx, vec![], &mut on, &mut clicks);
    for n in 0..4 {
        let pos = pos2(12., 40. * n as f32 + 20.);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for event in [Event::PointerMoved(pos), button(true), button(false)] {
            frame(&ctx, vec![event], &mut on, &mut clicks);
        }
    }
    assert_eq!((on, clicks), ([true, true, false], 1));
    // Tab moves to the first control, Space toggles it back.
    for key in [Key::Tab, Key::Space] {
        let event = Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, vec![event], &mut on, &mut clicks);
        frame(&ctx, vec![], &mut on, &mut clicks);
    }
    assert_eq!((on, clicks), ([false, true, false], 1));
}

#[test]
fn offline_startup_check_stays_quiet_and_clears_only_after_check() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store {
        home: dir.path().to_path_buf(),
    };
    store.preferences(Pref::Dark, false).unwrap();
    store.configure(None).unwrap();
    let ctx = Context::default();
    let mut app = Desktop::new(&ctx, Toolbox::new(store).unwrap()).unwrap();

    // Silent startup failure stays out of the error banner and shows in Settings.
    let (tx, rx) = mpsc::channel();
    app.job = Some(Job {
        id: None,
        silent: true,
        is_check: true,
        cancel: Default::default(),
        percent: Default::default(),
        rx,
    });
    tx.send(Err(
        "Couldn't reach GitHub. Check your internet connection and try again.".into(),
    ))
    .unwrap();
    app.tick(&ctx);
    assert!(app.error.is_none());
    assert!(app.launcher_status().contains("Couldn't reach GitHub"));

    // Completing a non-check job (like Open) does NOT clear the startup check note.
    let (tx, rx) = mpsc::channel();
    app.job = Some(Job {
        id: None,
        silent: false,
        is_check: false,
        cancel: Default::default(),
        percent: Default::default(),
        rx,
    });
    tx.send(Ok(())).unwrap();
    app.tick(&ctx);
    assert!(app.launcher_status().contains("Couldn't reach GitHub"));

    // A successful check clears the startup check note.
    let (tx, rx) = mpsc::channel();
    app.job = Some(Job {
        id: None,
        silent: false,
        is_check: true,
        cancel: Default::default(),
        percent: Default::default(),
        rx,
    });
    tx.send(Ok(())).unwrap();
    app.tick(&ctx);
    assert!(!app.launcher_status().contains("Couldn't reach GitHub"));

    // A stale-release failure switches Retry to Action::Check(None).
    let (tx, rx) = mpsc::channel();
    app.retry = Some(Action::Update("musicspin".into(), None));
    app.job = Some(Job {
        id: Some("musicspin".into()),
        silent: false,
        is_check: false,
        cancel: Default::default(),
        percent: Default::default(),
        rx,
    });
    tx.send(Err(
        "The release metadata changed. Check for updates and try again.".into(),
    ))
    .unwrap();
    app.tick(&ctx);
    assert!(matches!(app.retry, Some(Action::Check(None))));
}

#[test]
fn app_grid_wraps_at_three_columns_max() {
    assert_eq!(grid_cols(2000., 4), 3);
    assert_eq!(grid_cols(2000., 10), 3);
    assert_eq!(grid_cols(2000., 2), 2);
    assert_eq!(grid_cols(600., 4), 2);
    assert_eq!(grid_cols(400., 4), 1);
}
