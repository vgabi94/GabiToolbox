//! Controls drawn to match the design where egui's own are too faint or too plain.
use super::*;

const ON_INK: Color32 = Color32::from_rgb(9, 42, 37);

fn focus_ring(ui: &Ui, r: &Response, rect: Rect, radius: f32) {
    if r.has_focus() {
        let stroke = Stroke::new(2., ui.visuals().hyperlink_color);
        ui.painter()
            .rect_stroke(rect.expand(3.), radius + 3., stroke, StrokeKind::Outside);
    }
}
fn toggled(on: &mut bool, r: &mut Response) {
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
}
/// One line of text that ends in "…" when it does not fit.
pub fn one_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}
pub fn check(ui: &mut Ui, on: &mut bool, label: &str, font: FontId) -> Response {
    const TEXT: f32 = 32.;
    let color = ui.visuals().text_color();
    let width = (ui.available_width() - TEXT).max(40.);
    let galley = ui.painter().layout(label.to_owned(), font, color, width);
    let size = vec2(TEXT + galley.size().x, galley.size().y.max(24.));
    let (rect, mut r) = ui.allocate_exact_size(size, Sense::click());
    toggled(on, &mut r);
    let on = *on;
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), on, label));
    let square = Rect::from_center_size(rect.left_center() + vec2(10., 0.), Vec2::splat(20.));
    if on {
        ui.painter().rect_filled(square, 5., MINT);
        tick(ui.painter(), square.center(), ON_INK);
    } else {
        let v = ui.visuals();
        let ink = if r.hovered() {
            v.text_color()
        } else {
            v.weak_text_color()
        };
        ui.painter()
            .rect_stroke(square, 5., Stroke::new(1.2, ink), StrokeKind::Inside);
    }
    focus_ring(ui, &r, square, 5.);
    let at = pos2(rect.left() + TEXT, rect.center().y - galley.size().y / 2.);
    ui.painter().galley(at, galley, color);
    r.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(44., 24.), Sense::click());
    toggled(on, &mut r);
    let on = *on;
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), on, label));
    let slide = ui.ctx().animate_bool_responsive(r.id, on);
    let knob = pos2(
        lerp(rect.left() + 12. ..=rect.right() - 12., slide),
        rect.center().y,
    );
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 12., MINT);
        p.circle_filled(knob, 8., ON_INK);
    } else {
        let v = ui.visuals();
        p.rect_filled(rect, 12., v.widgets.inactive.bg_fill);
        let ring = Stroke::new(1.2, v.weak_text_color());
        p.rect_stroke(rect, 12., ring, StrokeKind::Inside);
        p.circle_filled(knob, 7., v.weak_text_color());
    }
    focus_ring(ui, &r, rect, 12.);
    r.on_hover_cursor(CursorIcon::PointingHand)
}
/// A large card that acts as a radio button.
pub fn choice(ui: &mut Ui, on: bool, title: &str, detail: &str) -> Response {
    const TEXT: f32 = 52.;
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 76.), Sense::click());
    r.widget_info(|| {
        let label = format!("{title}. {detail}");
        WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, label)
    });
    let v = ui.visuals();
    let (accent, muted) = (v.hyperlink_color, v.weak_text_color());
    let border = if on {
        Stroke::new(1.2, accent)
    } else if r.hovered() {
        Stroke::new(1., muted)
    } else {
        v.window_stroke
    };
    let p = ui.painter();
    p.rect(rect, 10., v.panel_fill, border, StrokeKind::Inside);
    let dot = rect.left_center() + vec2(27., -1.);
    p.circle_stroke(dot, 8.4, Stroke::new(1.3, if on { accent } else { muted }));
    if on {
        p.circle_filled(dot, 5., accent);
    }
    let width = rect.width() - TEXT - 16.;
    let at = rect.min + vec2(TEXT, 14.);
    let line = one_line(ui, title, semibold(15.), v.text_color(), width);
    p.galley(at, line, muted);
    let line = one_line(ui, detail, FontId::proportional(15.), muted, width);
    p.galley(at + vec2(0., 26.), line, muted);
    focus_ring(ui, &r, rect, 10.);
    r.on_hover_cursor(CursorIcon::PointingHand)
}
/// A titled command in a box with a copy button.
pub fn command(ui: &mut Ui, title: &str, line: &str) {
    ui.label(RichText::new(title).font(semibold(14.)));
    ui.add_space(9.);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::hover());
    ui.painter().rect_filled(rect, 8., ui.visuals().panel_fill);
    let inner = rect.shrink2(vec2(14., 0.));
    let layout = Layout::right_to_left(Align::Center);
    ui.scope_builder(UiBuilder::new().max_rect(inner).layout(layout), |ui| {
        if small(ui, Icon::Copy, &format!("Copy {line}")).clicked() {
            ui.ctx().copy_text(line.to_owned())
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(Label::new(line).truncate())
        });
    });
}
/// A component and its license, with a line underneath.
pub fn notice(ui: &mut Ui, name: &str, license: &str, open: Option<bool>) -> Response {
    let sense = if open.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let width = ui.available_width();
    let (ink, muted) = (ui.visuals().text_color(), ui.visuals().weak_text_color());
    let chevron = if open.is_some() { 32. } else { 0. };
    let mut job = text::LayoutJob::simple(
        license.to_owned(),
        FontId::proportional(15.),
        muted,
        width * 0.5 - chevron,
    );
    job.halign = Align::RIGHT;
    let license_text = ui.painter().layout_job(job);
    let name_text = ui
        .painter()
        .layout(name.to_owned(), semibold(15.), ink, width * 0.47);
    let height = license_text.size().y.max(name_text.size().y) + 30.;
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), sense);
    r.widget_info(|| {
        let role = if open.is_some() {
            Role::Button
        } else {
            Role::Label
        };
        WidgetInfo::labeled(role, ui.is_enabled(), format!("{name}, {license}"))
    });
    let p = ui.painter();
    let mid = rect.center().y;
    let at = pos2(rect.left(), mid - name_text.size().y / 2.);
    p.galley(at, name_text, ink);
    let at = pos2(rect.right() - chevron, mid - license_text.size().y / 2.);
    p.galley(at, license_text, muted);
    if let Some(open) = open {
        let c = pos2(rect.right() - 10., mid);
        let points = if open {
            vec![c + vec2(-5., -2.5), c + vec2(0., 2.5), c + vec2(5., -2.5)]
        } else {
            vec![c + vec2(-2.5, -5.), c + vec2(2.5, 0.), c + vec2(-2.5, 5.)]
        };
        p.add(Shape::line(points, Stroke::new(1.7, muted)));
    }
    p.hline(rect.x_range(), rect.bottom(), ui.visuals().window_stroke);
    focus_ring(ui, &r, rect.shrink(4.), 4.);
    if open.is_some() {
        r.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        r
    }
}
/// Right-aligned row of dialog buttons. Add the main action first.
pub fn buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), 38.);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add);
}
/// Centers a row whose width is only known after it has been laid out.
pub fn centered_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with("centered row");
    let known = ui.data(|d| d.get_temp::<f32>(id));
    ui.horizontal(|ui| {
        let free = ui.available_width() - known.unwrap_or(0.);
        ui.add_space((free / 2.).max(0.));
        let width = ui.scope(add).response.rect.width();
        if known != Some(width) {
            ui.data_mut(|d| d.insert_temp(id, width));
            ui.ctx().request_repaint();
        }
    });
}
