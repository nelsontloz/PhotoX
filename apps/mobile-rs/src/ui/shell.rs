use std::sync::Arc;

use chrono::Utc;

use crate::app::App;

/// The only UI type that touches `App`. Screens receive `&AppView` and emit
/// `Action`s through the callback this shell supplies.
pub struct Shell {
    app: Arc<App>,
    state: crate::ui::UiState,
    frame: u64,
}

impl Shell {
    pub fn new(app: Arc<App>, ctx: egui::Context) -> Self {
        crate::ui::install_theme(&ctx);
        Self {
            app,
            state: crate::ui::UiState::default(),
            frame: 0,
        }
    }
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame = self.frame.wrapping_add(1);
        let view = self.app.view();
        let actions = crate::ui::render(ui, &view, &mut self.state);
        for action in actions {
            self.app.apply_action(action);
        }
        if let Some(delay) = self.app.tick(Utc::now(), self.frame) {
            ui.ctx().request_repaint_after(delay);
        }
    }
}
