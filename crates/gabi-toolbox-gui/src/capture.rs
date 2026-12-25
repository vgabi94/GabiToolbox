//! Development-only capture of the actual rendered frame, before the GL buffer swap.
use super::*;
use gabi_toolbox_api::VERSION;
fn pretend(app: &mut Desktop, state: &str) {
    let json =
        r#"{"version":"0.2.0","package":{"name":"","size":7600000,"digest":null},"extra":null}"#;
    app.launcher.latest = serde_json::from_str(json).ok();
    app.launcher.update_available = state != "updated";
    app.launcher.restart_required = state == "updated";
    if state == "updated" {
        app.launcher.installed = "0.2.0".into()
    }
    if state == "failed" {
        app.launcher_error = Some("Download interrupted: connection reset".into())
    }
    if state == "updating" {
        let (tx, rx) = mpsc::channel();
        std::mem::forget(tx);
        app.job = Some(Job {
            id: Some(LAUNCHER.into()),
            silent: false,
            is_check: false,
            cancel: Default::default(),
            percent: Arc::new(AtomicU64::new(42)),
            rx,
        });
    }
    if state != "pill" {
        app.dialog = Some(Dialog::Launcher)
    }
}
pub fn frame(app: &mut Desktop, ctx: &Context) {
    let Ok(out) = std::env::var("TOOLBOX_CAPTURE") else {
        return;
    };
    // TOOLBOX_SIZE is "width x height" in points, for example 540x480.
    if ctx.cumulative_frame_nr() == 0
        && let Ok(size) = std::env::var("TOOLBOX_SIZE")
        && let Some((w, h)) = size.split_once('x')
    {
        let size = vec2(w.parse().unwrap(), h.parse().unwrap());
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
    }
    // Runs a real update from the TOOLBOX_HOST server, then hands over to the new version.
    if std::env::var("TOOLBOX_SCREEN").as_deref() == Ok("selfupdate") {
        let frame = ctx.cumulative_frame_nr();
        if frame == 0 && !app.launcher.restart_required {
            app.job = None;
            app.start(Action::UpdateLauncher(None));
            app.dialog = Some(Dialog::Launcher);
        }
        if frame > 0 && app.job.is_none() {
            let report = format!(
                "{VERSION} -> {} restart={} error={:?}
",
                app.launcher.installed, app.launcher.restart_required, app.launcher_error
            );
            let file = std::fs::File::options().create(true).append(true).open(out);
            std::io::Write::write_all(&mut file.unwrap(), report.as_bytes()).unwrap();
            if app.launcher.restart_required {
                app.api.store.restart_launcher().unwrap();
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint();
        return;
    }
    // Seconds to wait, to capture what the window picks up while it is open.
    if ctx.cumulative_frame_nr() == 39
        && let Ok(wait) = std::env::var("TOOLBOX_CAPTURE_DELAY")
        && ctx.input(|i| i.time) < wait.parse().unwrap()
    {
        std::thread::sleep(Duration::from_secs_f32(wait.parse().unwrap()));
    }
    match ctx.cumulative_frame_nr() {
        0 => match std::env::var("TOOLBOX_SCREEN").as_deref() {
            Ok("first") => app.dialog = Some(Dialog::Folder(None)),
            Ok("install") => app.dialog = Some(Dialog::Install(2, true)),
            Ok("light") => apply(ctx, gabi_toolbox_api::Theme::Light),
            Ok("license") => app.dialog = Some(Dialog::License),
            Ok("notices") => app.dialog = Some(Dialog::Notices { font_open: false }),
            Ok("about") => app.dialog = Some(Dialog::About),
            Ok("settings") => app.preferences = true,
            Ok("agents") => app.agents(),
            Ok("remove") => app.dialog = Some(Dialog::Remove(0, true)),
            Ok("delete") => app.dialog = Some(Dialog::Remove(0, false)),
            // These show a made-up release, whatever GitHub says.
            Ok(state @ ("update" | "updating" | "updated" | "failed" | "pill")) => {
                pretend(app, state)
            }
            _ => (),
        },
        // Late enough for dialogs to settle and finish fading in.
        50 => {
            let handle = ctx.clone();
            ctx.request_screenshot(move |pixels| {
                let bytes: Vec<_> = pixels.pixels().iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(
                    out,
                    &bytes,
                    pixels.width() as u32,
                    pixels.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                handle.send_viewport_cmd(ViewportCommand::Close);
            });
        }
        // A pretend update would block closing.
        60.. => {
            app.job = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        _ => (),
    }
    ctx.request_repaint();
}
