//! Designing a rocket inside a mission (28_1_MISSIONS_TAB.md §4): the
//! rocket designer opened from a role of the script editor, on a draft
//! that costs nothing until it is sent to be researched.

use super::*;
use crate::engine_project::{EngineProject, EngineProjectId};
use crate::mission::{DryRun, RoleId};
use crate::rocket::{RocketDesign, RocketDesignId};
use crate::rocket_project::RocketProjectId;

/// What the designer carries when a mission opened it.
#[derive(Debug, Clone)]
pub struct DraftSession {
    /// The editor `[D]` returns to, with the role flying the draft.
    editor: ScriptEditorState,
    /// The editor as it was, for `Esc`.
    back: ScriptEditorState,
    role: RoleId,
    /// The draft's project, which need not exist until it is saved.
    project: RocketProjectId,
    /// The mission as it was, to measure changes from.
    pub before: Option<DryRun>,
    /// Every draft engine as it was: the engine editor changes them in
    /// place, and `Esc` puts them back.
    engines: Vec<EngineProject>,
}

impl DraftSession {
    pub fn script(&self) -> &crate::mission::MissionScript {
        &self.editor.script
    }

    pub fn role(&self) -> RoleId {
        self.role
    }

    /// The mission with the role flying `stages`; `None` while there
    /// are none.
    pub fn dry_run(&self, game: &GameState, stages: &[Vec<Stage>]) -> Option<DryRun> {
        if stages.is_empty() {
            return None;
        }
        self.editor.dry_run_with(game, self.role, &on_screen(stages))
    }
}

fn on_screen(stages: &[Vec<Stage>]) -> RocketDesign {
    RocketDesign { id: RocketDesignId(0), name: String::new(), stage_groups: stages.to_vec() }
}

impl App {
    /// The designer, blank, on a new draft for a role of `back`.
    pub(super) fn design_for_mission(&mut self, back: ScriptEditorState, want: NewDraft) {
        let project = self.game.player_company.next_rocket_project_id.mint();
        let mut editor = back.clone();
        let role = editor.set_role(&self.game, want.role, project, &want.name, want.start);
        self.open_draft(RocketDesignerState::new(want.name), editor, back, role, project);
    }

    /// The designer on the draft a role flies. Hands the editor back,
    /// with the reason, when what it flies is not one.
    pub(super) fn edit_role_draft(&mut self, back: ScriptEditorState, role: RoleId) {
        let id = back.script.roles[role.0].project;
        let company = &self.game.player_company;
        let project = company.rocket_projects.iter().find(|rp| rp.project_id == id);
        let Some(project) = project.filter(|rp| rp.is_proposed()) else {
            self.status_message = Some(not_a_draft(project));
            self.input_mode = InputMode::ScriptEditor { state: Box::new(back) };
            return;
        };
        let state = RocketDesignerState::on_project(project, company, DesignerMode::New);
        self.open_draft(state, back.clone(), back, role, id);
    }

    fn open_draft(
        &mut self, mut state: RocketDesignerState, editor: ScriptEditorState, back: ScriptEditorState,
        role: RoleId, project: RocketProjectId,
    ) {
        // The designer's own scratchpad starts at the role's first
        // flight: what it carries, from where, to where.
        if let Some(task) = editor.role_task(&self.game, role, &on_screen(&state.stage_groups)) {
            state.payload_kg = task.load_kg;
            if let Some((from, to)) = task.flight {
                (state.launch_from, state.destination) = (from.location().id, to.location().id);
            }
        }
        let before = back.dry_run(&self.game);
        let engines = self.game.player_company.engine_projects.iter().filter(|ep| ep.is_proposed()).cloned().collect();
        state.draft = Some(Box::new(DraftSession { editor, back, role, project, before, engines }));
        self.input_mode = InputMode::designer(Box::new(state));
    }

    /// `[D]`: the draft is what is on screen, and the role flies it.
    pub(super) fn save_draft(&mut self, state: RocketDesignerState, session: DraftSession) {
        for id in state.unused_created_engines() {
            self.game.player_company.delete_proposed(ProjectRef::Engine(id));
        }
        self.status_message = Some(format!("Saved the draft of {}. [G] sends it to be researched", state.rocket_name));
        self.game.player_company.save_rocket_draft(session.project, state.rocket_name, state.stage_groups, &self.game.balance);
        // Another draft may fly an engine that was changed here.
        self.game.refresh_rocket_engines();
        self.input_mode = InputMode::ScriptEditor { state: Box::new(session.editor) };
    }

    /// `Esc`: nothing happened.
    pub(super) fn cancel_draft(&mut self, created: Vec<EngineProjectId>, session: DraftSession) {
        let company = &mut self.game.player_company;
        for id in created {
            company.delete_proposed(ProjectRef::Engine(id));
        }
        for was in session.engines {
            if let Some(ep) = company.find_engine_project_mut(was.project_id) {
                *ep = was;
            }
        }
        self.status_message = Some("Design changes dropped".into());
        self.input_mode = InputMode::ScriptEditor { state: Box::new(session.back) };
    }

    /// `[G]`: the draft a role flies becomes a project like any other,
    /// with the draft engines it uses.
    pub(super) fn research_role_draft(&mut self, project: RocketProjectId) {
        let events = self.game.player_company.start_draft(project);
        let company = &self.game.player_company;
        let rp = company.rocket_projects.iter().find(|rp| rp.project_id == project);
        self.status_message = Some(match (events.is_empty(), rp) {
            (false, Some(rp)) => format!("{} is in design: give it teams on the Rockets tab", rp.design.name),
            _ => not_a_draft(rp),
        });
        for event in events {
            self.game.log(event);
        }
    }
}

fn not_a_draft(project: Option<&crate::rocket_project::RocketProject>) -> String {
    match project {
        Some(rp) => format!("{} is past the draft: change it on the Rockets tab", rp.design.name),
        None => "That role has no design".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_project::PropellantPreset;
    use crate::game_state::tests::missions::apollo;
    use crate::ui::modals::help_tests::render;

    fn press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.handle_key(match c {
                '⏎' => KeyCode::Enter,
                '⎋' => KeyCode::Esc,
                '↑' => KeyCode::Up,
                '↓' => KeyCode::Down,
                '←' => KeyCode::Left,
                '→' => KeyCode::Right,
                c => KeyCode::Char(c),
            });
        }
    }

    fn designer(app: &App) -> &RocketDesignerState {
        let InputMode::RocketDesigner { state, .. } = &app.input_mode else { panic!("{:?}", app.input_mode) };
        state
    }

    fn editor(app: &App) -> &ScriptEditorState {
        let InputMode::ScriptEditor { state } = &app.input_mode else { panic!("{:?}", app.input_mode) };
        state
    }

    /// The Apollo script open in the editor, cursor on the lander.
    fn at_the_lander() -> App {
        let (mut game, script) = apollo();
        game.player_company.mission_scripts.push(script);
        // The fixture numbers its own rockets and engines.
        game.player_company.next_rocket_project_id = crate::id::IdAllocator::starting_at(100);
        game.player_company.next_engine_id = crate::id::IdAllocator::starting_at(100);
        let mut app = App::new(game);
        app.active_tab = Tab::Missions;
        app.focused_pane = FocusedPane::Content;
        press(&mut app, "⏎←↓↓");
        app
    }

    /// From the engine picker, a new engine, left as it comes.
    fn new_engine(app: &mut App) {
        let rows = app.available_engines(designer(app)).len();
        press(app, &"↓".repeat(rows));
        press(app, "⏎⎋");
    }

    /// The lander replaced with a drafted one-stage rocket on a drafted
    /// engine.
    fn with_draft() -> (App, RocketProjectId) {
        let mut app = at_the_lander();
        press(&mut app, "⏎nEagle⏎a");
        new_engine(&mut app);
        press(&mut app, "d");
        let id = editor(&app).script.roles[2].project;
        (app, id)
    }

    fn project(app: &App, id: RocketProjectId) -> &crate::rocket_project::RocketProject {
        app.game.player_company.rocket_projects.iter().find(|rp| rp.project_id == id).unwrap()
    }

    /// The whole loop: a new design from the role, its effect on the
    /// mission while it is drawn, back and forth, and to research.
    #[test]
    fn a_rocket_is_designed_inside_the_mission() {
        let mut app = at_the_lander();
        press(&mut app, "⏎nEagle⏎");
        // What the role does is what the designer starts from.
        let state = designer(&app);
        assert_eq!((state.payload_kg, state.launch_from, state.destination), (0.0, "lunar_orbit", "lunar_surface"));
        assert!(render(&app, 120, 40).contains("Add a stage to see the mission"));
        press(&mut app, "a");
        new_engine(&mut app);
        for (w, h) in [(20, 8), (60, 14)] {
            render(&app, w, h); // too small to read, not to draw
        }
        for (w, h) in [(80, 24), (120, 40)] {
            let screen = render(&app, w, h);
            // The lander as it first comes is too much for the Saturn;
            // what everything else has left still shows.
            assert!(screen.contains("Lunar landing: LEM   does not close") && screen.contains("1 ✗ Saturn cannot reach"), "{screen}");
            assert!(screen.contains("6 ✗ LEM cannot land") && screen.contains("12 CSM → EARTH  ?"), "{screen}");
        }
        press(&mut app, "d");

        let id = editor(&app).script.roles[2].project;
        assert!(project(&app, id).is_proposed());
        assert_eq!(editor(&app).script.roles[2].name, "LEM", "the role is the same role");
        assert!(render(&app, 120, 40).contains("Eagle (draft)"));
        let company = &app.game.player_company;
        assert!(company.visible_rocket_projects().all(|(_, rp)| rp.project_id != id), "not on the Rockets tab");
        assert_eq!(company.visible_engine_projects().count(), 0, "nor its engine on the Engines tab");
        assert_eq!(company.engine_projects.len(), 1);

        // Again, with every edit open.
        let was = project(&app, id).design.total_mass_kg();
        press(&mut app, "e+++d");
        assert!(project(&app, id).design.total_mass_kg() > was);
        assert_eq!(app.game.player_company.rocket_projects.iter().filter(|rp| rp.project_id == id).count(), 1);

        press(&mut app, "g");
        assert!(matches!(project(&app, id).status, crate::project::DesignStatus::InDesign { work_completed, .. } if work_completed == 0.0));
        assert_eq!(app.game.player_company.visible_engine_projects().count(), 1, "its engine goes with it");
        assert_eq!(editor(&app).script.roles[2].project, id, "the role still flies it");
        press(&mut app, "e");
        assert!(app.status_message.as_deref().is_some_and(|m| m.contains("Rockets tab")), "{:?}", app.status_message);
        press(&mut app, "g");
        assert_eq!(app.game.player_company.visible_engine_projects().count(), 1);
    }

    /// A heavier lander costs the ships that carry it, and the strip
    /// says how much on each flight.
    #[test]
    fn the_strip_shows_what_a_change_costs() {
        let mut app = at_the_lander();
        let lem = &mut app.game.player_company.rocket_projects[2];
        lem.status = crate::project::DesignStatus::Proposed { work_required: 1.0 };
        press(&mut app, "e");
        let screen = render(&app, 120, 40);
        assert!(screen.contains("11 days · closes") && screen.contains("1 Saturn → LEO  462 ·"), "{screen}");
        // The fixture's lander has a dry mass written by hand; the first
        // edit builds it properly, and it comes out heavier.
        press(&mut app, "-");
        let screen = render(&app, 120, 40);
        let change = |flight: &str| screen.split(flight).nth(1).unwrap_or_else(|| panic!("{flight}:\n{screen}")).split(')').next().unwrap().to_string();
        assert!(change("1 Saturn → LEO").contains("(-"), "{screen}");
        assert!(change("4 CSM → LLO").contains("(-"), "{screen}");
        // Dropped and opened again, nothing has changed.
        press(&mut app, "⎋e");
        assert!(!render(&app, 120, 40).contains(" (-"));
    }

    /// `Esc` drops everything since the designer was opened, down to an
    /// engine changed in place, and a design never saved.
    #[test]
    fn esc_in_the_designer_changes_nothing() {
        let mut app = at_the_lander();
        let (script, engines) = (editor(&app).script.clone(), app.game.player_company.engine_projects.len());
        press(&mut app, "⏎nEagle⏎a");
        new_engine(&mut app);
        press(&mut app, "⎋");
        assert_eq!(editor(&app).script, script);
        assert_eq!(app.game.player_company.engine_projects.len(), engines);
        assert!(app.game.player_company.rocket_projects.iter().all(|rp| !rp.is_proposed()));

        let (mut app, id) = with_draft();
        let was = project(&app, id).design.clone();
        let engine = app.game.player_company.engine_projects[0].design.clone();
        press(&mut app, "e⏎e↓↓→⎋+");
        assert_ne!(app.game.player_company.engine_projects[0].design, engine, "fixture premise: the engine was changed");
        press(&mut app, "⎋");
        assert_eq!(app.game.player_company.engine_projects[0].design, engine);
        assert_eq!(serde_json::to_value(&project(&app, id).design).unwrap(), serde_json::to_value(&was).unwrap());
    }

    /// A new role can be a new design from the start, and what carries
    /// it feels its weight.
    #[test]
    fn a_new_role_with_a_new_design() {
        let mut app = at_the_lander();
        press(&mut app, "an");
        let EditorSub::Pick { rows, .. } = &editor(&app).sub else { panic!("{:?}", editor(&app).sub) };
        let on_lem = rows.iter().position(|r| r.label == "Aboard LEM").unwrap();
        press(&mut app, &"↓".repeat(on_lem));
        press(&mut app, "⏎Rover⏎a");
        new_engine(&mut app);
        press(&mut app, "d");
        let state = editor(&app);
        assert_eq!((state.script.roles[3].name.as_str(), state.left), ("Rover", 3));
        assert_eq!(state.script.roles[3].start, crate::mission::RoleStart::CarriedBy(RoleId(2)));
        // The role that carries it is now designed to carry it.
        let task = state.role_task(&app.game, RoleId(2), &project(&app, state.script.roles[2].project).design).unwrap();
        assert_eq!(task.load_kg, project(&app, state.script.roles[3].project).design.total_mass_kg());
    }

    /// Two drafts on one draft engine: a change made for one reaches
    /// the other.
    #[test]
    fn a_shared_draft_engine_changes_for_both() {
        let (mut app, first) = with_draft();
        press(&mut app, "↑⏎nColumbia⏎a");
        assert_eq!(app.available_engines(designer(&app)).len(), 1 + app.game.player_company.contracted_engines.len());
        press(&mut app, "⏎⏎e↓↓→⎋d");
        let engine = |id| project(&app, id).design.stage_groups[0][0].engine.clone();
        let second = editor(&app).script.roles[1].project;
        assert_ne!(first, second);
        assert_eq!(engine(first).id, engine(second).id);
        assert_eq!(engine(first).propellant_mix, engine(second).propellant_mix);
        assert_ne!(app.game.player_company.engine_projects[0].spec.preset, PropellantPreset::Kerolox);
    }

    /// Drafts are in the save with the script that uses them, and go
    /// when nothing does.
    #[test]
    fn drafts_live_as_long_as_a_script_uses_them() {
        let (mut app, id) = with_draft();
        press(&mut app, "⎋c");
        let engines = app.game.player_company.engine_projects.len();
        let path = std::env::temp_dir().join(format!("rocket_tycoon_drafts_{}.json", std::process::id()));
        crate::save::save_game(&app.game, &path).unwrap();
        let back = crate::save::load_game(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(back.player_company.rocket_projects.iter().any(|rp| rp.project_id == id && rp.is_proposed()));
        assert_eq!(back.player_company.engine_projects.len(), engines);

        press(&mut app, "xy");
        assert!(project(&app, id).is_proposed(), "the other script still flies it");
        press(&mut app, "xy");
        assert!(app.game.player_company.mission_scripts.is_empty());
        assert!(app.game.player_company.rocket_projects.iter().all(|rp| rp.project_id != id));
        assert_eq!(app.game.player_company.engine_projects.len(), engines - 1);
    }

    /// Swapped out of its role, a draft can be picked again until the
    /// editor is left; then it is gone.
    #[test]
    fn a_draft_swapped_out_goes_when_the_editor_is_left() {
        let (mut app, id) = with_draft();
        press(&mut app, "⏎");
        let EditorSub::Pick { rows, .. } = &editor(&app).sub else { panic!() };
        assert!(rows.iter().any(|r| r.label == "Eagle" && r.note == "draft"));
        let lem = rows.iter().position(|r| r.label == "LEM").unwrap();
        press(&mut app, &"↓".repeat(lem));
        press(&mut app, "⏎");
        assert!(app.game.player_company.rocket_projects.iter().any(|rp| rp.project_id == id));
        press(&mut app, "⎋");
        assert!(app.game.player_company.rocket_projects.iter().all(|rp| rp.project_id != id));
    }

    /// Nothing outside the mission sees a draft: it wins no bids, and
    /// its engine is not offered to a rocket that would wait on it
    /// forever.
    #[test]
    fn a_draft_is_nobody_elses() {
        let (app, id) = with_draft();
        let mut draft = project(&app, id).clone();
        let saturn = app.game.player_company.rocket_projects[0].design.clone();
        draft.design = saturn;
        let leo = crate::contract::Mission::to("leo");
        assert!(!app.game.mission_can_serve(&draft, &leo, 1_000.0));
        draft.status = crate::project::DesignStatus::Testing { work_completed: 0.0 };
        assert!(app.game.mission_can_serve(&draft, &leo, 1_000.0), "fixture premise: it could, were it built");

        let other = RocketDesignerState::new("Other".into());
        assert_eq!(app.available_engines(&other).len(), app.game.player_company.contracted_engines.len());
    }
}
