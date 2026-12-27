#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[cfg(feature = "capture")]
mod capture;
mod controls;
mod dialogs;
mod launcher;
mod style;
use eframe::egui::{self, viewport::ResizeDirection, *};
use gabi_toolbox_api::{Action, LAUNCHER, Launcher, Policy, Settings, Status, TITLE, Toolbox};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use style::*;

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(eframe::icon_data::from_png_bytes(LOGO).unwrap())
            .with_inner_size([1000., 612.])
            .with_min_inner_size([540., 480.])
            .with_decorations(false),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        opts,
        Box::new(|cc| {
            #[cfg(windows)]
            crisp_window(cc);
            Ok(Box::new(Desktop::new(&cc.egui_ctx, Toolbox::portable()?)?))
        }),
    )
}
/// winit fakes the shadow of a borderless window by pushing the client area 1 px below the
/// window. Windows then squeezes each frame to fit, which blurs all text until the window is
/// maximized. Rounded corners bring their own system shadow, so the workaround can go.
#[cfg(windows)]
fn crisp_window(cc: &eframe::CreationContext<'_>) {
    use winit::platform::windows::{CornerPreference, WindowExtWindows};
    if let Some(window) = cc.winit_window() {
        window.set_undecorated_shadow(false);
        window.set_corner_preference(CornerPreference::Round);
    }
}
/// The window has no system frame, so its edges start a resize themselves.
fn resize_edge(window: Rect, pos: Pos2) -> Option<ResizeDirection> {
    const GRIP: f32 = 6.;
    const CORNER: f32 = 14.;
    if !window.contains(pos) {
        return None;
    }
    let (left, right) = (pos.x - window.left(), window.right() - pos.x);
    let (top, bottom) = (pos.y - window.top(), window.bottom() - pos.y);
    if left.min(right).min(top).min(bottom) > GRIP {
        return None;
    }
    use ResizeDirection::*;
    Some(
        match (left < CORNER, right < CORNER, top < CORNER, bottom < CORNER) {
            (true, _, true, _) => NorthWest,
            (true, _, _, true) => SouthWest,
            (_, true, true, _) => NorthEast,
            (_, true, _, true) => SouthEast,
            (true, ..) => West,
            (_, true, ..) => East,
            (_, _, true, _) => North,
            _ => South,
        },
    )
}
fn resize_cursor(edge: ResizeDirection) -> CursorIcon {
    match edge {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}
/// Space between the window edge and its content.
const MARGIN: f32 = 36.;
/// Strip at the window edge that holds the scrollbar, clear of the content.
const GUTTER: i8 = 8;
const CARD_GAP: f32 = 20.;
const CARD_MIN: f32 = 284.;
const CARD_MAX: f32 = 400.;
const MAX_COLS: usize = 3;
const SETTINGS_MAX: f32 = 928.;

fn grid_cols(available_width: f32, count: usize) -> usize {
    (((available_width + CARD_GAP) / (CARD_MIN + CARD_GAP))
        .floor()
        .max(1.) as usize)
        .min(count.max(1))
        .min(MAX_COLS)
}
/// Banner artwork is drawn at 296 x 128 and keeps that shape at every card width.
const ART_RATIO: f32 = 128. / 296.;
enum Dialog {
    Folder(Option<PathBuf>),
    Install(usize, bool),
    Remove(usize, bool),
    Agents(Policy),
    About,
    License,
    Notices { font_open: bool },
    Launcher,
}
struct Job {
    id: Option<String>,
    silent: bool,
    is_check: bool,
    cancel: Arc<AtomicBool>,
    percent: Arc<AtomicU64>,
    rx: mpsc::Receiver<Result<(), String>>,
}
struct Desktop {
    ctx: Context,
    /// Tells when the app list in use was stored.
    stamp: Option<std::time::SystemTime>,
    api: Arc<Toolbox>,
    rows: Vec<Status>,
    launcher: Launcher,
    /// Why the last launcher update did not work.
    launcher_error: Option<String>,
    /// Quiet note shown in Settings when an automatic startup check fails (e.g. offline).
    startup_check_error: Option<String>,
    art: Vec<TextureHandle>,
    logo: TextureHandle,
    settings: Settings,
    root: PathBuf,
    preferences: bool,
    dialog: Option<Dialog>,
    job: Option<Job>,
    error: Option<String>,
    last: Instant,
    retry: Option<Action>,
}
impl Desktop {
    fn new(ctx: &Context, tb: Toolbox) -> anyhow::Result<Self> {
        setup(ctx);
        let settings = tb.store.settings()?;
        apply(ctx, settings.theme);
        let root = tb.store.root()?;
        let rows = tb.list()?;
        let launcher = tb.store.launcher()?;
        let art = artworks(ctx, &tb);
        let mut this = Self {
            ctx: ctx.clone(),
            stamp: tb.store.catalog_stamp(),
            art,
            rows,
            launcher,
            launcher_error: None,
            startup_check_error: None,
            root,
            logo: texture(ctx, "logo", LOGO),
            preferences: false,
            job: None,
            dialog: (!settings.configured).then(|| Dialog::Folder(settings.root.clone())),
            settings,
            api: Arc::new(tb),
            error: None,
            last: Instant::now(),
            retry: None,
        };
        let store = this.api.store.clone();
        std::thread::spawn(move || {
            // Leave a version that is being replaced a moment to exit.
            std::thread::sleep(Duration::from_secs(3));
            store.clean_launcher_update();
        });
        if this.settings.check_on_startup {
            this.run_job(Action::Check(None), true);
        }
        Ok(this)
    }
    fn start(&mut self, op: Action) {
        self.run_job(op, false);
    }
    fn run_job(&mut self, op: Action, silent: bool) {
        if self.job.is_some() {
            if !silent {
                self.error = Some("Another operation is in progress.".into());
            }
            return;
        }
        if !silent {
            self.error = None;
            self.launcher_error = None;
            if matches!(op, Action::Check(_)) {
                self.startup_check_error = None;
            }
        }
        let id = match &op {
            Action::UpdateLauncher(_) => Some(LAUNCHER.to_owned()),
            Action::Install(s, ..) | Action::Update(s, _) | Action::Uninstall(s, _) => {
                Some(s.clone())
            }
            _ => None,
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(AtomicU64::new(0));
        let is_check = matches!(op, Action::Check(_));
        self.job = Some(Job {
            id,
            silent,
            is_check,
            cancel: cancel.clone(),
            percent: percent.clone(),
            rx,
        });
        let api = self.api.clone();
        self.retry = if silent {
            None
        } else {
            match op {
                Action::Install(..) | Action::Update(..) | Action::Check(_) => Some(op.clone()),
                _ => None,
            }
        };
        std::thread::spawn(move || {
            let result = api.execute(op, &mut |n, total| {
                anyhow::ensure!(!cancel.load(Ordering::Relaxed), "Download canceled.");
                percent.store(n * 100 / total.max(1), Ordering::Relaxed);
                Ok(())
            });
            let _ = tx.send(result.map(|_| ()).map_err(|e| format!("{e:#}")));
        });
    }
    /// Rows, artwork and apps share their order, so they are only replaced together.
    fn reload(&mut self) -> anyhow::Result<()> {
        let stamp = self.api.store.catalog_stamp();
        let tb = Toolbox::new(self.api.store.clone())?;
        let rows = tb.list()?;
        if let Some(Dialog::Install(i, _) | Dialog::Remove(i, _)) = &mut self.dialog {
            let id = &self.rows[*i].id;
            match rows.iter().position(|r| r.id == *id) {
                Some(at) => *i = at,
                None => self.dialog = None,
            }
        }
        self.art = artworks(&self.ctx, &tb);
        self.rows = rows;
        self.api = Arc::new(tb);
        self.stamp = stamp;
        Ok(())
    }
    fn refresh(&mut self) {
        match self.api.list() {
            Ok(rows) => self.rows = rows,
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        // An app that left the list goes away once it is uninstalled.
        let mut apps = self.api.apps.iter().zip(&self.rows);
        let gone = apps.any(|(a, r)| a.retired && r.installed.is_none());
        if (gone || self.stamp != self.api.store.catalog_stamp())
            && let Err(e) = self.reload()
        {
            self.error = Some(format!("{e:#}"))
        }
        if let Ok(launcher) = self.api.store.launcher() {
            self.launcher = launcher
        }
        if let Ok(s) = self.api.store.settings() {
            if let Ok(root) = self.api.store.root() {
                self.root = root
            }
            self.settings = s;
        }
        self.last = Instant::now();
    }
    fn tick(&mut self, ctx: &Context) {
        if let Some(job) = &self.job {
            ctx.request_repaint_after(Duration::from_millis(80));
            let result = job.rx.try_recv();
            let launcher = job.id.as_deref() == Some(LAUNCHER);
            let silent = job.silent;
            let is_check = job.is_check;
            match result {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Err(_)) if launcher && job.cancel.load(Ordering::Relaxed) => (),
                Ok(Err(e)) if launcher => self.launcher_error = Some(e),
                Ok(Err(e)) if silent => self.startup_check_error = Some(e),
                Ok(Err(e)) => {
                    if e.contains("Check for updates and try again") {
                        self.retry = Some(Action::Check(None));
                    }
                    self.error = Some(e);
                }
                Err(_) if silent => {
                    self.startup_check_error = Some("Startup update check failed.".into())
                }
                Err(_) => self.error = Some("Worker stopped unexpectedly".into()),
                Ok(Ok(())) => {
                    self.retry = None;
                    if is_check {
                        self.startup_check_error = None;
                    }
                }
            }
            self.job = None;
            self.refresh()
        } else {
            ctx.request_repaint_after(Duration::from_secs(2));
            if self.last.elapsed() > Duration::from_secs(2) {
                self.refresh();
                apply(ctx, self.settings.theme);
            }
        }
    }
    fn title(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(24.);
            ui.image((self.logo.id(), Vec2::splat(40.)));
            ui.label(RichText::new(TITLE).font(semibold(17.)));
            let label = self.launcher_label(ui.available_width() > 300.);
            let taken = 148. + label.as_ref().map_or(0., |s| button_width(ui, s));
            let r = ui.allocate_response(
                vec2((ui.available_width() - taken).max(0.), 50.),
                Sense::click_and_drag(),
            );
            let on_edge = ui.input(|i| {
                i.pointer
                    .press_origin()
                    .is_some_and(|p| resize_edge(i.content_rect(), p).is_some())
            });
            if r.drag_started() && !on_edge {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag)
            }
            if let Some(label) = label
                && accent(ui, Icon::Update, &label)
                    .on_hover_text("Update Gabi's Toolbox itself")
                    .clicked()
            {
                self.dialog = Some(Dialog::Launcher)
            }
            let maximize = ui.input(|i| i.viewport().maximized != Some(true));
            if small(ui, Icon::Min, "Minimize").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true))
            }
            if small(ui, Icon::Max, "Maximize or restore").clicked() || r.double_clicked() {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(maximize))
            }
            if small(ui, Icon::Close, "Close").clicked() {
                if self.job.as_ref().is_some_and(|j| j.id.is_some()) {
                    self.error =
                        Some("Wait for the current operation to finish before closing.".into());
                } else {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close)
                }
            }
        });
    }
    fn footer(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(MARGIN - 6.);
            if small(ui, Icon::Folder, "Choose apps folder").clicked() {
                self.folder()
            }
            if ui.available_width() > 660. {
                ui.weak("Apps folder");
            }
            let path = self.root.display().to_string();
            let text = RichText::new(&path).font(semibold(14.));
            ui.scope(|ui| {
                ui.set_max_width((ui.available_width() - 370.).max(40.));
                ui.add(Label::new(text).truncate()).on_hover_text(path);
            });
            if ui.link("Change").clicked() {
                self.folder()
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(MARGIN);
                if action(ui, Icon::Terminal, "CLI & MCP") {
                    self.agents()
                }
                if action(ui, Icon::About, "About") {
                    self.dialog = Some(Dialog::About)
                }
            });
        });
    }
    fn grid(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Apps").font(semibold(30.)));
            let installed = self.rows.iter().filter(|a| a.installed.is_some()).count();
            let updates = self.rows.iter().filter(|a| a.update_available).count();
            if ui.available_width() > 595. {
                let s = if updates == 1 { "" } else { "s" };
                ui.weak(format!("{installed} installed   /   {updates} update{s}"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Button::new((Icon::Gear.atom(), button_text("Settings"))))
                    .clicked()
                {
                    self.preferences = true
                }
                if ui
                    .add_enabled(
                        self.job.is_none(),
                        Button::new((
                            Icon::Check.atom(),
                            button_text(if self.job.is_some() {
                                "Working…"
                            } else {
                                "Check for updates"
                            }),
                        )),
                    )
                    .clicked()
                {
                    self.start(Action::Check(None))
                }
            });
        });
        ui.add_space(24.);
        let cols = grid_cols(ui.available_width(), self.rows.len());
        let width = ((ui.available_width() + CARD_GAP) / cols as f32 - CARD_GAP)
            .min(CARD_MAX)
            .floor();
        for start in (0..self.rows.len()).step_by(cols) {
            if start > 0 {
                ui.add_space(CARD_GAP - ui.spacing().item_spacing.y);
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = CARD_GAP;
                for i in start..(start + cols).min(self.rows.len()) {
                    ui.push_id(i, |ui| self.card(ui, i, width));
                }
            });
        }
    }
    fn card(&mut self, ui: &mut Ui, i: usize, w: f32) {
        let row = self.rows[i].clone();
        let app = &self.api.apps[i];
        let (area, _) = ui.allocate_exact_size(vec2(w, w * ART_RATIO + 214.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(area, 16., ui.visuals().window_fill);
        let head = Rect::from_min_size(area.min, vec2(w, w * ART_RATIO));
        Image::from_texture(&self.art[i])
            .corner_radius(CornerRadius {
                nw: 16,
                ne: 16,
                sw: 0,
                se: 0,
            })
            .paint_at(ui, head);
        p.rect_stroke(area, 16., ui.visuals().window_stroke, StrokeKind::Inside);
        let pos = |x, y| area.min + vec2(x, y);
        // Positions in the card body, below the artwork.
        let body = |x, y| head.left_bottom() + vec2(x, y);
        let color = ui.visuals().text_color();
        let muted = ui.visuals().weak_text_color();
        let name = controls::one_line(ui, &row.name, semibold(19.), color, w - 36.);
        p.galley(body(18., 16.), name, color);
        let font = FontId::proportional(14.);
        let summary = controls::one_line(ui, &app.summary, font, muted, w - 36.);
        p.galley(body(18., 48.), summary, muted);
        let busy = self.job.as_ref().filter(|j| j.id.as_ref() == Some(&row.id));
        let installed = row.installed.is_some();
        let (status, ink) = if let Some(job) = busy {
            let pct = job.percent.load(Ordering::Relaxed);
            let width = w - 36.;
            p.rect_filled(
                Rect::from_min_size(body(18., 123.), vec2(width, 5.)),
                2.,
                ui.visuals().panel_fill,
            );
            p.rect_filled(
                Rect::from_min_size(body(18., 123.), vec2(width * pct as f32 / 100., 5.)),
                2.,
                MINT,
            );
            (format!("Working…   {pct}%"), ui.visuals().hyperlink_color)
        } else if installed && !row.present {
            ("Executable missing".into(), ui.visuals().error_fg_color)
        } else if row.update_available {
            (
                format!(
                    "Update available   •   v{}",
                    row.latest.as_ref().unwrap().version
                ),
                ui.visuals().hyperlink_color,
            )
        } else if let Some(v) = &row.installed {
            (
                format!("Installed   •   v{v}"),
                ui.visuals().hyperlink_color,
            )
        } else if !row.supported {
            ("Unavailable on this platform".into(), muted)
        } else if let Some(v) = &row.latest {
            (
                format!(
                    "v{}   •   {} MB",
                    v.version,
                    v.size(true).div_ceil(1_000_000)
                ),
                muted,
            )
        } else {
            ("Available on GitHub".into(), muted)
        };
        p.circle_filled(body(22., 103.), 4., ink);
        p.text(body(36., 92.), Align2::LEFT_TOP, status, semibold(14.), ink);
        let mut menu = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_min_size(pos(w - 46., 12.), vec2(34., 32.))),
        );
        let button = small(&mut menu, Icon::More, "App menu");
        let url = format!("https://github.com/vgabi94/{}", app.repo);
        egui::Popup::menu(&button).show(|ui| {
            if installed
                && ui.button("Open app folder").clicked()
                && let Err(e) = show_folder(&row.folder)
            {
                self.error = Some(e.to_string())
            }
            if ui.button("View on GitHub").clicked() {
                self.open_url(&url)
            }
            if installed
                && ui
                    .button(RichText::new("Uninstall…").color(ui.visuals().error_fg_color))
                    .clicked()
            {
                self.dialog = Some(Dialog::Remove(i, true))
            }
        });
        let mut controls = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(body(18., 156.), vec2(w - 36., 38.)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut controls;
        ui.spacing_mut().item_spacing.x = 10.;
        if let Some(job) = self.job.as_ref().filter(|j| j.id.as_ref() == Some(&row.id)) {
            if self.retry.is_none() {
                ui.weak("Uninstalling…");
            } else if action(ui, Icon::Close, "Cancel download") {
                job.cancel.store(true, Ordering::Relaxed)
            }
        } else {
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                if installed {
                    if row.present && action(ui, Icon::Open, "Open") {
                        self.start(Action::Open(row.id.clone()))
                    }
                    if row.present
                        && row.update_available
                        && primary(ui, Some(Icon::Update), "Update")
                    {
                        self.start(Action::Update(row.id.clone(), row.latest.clone()))
                    }
                } else if row.supported && primary(ui, Some(Icon::Install), "Install") {
                    self.dialog = Some(Dialog::Install(i, self.api.apps[i].optional.is_some()))
                }
            });
        }
    }
}
fn artworks(ctx: &Context, tb: &Toolbox) -> Vec<TextureHandle> {
    let load = |a: &gabi_toolbox_api::App| texture(ctx, &a.id, &a.artwork);
    tb.apps.iter().map(load).collect()
}
fn show_folder(path: &std::path::Path) -> std::io::Result<()> {
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(path)
        .spawn()
        .map(|_| ())
}
impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.tick(ui.ctx());
        if ui.input(|i| i.viewport().close_requested())
            && self.job.as_ref().is_some_and(|j| j.id.is_some())
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
            self.error = Some("Wait for the current operation to finish before closing.".into());
        }
        #[cfg(feature = "capture")]
        capture::frame(self, ui.ctx());
        self.render(ui);
    }
}
impl Desktop {
    fn render(&mut self, ui: &mut Ui) {
        Panel::top("title")
            .exact_size(64.)
            .frame(Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| self.title(ui));
        Panel::bottom("footer")
            .exact_size(62.)
            .frame(Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| self.footer(ui));
        let margin = Margin {
            left: 0,
            right: GUTTER,
            top: 24,
            bottom: 0,
        };
        CentralPanel::default()
            .frame(Frame::central_panel(ui.style()).inner_margin(margin))
            .show(ui, |ui| {
                let window = ui.available_width() + GUTTER as f32;
                let widest = if self.preferences {
                    SETTINGS_MAX
                } else {
                    self.rows.len().clamp(2, MAX_COLS) as f32 * (CARD_MAX + CARD_GAP) - CARD_GAP
                };
                let width = (window - 2. * MARGIN).min(widest).floor();
                let left = ((window - width) / 2.).floor();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let column = Rect::from_min_size(
                            ui.cursor().min + vec2(left, 0.),
                            vec2(width, ui.available_height()),
                        );
                        ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                            if let Some(e) = self.error.clone() {
                                ui.horizontal_wrapped(|ui| {
                                    if small(ui, Icon::Close, "Dismiss").clicked() {
                                        self.error = None;
                                        self.retry = None;
                                    }
                                    if self.job.is_none()
                                        && self.retry.is_some()
                                        && action(ui, Icon::Check, "Retry")
                                    {
                                        let op = self.retry.take().unwrap();
                                        self.start(op)
                                    }
                                    ui.colored_label(ui.visuals().error_fg_color, e);
                                });
                            }
                            if self.preferences {
                                self.settings_ui(ui)
                            } else {
                                self.grid(ui)
                            }
                            ui.add_space(15.);
                        });
                    });
            });
        self.dialog_ui(ui.ctx());
        self.edges(ui.ctx());
    }
    fn edges(&self, ctx: &Context) {
        let (fixed, hover, pressed) = ctx.input(|i| {
            let v = i.viewport();
            let fixed = v.maximized == Some(true) || v.fullscreen == Some(true);
            let edge = |p: Option<Pos2>| p.and_then(|p| resize_edge(i.content_rect(), p));
            let hover = edge(i.pointer.latest_pos()).filter(|_| !i.pointer.any_down());
            let pressed = edge(i.pointer.press_origin()).filter(|_| i.pointer.primary_pressed());
            (fixed, hover, pressed)
        });
        if fixed {
            return;
        }
        if let Some(edge) = hover.or(pressed) {
            ctx.set_cursor_icon(resize_cursor(edge));
        }
        if let Some(edge) = pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(edge));
        }
    }
}

#[cfg(test)]
mod tests;
