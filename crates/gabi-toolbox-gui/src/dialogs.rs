use super::controls::*;
use super::*;
use gabi_toolbox_api::{PROJECTS, TOOLS, Theme as Preference, VERSION};

/// Empty space around the glyph of a small icon button.
const ICON_INSET: f32 = 8.;

impl Desktop {
    pub(super) fn open_url(&mut self, url: &str) {
        if let Err(e) = webbrowser::open(url) {
            self.error = Some(format!("Could not open {url}: {e}"))
        }
    }
    fn projects(&mut self, ctx: &Context) {
        if let Err(e) = webbrowser::open(PROJECTS) {
            ctx.copy_text(PROJECTS.to_owned());
            self.error = Some(format!(
                "Unable to open GitHub. Link copied to clipboard. {e}"
            ));
        }
    }
    pub(super) fn agents(&mut self) {
        match self.api.store.policy() {
            Ok(policy) => self.dialog = Some(Dialog::Agents(policy)),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }
    pub(super) fn folder(&mut self) {
        self.dialog = Some(Dialog::Folder(self.settings.root.clone()))
    }
    pub(super) fn settings_ui(&mut self, ui: &mut Ui) {
        let left = ui.cursor().left();
        ui.horizontal(|ui| {
            ui.add_space(-ICON_INSET);
            if small(ui, Icon::Back, "Back to apps").clicked() {
                self.preferences = false
            }
            ui.label(RichText::new("Settings").font(semibold(28.)));
        });
        ui.add_space(12.);
        let old = self.settings.clone();
        let entries: [(&str, &str); 6] = [
            ("Apps folder", "All managed apps share one location."),
            (
                "Check for updates on startup",
                "Look for new versions of your apps and this launcher.",
            ),
            (TITLE, &self.launcher_status()),
            ("Theme", "Follow the system or choose a theme."),
            ("CLI & MCP", "Run commands or connect an AI agent."),
            ("More projects", "Explore my GitHub repositories."),
        ];
        // The header's back arrow hangs over the left edge. The rows do not.
        let mut rows = ui.available_rect_before_wrap();
        rows.min.x = left;
        ui.scope_builder(UiBuilder::new().max_rect(rows), |ui| {
            for (i, (title, help)) in entries.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width() - 205., 48.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.label(RichText::new(*title).font(semibold(17.)));
                            ui.weak(*help);
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match i {
                        0 => {
                            if action(ui, Icon::Folder, "Change folder") {
                                self.folder()
                            }
                        }
                        1 => {
                            switch(ui, &mut self.settings.check_on_startup, title);
                        }
                        2 => self.launcher_button(ui),
                        3 => {
                            ComboBox::from_id_salt("theme")
                                .selected_text(button_text(&format!("{:?}", self.settings.theme)))
                                .icon(|ui, rect, _, _| {
                                    let c = rect.center();
                                    let path = [(-4.5, -2.), (0., 2.5), (4.5, -2.)];
                                    let path = path.map(|(x, y)| c + vec2(x, y)).to_vec();
                                    let pen = Stroke::new(1.7, ui.visuals().text_color());
                                    ui.painter().add(Shape::line(path, pen));
                                })
                                .show_ui(ui, |ui| {
                                    for t in
                                        [Preference::System, Preference::Dark, Preference::Light]
                                    {
                                        ui.selectable_value(
                                            &mut self.settings.theme,
                                            t,
                                            format!("{t:?}"),
                                        );
                                    }
                                });
                        }
                        4 => {
                            if ui.button(button_text("View setup")).clicked() {
                                self.agents()
                            }
                        }
                        _ => {
                            if action(ui, Icon::External, "View repositories") {
                                self.projects(ui.ctx());
                            }
                        }
                    });
                });
                if i != 5 {
                    // Six rows fit the default window without scrolling.
                    ui.add(Separator::default().spacing(3.));
                }
            }
        });
        if old.theme != self.settings.theme
            || old.check_on_startup != self.settings.check_on_startup
        {
            if let Err(e) = self
                .api
                .store
                .preferences(self.settings.theme, self.settings.check_on_startup)
            {
                self.error = Some(format!("{e:#}"));
                self.settings = old;
            }
            apply(ui.ctx(), self.settings.theme);
        }
    }
    pub(super) fn dialog_ui(&mut self, ctx: &Context) {
        let Some(mut view) = self.dialog.take() else {
            return;
        };
        let title = match &view {
            Dialog::Folder(_) => "Where should apps go?".into(),
            Dialog::Install(i, _) => format!("Install {}?", self.rows[*i].name),
            Dialog::Remove(i, _) => format!("Uninstall {}?", self.rows[*i].name),
            Dialog::Agents(_) => "CLI & MCP".into(),
            Dialog::About => "About".into(),
            Dialog::License => "License".into(),
            Dialog::Notices { .. } => "Third-party notices".into(),
            Dialog::Launcher => self.launcher_title().into(),
        };
        // A running update ends by itself or through its Cancel button.
        let locked = matches!(view, Dialog::Launcher) && self.launcher_job().is_some();
        let mut close = false;
        let mut next = None;
        let mut out = DialogResult::default();
        // The update dialog changes its title as it goes, but stays one dialog.
        let id = match view {
            Dialog::Launcher => Id::unique(LAUNCHER),
            _ => Id::unique(&title),
        };
        let area = Modal::default_area(id).default_height(ctx.content_rect().height() - 28.);
        // About and its two pages have a ruled title bar, the other dialogs do not.
        let pages = matches!(
            view,
            Dialog::About | Dialog::License | Dialog::Notices { .. }
        );
        let (side, top) = if pages { (24, 12) } else { (28, 20) };
        let frame = Frame::window(&ctx.global_style())
            .inner_margin(Margin {
                left: side,
                right: side,
                top,
                bottom: side,
            })
            .corner_radius(18.);
        let response = Modal::new(id).area(area).frame(frame).show(ctx, |ui| {
            let width: f32 = match view {
                Dialog::Agents(_) => 704.,
                _ if pages => 492.,
                _ => 448.,
            };
            let screen = ctx.content_rect();
            ui.set_width(width.min(screen.width() - 86.));
            ui.set_max_height(screen.height() - 80.);
            ui.spacing_mut().item_spacing.y = 0.;
            ui.horizontal(|ui| {
                if matches!(view, Dialog::License | Dialog::Notices { .. }) {
                    ui.add_space(-ICON_INSET);
                    if small(ui, Icon::Back, "Back to About").clicked() {
                        next = Some(Dialog::About)
                    }
                }
                ui.heading(&title);
                if !locked {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = small(ui, Icon::Close, "Close dialog").clicked()
                    });
                }
            });
            if pages {
                ui.add_space(11.);
                let line = ui.max_rect().x_range().expand(side as f32);
                ui.painter()
                    .hline(line, ui.cursor().top(), ui.visuals().window_stroke);
                ui.add_space(1.);
            }
            ScrollArea::vertical()
                .max_height((screen.height() - 136.).max(230.))
                .show(ui, |ui| self.contents(ui, &mut view, &mut out));
        });
        close |= out.close;
        if let Some(e) = out.failure {
            self.error = Some(e);
            close = true
        }
        if response.should_close() && !locked {
            close = true
        }
        if close && matches!(view, Dialog::Launcher) {
            self.launcher_error = None
        }
        if !close {
            self.dialog = next.or(out.next).or(Some(view))
        }
    }

    fn contents(&mut self, ui: &mut Ui, view: &mut Dialog, out: &mut DialogResult) {
        let ctx = ui.ctx().clone();
        match view {
            Dialog::Folder(root) => {
                ui.add_space(12.);
                ui.weak("Each app gets its own subfolder in one shared location.");
                ui.add_space(20.);
                let home = self.api.store.default_root().unwrap_or_default();
                let home = home.display().to_string();
                if choice(ui, root.is_none(), "Next to Gabi's Toolbox", &home)
                    .on_hover_text(home)
                    .clicked()
                {
                    *root = None
                }
                ui.add_space(12.);
                let detail = root.as_ref().map_or_else(
                    || "Browse for a location on this PC or a USB drive.".to_owned(),
                    |path| path.display().to_string(),
                );
                if choice(ui, root.is_some(), "Choose another folder", &detail).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_directory(root.as_ref().unwrap_or(&self.root))
                        .pick_folder()
                {
                    *root = Some(path)
                }
                if self.rows.iter().any(|r| r.installed.is_some()) {
                    ui.add_space(14.);
                    ui.weak("Uninstall managed apps before changing folders. Kept data stays in the original folder.");
                    ui.add_space(28.);
                } else {
                    ui.add_space(44.);
                }
                buttons(ui, |ui| {
                    if primary(ui, Some(Icon::Tick), "Use this folder") {
                        match self.api.store.configure(root.as_deref()) {
                            Ok(_) => {
                                self.refresh();
                                out.close = true
                            }
                            Err(e) => out.failure = Some(format!("{e:#}")),
                        }
                    }
                    cancel(ui, out);
                });
            }
            Dialog::Install(i, extra) => {
                let row = &self.rows[*i];
                ui.add_space(14.);
                if let Some(r) = &row.latest {
                    ui.weak(format!(
                        "Version {}   •   {} MB download",
                        r.version,
                        r.size(*extra).div_ceil(1_000_000)
                    ));
                } else {
                    ui.weak("Install the latest stable GitHub release.");
                }
                ui.add_space(12.);
                let path = row.folder.display().to_string();
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 0.;
                    ui.spacing_mut().icon_spacing = 12.;
                    let text = RichText::new(&path).font(FontId::proportional(15.));
                    let line = Button::new((Icon::Folder.atom(), text))
                        .frame(false)
                        .truncate()
                        .sense(Sense::hover());
                    let r = ui.add(line);
                    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, &path));
                    r.on_hover_text(&path);
                });
                if self.api.apps[*i].optional.is_some() {
                    ui.add_space(8.);
                    let font = FontId::proportional(15.);
                    check(ui, extra, "Include the command-line tool", font);
                }
                let id = row.id.clone();
                let approved = row.latest.clone();
                ui.add_space(28.);
                buttons(ui, |ui| {
                    if primary(ui, Some(Icon::Install), "Install") {
                        self.start(Action::Install(id, *extra, approved));
                        out.close = true
                    }
                    cancel(ui, out);
                });
            }
            Dialog::Remove(i, keep) => {
                let data = self.api.apps[*i].data.join(", ");
                ui.add_space(14.);
                ui.weak("Removes everything in the app folder except saved app data. Files outside the folder are untouched.");
                ui.add_space(26.);
                check(ui, keep, "Keep app data and settings", semibold(15.));
                ui.add_space(4.);
                let text = if *keep {
                    RichText::new(format!(
                        "Keeps {data} so your settings are still there when you reinstall."
                    ))
                    .weak()
                } else {
                    RichText::new(format!("Deletes the entire app folder, including {data}."))
                        .color(ui.visuals().error_fg_color)
                };
                let indent = Margin {
                    left: 32,
                    ..Margin::ZERO
                };
                Frame::NONE
                    .inner_margin(indent)
                    .show(ui, |ui| ui.add(Label::new(text).wrap()));
                ui.add_space(30.);
                buttons(ui, |ui| {
                    if primary(ui, Some(Icon::Trash), "Uninstall") {
                        self.start(Action::Uninstall(self.rows[*i].id.clone(), !*keep));
                        out.close = true
                    }
                    cancel(ui, out);
                });
            }
            Dialog::Agents(policy) => self.agents_ui(ui, policy, out),
            Dialog::Launcher => self.launcher_ui(ui, out),
            Dialog::About => {
                ui.add_space(21.);
                ui.vertical_centered(|ui| {
                    ui.image((self.logo.id(), Vec2::splat(80.)));
                    ui.add_space(10.);
                    ui.label(RichText::new(TITLE).font(semibold(25.)));
                    ui.add_space(4.);
                    let version = RichText::new(format!("Version {VERSION}")).weak();
                    if ui
                        .add(Label::new(version).sense(Sense::click()))
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Copy version")
                        .clicked()
                    {
                        ctx.copy_text(VERSION.into())
                    }
                    ui.add_space(18.);
                    ui.label("Install, update and launch your apps from one folder.");
                    ui.add_space(3.);
                    ui.label("Use the desktop app, the CLI or an MCP client.");
                    ui.add_space(19.);
                    ui.weak("Copyright © 2026 Gabriel-Eugen Vaduva");
                    ui.add_space(4.);
                    ui.weak("GNU General Public License v3.0");
                });
                ui.add_space(24.);
                ui.add(Separator::default().spacing(1.));
                ui.add_space(24.);
                centered_row(ui, |ui| {
                    ui.horizontal(|ui| {
                        if action(ui, Icon::External, "GitHub") {
                            self.projects(&ctx)
                        }
                        if action(ui, Icon::Book, "License") {
                            out.next = Some(Dialog::License)
                        }
                        if action(ui, Icon::List, "Third-party notices") {
                            out.next = Some(Dialog::Notices { font_open: false })
                        }
                    });
                });
            }
            Dialog::License => license_ui(ui),
            Dialog::Notices { font_open } => {
                ui.add_space(20.);
                ui.label(RichText::new("Open-source components").font(semibold(19.)));
                ui.add_space(6.);
                ui.weak("The font and Rust packages in this app, with their licenses.");
                ui.add_space(16.);
                let ofl = "SIL Open Font License 1.1";
                if notice(ui, "IBM Plex Sans", ofl, Some(*font_open)).clicked() {
                    *font_open = !*font_open
                }
                if *font_open {
                    ui.add_space(12.);
                    ui.weak(include_str!("../../../assets/fonts/LICENSE.txt"));
                    ui.add_space(12.);
                }
                for row in include_str!("../../../THIRD-PARTY-NOTICES.md")
                    .lines()
                    .filter(|s| s.starts_with("| "))
                    .skip(2)
                {
                    let mut cols = row.split('|').skip(1).map(str::trim);
                    let (name, license) = (cols.next(), cols.next());
                    notice(
                        ui,
                        name.unwrap_or_default(),
                        license.unwrap_or_default(),
                        None,
                    );
                }
            }
        }
    }

    fn agents_ui(&mut self, ui: &mut Ui, policy: &mut Policy, out: &mut DialogResult) {
        let exe = format!("gabi-toolbox-cli{}", std::env::consts::EXE_SUFFIX);
        let prefix = if cfg!(windows) { ".\\" } else { "./" };
        let wide = ui.available_width() > 600.;
        ui.add_space(3.);
        ui.weak(
            "Run these commands from the launcher folder. Only the CLI can start the MCP server.",
        );
        ui.add_space(18.);
        let commands = [("CLI help", "--help"), ("MCP server · stdio", "mcp")];
        if wide {
            ui.spacing_mut().item_spacing.x = 16.;
            ui.columns(2, |cols| {
                for (ui, (title, arg)) in cols.iter_mut().zip(commands) {
                    command(ui, title, &format!("{prefix}{exe} {arg}"));
                }
            });
            ui.spacing_mut().item_spacing.x = 10.;
        } else {
            for (title, arg) in commands {
                command(ui, title, &format!("{prefix}{exe} {arg}"));
                ui.add_space(12.);
            }
        }
        ui.add_space(14.);
        split(
            ui,
            RichText::new("Agent configuration").font(semibold(14.)),
            "Copy the CLI path and arguments as JSON for your MCP client.",
            170.,
            |ui| {
                let button = Button::new(button_text("Copy client JSON")).stroke(Stroke::NONE);
                if ui.add(button).clicked() {
                    let path = self.api.store.home.join(&exe);
                    let value = serde_json::json!({"command": path, "args": ["mcp"]});
                    ui.ctx().copy_text(format!("{value:#}"))
                }
            },
        );
        ui.add_space(14.);
        ui.add(Separator::default().spacing(1.));
        ui.add_space(14.);
        split(
            ui,
            RichText::new("Allow MCP access").font(semibold(17.)),
            "The GUI and CLI share .usrdata/mcp.json. Enabling access does not start a server.",
            64.,
            |ui| {
                switch(ui, &mut policy.enabled, "Allow MCP access");
            },
        );
        ui.add_space(18.);
        ui.label(RichText::new("Allowed tools").font(semibold(14.)));
        ui.add_space(12.);
        let names = [
            "List apps",
            "Read status",
            "Check updates",
            "Install",
            "Update",
            "Open",
            "Uninstall",
        ];
        let tools: Vec<_> = TOOLS.into_iter().zip(names).collect();
        ui.add_enabled_ui(policy.enabled, |ui| {
            for row in tools.chunks(if wide { 4 } else { 2 }) {
                ui.columns(if wide { 4 } else { 2 }, |cols| {
                    for (ui, (tool, label)) in cols.iter_mut().zip(row) {
                        let mut on = policy.allowed_tools.iter().any(|s| s == tool);
                        if check(ui, &mut on, label, FontId::proportional(15.)).changed() {
                            policy.allowed_tools.retain(|s| s != tool);
                            if on {
                                policy.allowed_tools.push((*tool).into())
                            }
                        }
                    }
                });
                ui.add_space(13.);
            }
        });
        ui.add_space(5.);
        ui.add(Separator::default().spacing(1.));
        ui.add_space(18.);
        buttons(ui, |ui| {
            if primary(ui, None, "Save changes") {
                match self.api.store.edit_policy(|p| *p = policy.clone()) {
                    Ok(_) => out.close = true,
                    Err(e) => out.failure = Some(format!("{e:#}")),
                }
            }
            cancel(ui, out);
            if wide {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.weak("CLI settings");
                    let line = format!("{prefix}{exe} mcp config show");
                    ui.add(Label::new(RichText::new(line).font(semibold(14.))).truncate());
                });
            }
        });
    }
}
fn cancel(ui: &mut Ui, out: &mut DialogResult) {
    dismiss(ui, "Cancel", out)
}
pub(super) fn dismiss(ui: &mut Ui, label: &str, out: &mut DialogResult) {
    let button = Button::new(button_text(label)).stroke(Stroke::NONE);
    out.close |= ui.add(button).clicked()
}
/// A title and description on the left, and `room` for one control on the right.
fn split(ui: &mut Ui, title: RichText, help: &str, room: f32, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let size = vec2(ui.available_width() - room, 44.);
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            ui.set_width(size.x);
            ui.label(title);
            ui.add_space(4.);
            ui.weak(help);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}
/// Shows the license word for word, but lets paragraphs wrap to the dialog's width.
fn license_ui(ui: &mut Ui) {
    let text = include_str!("../../../LICENSE").replace("\r\n", "\n");
    let mut sample = false;
    ui.add_space(20.);
    for (i, part) in text.split("\n\n").enumerate() {
        let part = part.trim_matches('\n');
        if part.trim().is_empty() {
            continue;
        }
        let centered = part.lines().all(|l| l.starts_with("          "));
        let words = part.split_whitespace().collect::<Vec<_>>().join(" ");
        if i == 0 {
            let mut lines = part.lines().map(str::trim);
            ui.label(RichText::new(lines.next().unwrap_or_default()).font(semibold(19.)));
            ui.add_space(4.);
            for line in lines {
                ui.colored_label(ui.visuals().hyperlink_color, line);
            }
        } else if centered || is_section(&words) {
            sample |= words.starts_with("How to Apply");
            ui.add_space(8.);
            ui.label(RichText::new(words).font(semibold(17.)));
        } else if sample && part.lines().all(|l| l.starts_with("    ")) {
            let lines: Vec<_> = part.lines().map(str::trim).collect();
            ui.label(lines.join("\n"));
        } else {
            ui.label(words);
        }
        ui.add_space(14.);
    }
}
/// Section titles look like "4. Conveying Verbatim Copies."
fn is_section(line: &str) -> bool {
    line.len() < 90
        && line
            .split_once(". ")
            .is_some_and(|(n, _)| n.parse::<u8>().is_ok())
}
#[derive(Default)]
pub(super) struct DialogResult {
    pub(super) close: bool,
    next: Option<Dialog>,
    failure: Option<String>,
}
