//! Development-only capture of the actual rendered frame, before the GL buffer swap.
use super::*;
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
            _ => (),
        },
        // Late enough for dialogs to settle and finish fading in.
        40 => {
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
        _ => (),
    }
    ctx.request_repaint();
}
