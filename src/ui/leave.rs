//! Leaving an editor without saving. One rule for all of them: `[D]`
//! saves, and `[Esc]` leaves with nothing changed. A mission or a rocket
//! is asked about first when something would be lost; a new engine or
//! reactor is a few fields, and goes without a question. Panels whose
//! changes are made as they are typed have nothing to lose, and `[Esc]`
//! only goes back.

use super::*;
use crate::engine_project::EngineProject;
use serde::Serialize;

/// Designs have no equality of their own; what would be saved of them
/// does.
fn differs<T: Serialize + ?Sized>(a: &T, b: &T) -> bool {
    let value = |x: &T| serde_json::to_value(x).expect("it goes in the save");
    value(a) != value(b)
}

impl App {
    /// The rocket designer on `state`, with the company's engines as
    /// they are now, to go back to if the design is dropped.
    pub(super) fn designer_on(&self, mut state: RocketDesignerState) -> InputMode {
        state.engines_before = self.game.player_company.engine_projects.clone();
        InputMode::designer(Box::new(state))
    }

    /// `[Esc]` in an editor.
    pub(super) fn leave_editor(&mut self, editor: InputMode) {
        if self.unsaved(&editor) {
            self.input_mode = InputMode::ConfirmLeave { back: Box::new(editor) };
        } else {
            self.drop_editor(editor);
        }
    }

    pub(super) fn handle_confirm_leave_key(&mut self, key: KeyCode, back: InputMode) {
        if matches!(key, KeyCode::Char('y') | KeyCode::Char('Y')) {
            self.drop_editor(back);
        } else {
            self.input_mode = back;
        }
    }

    /// Whether leaving `editor` now would lose anything.
    fn unsaved(&self, editor: &InputMode) -> bool {
        let company = &self.game.player_company;
        match editor {
            InputMode::ScriptEditor { state } => state.changed(),
            InputMode::RocketDesigner { state, .. } =>
                differs(&state.stages_before, &state.stage_groups) || differs(&state.engines_before, &company.engine_projects),
            _ => false,
        }
    }

    /// Leave `editor` as though it had never been opened.
    fn drop_editor(&mut self, editor: InputMode) {
        match editor {
            InputMode::RocketDesigner { mut state, .. } => {
                for id in &state.created_engine_projects {
                    self.game.player_company.delete_proposed(ProjectRef::Engine(*id));
                }
                self.put_back_engines(std::mem::take(&mut state.engines_before));
                if let Some(session) = state.draft.take() {
                    return self.cancel_draft(*session);
                }
                self.exit_modal();
                self.status_message = Some("Rocket design cancelled".into());
            }
            InputMode::EngineEditor { project_id, .. } => {
                self.game.player_company.delete_proposed(ProjectRef::Engine(project_id));
                self.exit_modal();
            }
            InputMode::ReactorEditor { project_id, .. } => {
                // Only a draft goes; one in design was edited in place.
                self.game.player_company.delete_proposed(ProjectRef::Reactor(project_id));
                self.exit_modal();
            }
            InputMode::ScriptEditor { .. } => {
                self.exit_modal();
                self.game.player_company.sweep_drafts();
            }
            _ => self.exit_modal(),
        }
    }

    /// The engine editor changes engines in place, drafts and those
    /// already in design alike.
    fn put_back_engines(&mut self, engines: Vec<EngineProject>) {
        for was in engines {
            if let Some(ep) = self.game.player_company.find_engine_project_mut(was.project_id) {
                *ep = was;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::modals::help_tests::app;

    fn press(app: &mut App, keys: &[KeyCode]) {
        for k in keys {
            app.handle_key(*k);
        }
    }

    fn asked(app: &App) -> bool {
        matches!(app.input_mode, InputMode::ConfirmLeave { .. })
    }

    /// A new engine or reactor is too little work to ask about.
    #[test]
    fn a_new_engine_or_reactor_goes_without_a_question() {
        for tab in [Tab::Engines, Tab::Reactors] {
            let mut app = app();
            app.active_tab = tab;
            app.focused_pane = FocusedPane::Content;
            let count = |app: &App| app.game.player_company.engine_projects.len() + app.game.player_company.reactor_projects.len();
            let before = count(&app);
            press(&mut app, &[KeyCode::Char('n'), KeyCode::Enter, KeyCode::Char('Z'), KeyCode::Enter]);
            assert_eq!(count(&app), before + 1, "{tab:?}");
            press(&mut app, &[KeyCode::Esc]);
            assert!(matches!(app.input_mode, InputMode::Normal), "{tab:?}");
            assert_eq!(count(&app), before);
        }
    }

    /// Dropping a rocket puts back an engine already in design that was
    /// edited from inside its designer.
    #[test]
    fn a_dropped_rocket_leaves_the_engines_alone() {
        let mut app = app();
        let engine = &app.game.player_company.engine_projects[0];
        assert!(!engine.is_proposed(), "fixture premise: real work, not a draft");
        let (id, was) = (engine.project_id, serde_json::to_value(engine).unwrap());
        let now = |app: &App| serde_json::to_value(app.game.player_company.find_engine_project(id).unwrap()).unwrap();

        for save in [false, true] {
            app.input_mode = app.designer_on(RocketDesignerState::new("Dropped".into()));
            press(&mut app, &[KeyCode::Char('a'), KeyCode::Char('e')]);
            assert!(matches!(app.input_mode, InputMode::EngineEditor { state: Some(_), .. }), "{:?}", app.input_mode);
            press(&mut app, &[KeyCode::Down, KeyCode::Down, KeyCode::Down, KeyCode::Right]);
            assert_ne!(now(&app), was, "edited in place");
            // Either key goes back to the rocket, and keeps the edit.
            press(&mut app, &[if save { KeyCode::Char('d') } else { KeyCode::Esc }]);
            assert!(matches!(app.input_mode, InputMode::RocketDesigner { .. }));
            assert_ne!(now(&app), was);
            if !save {
                press(&mut app, &[KeyCode::Esc]);
                assert!(asked(&app), "the engine is a change too");
                press(&mut app, &[KeyCode::Char('y')]);
                assert!(matches!(app.input_mode, InputMode::Normal));
                assert_eq!(now(&app), was);
            } else {
                press(&mut app, &[KeyCode::Char('a'), KeyCode::Enter, KeyCode::Char('d')]);
                assert!(matches!(app.input_mode, InputMode::Normal), "{:?}", app.input_mode);
                assert_ne!(now(&app), was, "saved with the rocket");
            }
        }
    }

    /// A design opened and only looked at closes at once.
    #[test]
    fn an_untouched_rocket_is_left_without_a_question() {
        let mut app = app();
        let company = &app.game.player_company;
        let state = RocketDesignerState::from_existing(&company.rocket_projects[0], company);
        app.input_mode = app.designer_on(state);
        press(&mut app, &[KeyCode::Down, KeyCode::Up, KeyCode::Esc]);
        assert!(matches!(app.input_mode, InputMode::Normal));
    }
}
