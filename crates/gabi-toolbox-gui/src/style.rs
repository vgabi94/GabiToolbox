use eframe::egui::*;
use gabi_toolbox_api::Theme as Preference;
pub const LOGO: &[u8] = include_bytes!("../../../assets/toolbox.png");
pub const MINT: Color32 = Color32::from_rgb(111, 227, 192);
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("SemiBold".into()))
}
pub fn apply(ctx: &Context, theme: Preference) {
    ctx.set_theme(match theme {
        Preference::Dark => ThemePreference::Dark,
        Preference::Light => ThemePreference::Light,
        Preference::System => ThemePreference::System,
    })
}
pub fn setup(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    let fallback = defs.families[&FontFamily::Proportional].clone();
    for (style, bytes) in [
        (
            "Regular",
            include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf").as_slice(),
        ),
        (
            "Medium",
            include_bytes!("../../../assets/fonts/IBMPlexSans-Medium.ttf").as_slice(),
        ),
        (
            "SemiBold",
            include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf").as_slice(),
        ),
        (
            "Bold",
            include_bytes!("../../../assets/fonts/IBMPlexSans-Bold.ttf").as_slice(),
        ),
    ] {
        defs.font_data
            .insert(style.into(), FontData::from_static(bytes).into());
        let family = if style == "Regular" {
            FontFamily::Proportional
        } else {
            FontFamily::Name(style.into())
        };
        let mut names = vec![style.into()];
        names.extend(fallback.clone());
        defs.families.insert(family, names);
    }
    defs.families.insert(
        FontFamily::Monospace,
        defs.families[&FontFamily::Proportional].clone(),
    );
    ctx.set_fonts(defs);
    for theme in [Theme::Light, Theme::Dark] {
        ctx.style_mut_of(theme, |s| {
            let color = |dark: u32, light: u32| {
                let [_, r, g, b] = if theme == Theme::Dark { dark } else { light }.to_be_bytes();
                Color32::from_rgb(r, g, b)
            };
            s.text_styles.extend([
                (TextStyle::Small, FontId::proportional(14.)),
                (TextStyle::Body, FontId::proportional(15.)),
                (TextStyle::Button, semibold(15.)),
                (TextStyle::Heading, semibold(22.)),
            ]);
            s.spacing.button_padding = vec2(14., 6.);
            s.spacing.item_spacing = vec2(10., 9.);
            s.spacing.interact_size.y = 38.;
            // Scrollbars take their own space, so they never cover content.
            s.spacing.scroll = style::ScrollStyle {
                bar_width: 6.,
                bar_inner_margin: 10.,
                handle_min_length: 32.,
                ..style::ScrollStyle::solid()
            };
            let v = &mut s.visuals;
            v.panel_fill = color(0x10131A, 0xF0F3F8);
            v.window_fill = color(0x1B202B, 0xFFFFFF);
            v.extreme_bg_color = v.panel_fill;
            let text = color(0xF1F2F4, 0x1B1D22);
            let border = color(0x2A303D, 0xD7DDE6);
            let accent = color(0x6FE3C0, 0x006954);
            v.window_stroke = Stroke::new(1., border);
            v.hyperlink_color = accent;
            v.weak_text_color = Some(color(0xB2BCCD, 0x525E71));
            v.error_fg_color = color(0xFF9385, 0xAE2621);
            v.selection.bg_fill = color(0x257561, 0xC6F9ED);
            let w = &mut v.widgets;
            for (item, fill) in [
                (&mut w.noninteractive, v.window_fill),
                (&mut w.inactive, color(0x2C3342, 0xE2E8F0)),
                (&mut w.hovered, color(0x404C61, 0xCDD8E8)),
                (&mut w.active, color(0x48576C, 0xB8C6D9)),
                (&mut w.open, color(0x364359, 0xD4DEEC)),
            ] {
                item.weak_bg_fill = fill;
                item.bg_fill = fill;
                item.fg_stroke = Stroke::new(1.6, text);
                item.bg_stroke = Stroke::new(1., border);
                item.corner_radius = 9.into();
            }
        });
    }
}
pub fn texture(ctx: &Context, id: &str, bytes: &[u8]) -> TextureHandle {
    // Pictures of new apps are downloaded. A damaged one leaves its card plain.
    let img = image::load_from_memory(bytes)
        .map(|i| i.into_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::from_pixel(1, 1, image::Rgba([44, 51, 66, 255])));
    ctx.load_texture(
        id,
        ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        ),
        TextureOptions::LINEAR,
    )
}
pub fn tick(p: &Painter, mid: Pos2, color: Color32) {
    let path = [(-5., 0.5), (-1.5, 4.), (5., -3.5)].map(|(x, y)| mid + vec2(x, y));
    p.add(Shape::line(path.to_vec(), Stroke::new(1.9, color)));
}
#[derive(Clone, Copy)]
pub enum Icon {
    Check,
    Install,
    Open,
    Update,
    Trash,
    Gear,
    Folder,
    About,
    Terminal,
    External,
    Back,
    Copy,
    Close,
    More,
    Min,
    Max,
    Book,
    List,
    Tick,
}
impl Icon {
    pub fn atom(self) -> Atom<'static> {
        Atom::paint(Vec2::splat(20.), move |ui, a| {
            let p = ui.painter();
            let c = ui
                .visuals()
                .override_text_color
                .unwrap_or(a.fallback_text_color);
            let mid = a.rect.center();
            let at = |x, y| mid + vec2(x, y);
            let pen = Stroke::new(1.7, c);
            let line = |pts: &[(f32, f32)]| {
                let path: Vec<_> = pts.iter().map(|&(x, y)| at(x, y)).collect();
                for pt in &path {
                    p.circle_filled(*pt, 0.82, c);
                }
                p.add(Shape::line(path, pen));
            };
            let rect = |x, y, w, h| {
                p.rect_stroke(
                    Rect::from_min_size(at(x, y), vec2(w, h)),
                    2,
                    pen,
                    StrokeKind::Inside,
                );
            };
            match self {
                Self::Check => {
                    p.add(Shape::line(
                        (0..=30)
                            .map(|i| mid + Vec2::angled(0.3 + i as f32 * 0.17) * 7.2)
                            .collect(),
                        pen,
                    ));
                    line(&[(2., -3.), (7., -3.), (7., -8.)]);
                }
                Self::Open => {
                    p.add(Shape::convex_polygon(
                        vec![at(-5., -7.), at(7., 0.), at(-5., 7.)],
                        c,
                        Stroke::NONE,
                    ));
                }
                Self::Install | Self::Update => {
                    line(&[(0., -7.), (0., 2.)]);
                    line(&[(-4., -2.), (0., 2.), (4., -2.)]);
                    if matches!(self, Self::Install) {
                        line(&[(-7., 3.), (-7., 7.), (7., 7.), (7., 3.)])
                    } else {
                        line(&[(-6., 7.), (6., 7.)])
                    }
                }
                Self::Trash => {
                    line(&[(-7., -5.), (7., -5.)]);
                    line(&[(-5., -5.), (-4., 7.), (4., 7.), (5., -5.)]);
                    line(&[(-2., -7.), (2., -7.)]);
                    for x in [-1.6, 1.6] {
                        line(&[(x, -2.), (x, 4.)]);
                    }
                }
                Self::Gear => {
                    p.add(Shape::closed_line(
                        (0..32)
                            .map(|i| {
                                mid + Vec2::angled((i as f32 + 0.5) * std::f32::consts::TAU / 32.)
                                    * if i % 4 == 0 || i % 4 == 3 { 8.4 } else { 6.5 }
                            })
                            .collect(),
                        pen,
                    ));
                    p.circle_stroke(mid, 3., pen);
                }
                Self::Folder => line(&[
                    (-8., -6.),
                    (-3., -6.),
                    (0., -3.),
                    (8., -3.),
                    (8., 6.),
                    (-8., 6.),
                    (-8., -6.),
                ]),
                Self::About => {
                    p.circle_stroke(mid, 8., pen);
                    p.circle_filled(at(0., -3.5), 1., c);
                    line(&[(0., 0.), (0., 4.)])
                }
                Self::Terminal => {
                    line(&[(-7., -5.), (-2., 0.), (-7., 5.)]);
                    line(&[(1., 5.), (7., 5.)])
                }
                Self::External => {
                    line(&[(-2., -6.), (-7., -6.), (-7., 7.), (6., 7.), (6., 2.)]);
                    line(&[(-1., 1.), (7., -7.)]);
                    line(&[(1., -7.), (7., -7.), (7., -1.)])
                }
                Self::Back => {
                    line(&[(-7., 0.), (7., 0.)]);
                    line(&[(-1., -6.), (-7., 0.), (-1., 6.)])
                }
                Self::Copy => {
                    rect(-3., -3., 11., 11.);
                    line(&[(-6., 2.), (-8., 2.), (-8., -8.), (2., -8.), (2., -6.)])
                }
                Self::Close => {
                    line(&[(-5., -5.), (5., 5.)]);
                    line(&[(-5., 5.), (5., -5.)])
                }
                Self::More => {
                    for x in [-6., 0., 6.] {
                        p.circle_filled(at(x, 0.), 1.6, c);
                    }
                }
                Self::Tick => tick(p, mid, c),
                Self::Min => line(&[(-5., 0.), (5., 0.)]),
                Self::Max => rect(-6., -6., 12., 12.),
                Self::Book => {
                    line(&[
                        (-8., -6.),
                        (0., -4.),
                        (8., -6.),
                        (8., 6.),
                        (0., 8.),
                        (-8., 6.),
                        (-8., -6.),
                    ]);
                    line(&[(0., -4.), (0., 8.)])
                }
                Self::List => {
                    for y in [-5., 0., 5.] {
                        line(&[(-3., y), (7., y)]);
                        p.circle_filled(at(-7., y), 1., c);
                    }
                }
            }
        })
    }
}
pub fn button_text(label: &str) -> RichText {
    RichText::new(label).font(semibold(15.))
}
pub fn action(ui: &mut Ui, ic: Icon, label: &str) -> bool {
    let b = Button::new((ic.atom(), button_text(label))).stroke(Stroke::NONE);
    ui.add(b).clicked()
}
pub fn primary(ui: &mut Ui, ic: Option<Icon>, label: &str) -> bool {
    let (col, fg) = if matches!(ic, Some(Icon::Trash)) {
        (Color32::from_rgb(199, 55, 49), Color32::WHITE)
    } else {
        (MINT, Color32::from_rgb(9, 42, 37))
    };
    ui.scope(|ui| {
        ui.visuals_mut().override_text_color = Some(fg);
        let text = button_text(label).color(fg);
        let button = match ic {
            Some(ic) => Button::new((ic.atom(), text)),
            None => Button::new(text),
        };
        ui.add(button.stroke(Stroke::NONE).fill(col)).clicked()
    })
    .inner
}
/// Room that a button with an icon and this label takes in a row.
pub fn button_width(ui: &Ui, label: &str) -> f32 {
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), semibold(15.), MINT);
    let s = ui.spacing();
    text.size().x + 20. + s.icon_spacing + 2. * s.button_padding.x + s.item_spacing.x
}
/// A plain button with its icon and label in the accent color.
pub fn accent(ui: &mut Ui, ic: Icon, label: &str) -> Response {
    ui.scope(|ui| {
        let color = ui.visuals().hyperlink_color;
        ui.visuals_mut().override_text_color = Some(color);
        let text = button_text(label).color(color);
        ui.add(Button::new((ic.atom(), text)).stroke(Stroke::NONE))
    })
    .inner
}
pub fn small(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(5., 4.);
            ui.spacing_mut().interact_size = vec2(32., 30.);
            if matches!(icon, Icon::More) {
                ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                ui.add(
                    Button::new(icon.atom())
                        .fill(Color32::from_black_alpha(130))
                        .stroke(Stroke::NONE),
                )
            } else {
                ui.add(Button::new(icon.atom()).frame_when_inactive(false))
            }
        })
        .inner;
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    r.on_hover_text(label)
}
