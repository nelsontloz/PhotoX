use std::sync::Arc;

use chrono::Utc;

use crate::app::App;

/// The only UI type that touches `App`. Screens receive `&AppView` and emit
/// `Action`s through the callback this shell supplies.
pub struct Shell {
    app: Arc<App>,
    state: crate::ui::UiState,
    frame: u64,
    cached_view: Option<((u64, u64, u64), crate::model::AppView)>,
}

impl Shell {
    pub fn new(app: Arc<App>, ctx: egui::Context) -> Self {
        crate::ui::install_theme(&ctx);
        Self {
            app,
            state: crate::ui::UiState::default(),
            frame: 0,
            cached_view: None,
        }
    }
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame = self.frame.wrapping_add(1);
        let revision = self.app.revision();
        if self
            .cached_view
            .as_ref()
            .is_none_or(|(cached, _)| *cached != revision)
        {
            let view = self.app.view();
            self.cached_view = Some((revision, view));
        }
        let view = &self
            .cached_view
            .as_ref()
            .expect("view cache was populated")
            .1;
        let actions = crate::ui::render(ui, view, &mut self.state);
        for action in actions {
            self.app.apply_action(action);
        }
        if let Some(delay) = self.app.tick(Utc::now(), self.frame) {
            ui.ctx().request_repaint_after(delay);
        }
    }
}
