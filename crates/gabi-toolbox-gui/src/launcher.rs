//! Everything the window shows about updating the launcher itself.
use super::controls::buttons;
use super::dialogs::{DialogResult, dismiss};
use super::*;
use gabi_toolbox_api::release_notes;

impl Desktop {
    pub(super) fn launcher_job(&self) -> Option<&Job> {
        self.job
            .as_ref()
            .filter(|j| j.id.as_deref() == Some(LAUNCHER))
    }
    fn next_version(&self) -> &str {
        match &self.launcher.latest {
            Some(r) if self.launcher.update_available => &r.version,
            _ => &self.launcher.installed,
        }
    }
    /// Label of the title bar button, or None when there is nothing to do.
    pub(super) fn launcher_label(&self, wide: bool) -> Option<String> {
        let state = &self.launcher;
        Some(
            match (state.update_available, state.restart_required, wide) {
                (true, _, true) => format!("Update to {}", self.next_version()),
                (true, _, false) => "Update".into(),
                (_, true, true) => "Restart to update".into(),
                (_, true, false) => "Restart".into(),
                _ => return None,
            },
        )
    }
    pub(super) fn launcher_status(&self) -> String {
        let state = &self.launcher;
        let base = if state.update_available {
            let next = self.next_version();
            format!("Version {next} is available. You have {}.", state.installed)
        } else if state.restart_required {
            format!(
                "Version {} is installed. Restart to use it.",
                state.installed
            )
        } else if state.latest.is_some() {
            format!("Version {} is up to date.", state.version)
        } else {
            format!("Version {}", state.version)
        };
        match &self.startup_check_error {
            Some(err) => format!("{base} · {err}"),
            None => base,
        }
    }
    /// The button in Settings.
    pub(super) fn launcher_button(&mut self, ui: &mut Ui) {
        let checking = self.job.as_ref().is_some_and(|j| j.id.is_none());
        if let Some(label) = self.launcher_label(true) {
            if accent(ui, Icon::Update, &label).clicked() {
                self.dialog = Some(Dialog::Launcher)
            }
        } else {
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                let label = if checking { "Checking…" } else { "Check now" };
                if action(ui, Icon::Check, label) {
                    self.start(Action::Check(None))
                }
            });
        }
    }
    pub(super) fn launcher_title(&self) -> &'static str {
        if self.launcher_job().is_some() {
            "Updating Gabi's Toolbox"
        } else if self.launcher_error.is_some() {
            "Update failed"
        } else if self.launcher.update_available {
            "Update Gabi's Toolbox?"
        } else {
            "Restart to finish"
        }
    }
    pub(super) fn launcher_ui(&mut self, ui: &mut Ui, out: &mut DialogResult) {
        ui.add_space(14.);
        let next = self.next_version().to_owned();
        if let Some(job) = self.launcher_job() {
            let percent = job.percent.load(Ordering::Relaxed).min(100);
            let done = percent == 100;
            ui.horizontal(|ui| {
                ui.weak(if done {
                    format!("Installing version {next}")
                } else {
                    format!("Downloading version {next}")
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(format!("{percent}%"))
                });
            });
            ui.add_space(2.);
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.), Sense::hover());
            let fill = ui.visuals().widgets.inactive.bg_fill;
            ui.painter().rect_filled(bar, 2., fill);
            let part = vec2(bar.width() * percent as f32 / 100., 5.);
            ui.painter()
                .rect_filled(Rect::from_min_size(bar.min, part), 2., MINT);
            ui.add_space(14.);
            ui.weak("The update is checked before anything is replaced.");
            ui.add_space(20.);
            buttons(ui, |ui| {
                let cancel = Button::new(button_text("Cancel download")).stroke(Stroke::NONE);
                if ui.add_enabled(!done, cancel).clicked() {
                    job.cancel.store(true, Ordering::Relaxed)
                }
            });
        } else if let Some(error) = &self.launcher_error {
            let red = ui.visuals().error_fg_color;
            ui.add(Label::new(RichText::new(error).color(red)).wrap());
            // This one also says where the old files are, so do not claim that all is well.
            if !error.contains("Recovery files") {
                ui.add_space(9.);
                let installed = &self.launcher.installed;
                ui.weak(format!(
                    "Version {installed} is still installed. Nothing was changed."
                ));
            }
            ui.add_space(24.);
            buttons(ui, |ui| {
                self.update_button(ui, Icon::Check, "Try again");
                dismiss(ui, "Close", out);
            });
        } else if self.launcher.update_available {
            let size = self.launcher.latest.as_ref().map_or(0, |r| r.size(false));
            ui.weak(format!(
                "Version {next}   •   {} MB download",
                size.div_ceil(1_000_000)
            ));
            ui.add_space(9.);
            let installed = &self.launcher.installed;
            ui.label(format!(
                "You have {installed}. Your apps and settings stay as they are."
            ));
            ui.add_space(12.);
            let color = ui.visuals().hyperlink_color;
            let link = ui.scope(|ui| {
                ui.spacing_mut().button_padding = Vec2::ZERO;
                ui.spacing_mut().interact_size.y = 22.;
                ui.spacing_mut().icon_spacing = 10.;
                ui.visuals_mut().override_text_color = Some(color);
                let text = RichText::new("See what's new")
                    .font(FontId::proportional(15.))
                    .color(color);
                ui.add(Button::new((Icon::External.atom(), text)).frame(false))
            });
            if link
                .inner
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                self.open_url(&release_notes(&next))
            }
            ui.add_space(34.);
            buttons(ui, |ui| {
                self.update_button(ui, Icon::Install, "Update now");
                dismiss(ui, "Later", out);
            });
        } else if self.launcher.restart_required {
            ui.weak(format!(
                "{TITLE} {next} is installed. Restart it to use the new version."
            ));
            ui.add_space(9.);
            ui.weak("Apps you have open keep running.");
            ui.add_space(24.);
            buttons(ui, |ui| {
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    if primary(ui, Some(Icon::Check), "Restart now") {
                        match self.api.store.restart_launcher() {
                            Ok(()) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                            Err(e) => self.error = Some(format!("{e:#}")),
                        }
                        out.close = true
                    }
                });
                dismiss(ui, "Later", out);
            });
        } else {
            out.close = true
        }
    }
    /// Starts the update. Waits while another operation is running.
    fn update_button(&mut self, ui: &mut Ui, icon: Icon, label: &str) {
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            if primary(ui, Some(icon), label) {
                let stale = self.launcher_error.as_deref().is_some_and(|e| {
                    e.contains("Check for updates and try again") || e.contains("was not found")
                });
                let approved = (!stale).then(|| self.launcher.latest.clone()).flatten();
                self.start(Action::UpdateLauncher(approved))
            }
        });
    }
}
