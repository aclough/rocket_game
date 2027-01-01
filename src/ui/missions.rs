//! The Missions tab and the missions on the Launches tab
//! (28_1_MISSIONS_TAB.md §2, §6): launching a saved script with its
//! picks, copying and deleting scripts, and clearing missions that are
//! over.

use super::modals::reachable_destinations;
use super::*;
use crate::contract::ContractId;
use crate::game_state::SpacecraftId;
use crate::mission::{ContractSlotId, MissionScript, RoleId, RoleStart, RunState};

/// One thing to choose before a script can fly: `options` in order, and
/// the one chosen. `None` is a slot flown empty, or a parked role with
/// no spacecraft to play it.
#[derive(Debug, Clone)]
pub struct LaunchPick<K, V> {
    pub what: K,
    pub options: Vec<V>,
    pub chosen: Option<usize>,
}

impl<K, V: Copy> LaunchPick<K, V> {
    pub fn choice(&self) -> Option<V> {
        self.chosen.map(|i| self.options[i])
    }
}

/// The launch dialog of a script: which spacecraft plays each parked
/// role, and which contract fills each slot. The game is paused under
/// it, so the options do not go stale.
#[derive(Debug, Clone)]
pub struct MissionLaunchState {
    pub script: MissionScript,
    pub parked: Vec<LaunchPick<RoleId, SpacecraftId>>,
    pub contracts: Vec<LaunchPick<ContractSlotId, ContractId>>,
    /// Row over the parked roles, then the slots.
    pub cursor: usize,
}

impl MissionLaunchState {
    pub fn new(game: &GameState, script: &MissionScript) -> Self {
        let parked = script.roles.iter().enumerate()
            .filter(|(_, r)| r.start == RoleStart::Parked)
            .map(|(i, r)| {
                let options = game.spacecraft_free_for(r.project);
                let chosen = (!options.is_empty()).then_some(0);
                LaunchPick { what: RoleId(i), options, chosen }
            }).collect();
        let contracts = script.contracts.iter().enumerate()
            .map(|(i, slot)| LaunchPick { what: ContractSlotId(i), options: game.contracts_free_for_slot(slot), chosen: None })
            .collect();
        let mut state = MissionLaunchState { script: script.clone(), parked, contracts, cursor: 0 };
        state.choose_contracts(game);
        state
    }

    /// Start each slot on the contract due soonest that the mission
    /// could launch with; one that none fits starts empty.
    fn choose_contracts(&mut self, game: &GameState) {
        for slot in 0..self.contracts.len() {
            let due = |id: ContractId| game.player_company.active_contracts.iter().find(|c| c.id == id).map(|c| c.deadline);
            let mut order: Vec<usize> = (0..self.contracts[slot].options.len()).collect();
            order.sort_by_key(|i| due(self.contracts[slot].options[*i]));
            for i in order {
                self.contracts[slot].chosen = Some(i);
                if game.check_mission(&self.script, &self.parked_choices(), &self.contract_choices()).is_ok() {
                    break;
                }
                self.contracts[slot].chosen = None;
            }
        }
    }

    pub fn rows(&self) -> usize {
        self.parked.len() + self.contracts.len()
    }

    pub fn parked_choices(&self) -> Vec<(RoleId, SpacecraftId)> {
        self.parked.iter().filter_map(|p| Some((p.what, p.choice()?))).collect()
    }

    pub fn contract_choices(&self) -> Vec<(ContractSlotId, ContractId)> {
        self.contracts.iter().filter_map(|p| Some((p.what, p.choice()?))).collect()
    }

    /// Step the row under the cursor to its next or previous option. A
    /// contract slot has "empty" among them.
    fn cycle(&mut self, forward: bool) {
        if let Some(p) = self.parked.get_mut(self.cursor) {
            let all: Vec<usize> = (0..p.options.len()).collect();
            p.chosen = p.chosen.and_then(|c| wrap_cycle(&all, c, forward));
        } else if let Some(p) = self.contracts.get_mut(self.cursor - self.parked.len()) {
            let all: Vec<Option<usize>> = std::iter::once(None).chain((0..p.options.len()).map(Some)).collect();
            p.chosen = wrap_cycle(&all, p.chosen, forward).flatten();
        }
    }
}

impl App {
    pub(super) fn handle_missions_key(&mut self, key: KeyCode) {
        let selected = self.selected_item;
        if matches!(key, KeyCode::Char('n') | KeyCode::Char('N')) {
            return self.new_mission_script();
        }
        let Some(script) = self.game.player_company.mission_scripts.get(selected) else { return };
        match key {
            // The listing of a long script, on a short screen. The pane
            // stops it at the end.
            KeyCode::PageDown => self.content_scroll = (self.content_scroll + 5).min(script.steps.len() + script.roles.len()),
            KeyCode::PageUp => self.content_scroll = self.content_scroll.saturating_sub(5),
            KeyCode::Enter => {
                let state = Box::new(ScriptEditorState::edit(&self.game, selected));
                self.enter_modal(InputMode::ScriptEditor { state });
            }
            KeyCode::Char('l') | KeyCode::Char('L') => {
                let state = Box::new(MissionLaunchState::new(&self.game, script));
                self.enter_modal(InputMode::MissionLaunch { state });
            }
            KeyCode::Char('c') | KeyCode::Char('C') => {
                let name = self.game.player_company.copy_mission_script(selected);
                self.status_message = Some(format!("Copied as {name}"));
                self.selected_item = selected + 1;
            }
            KeyCode::Char('x') | KeyCode::Char('X') => {
                self.enter_modal(InputMode::ConfirmDeleteScript { index: selected });
            }
            _ => {}
        }
    }

    pub(super) fn handle_mission_launch_key(&mut self, key: KeyCode) {
        let InputMode::MissionLaunch { state } = &mut self.input_mode else { return };
        match key {
            KeyCode::Esc => self.exit_modal(),
            KeyCode::Up => cursor_up(&mut state.cursor),
            KeyCode::Down => {
                let rows = state.rows();
                cursor_down(&mut state.cursor, rows);
            }
            KeyCode::Left => state.cycle(false),
            KeyCode::Right => state.cycle(true),
            KeyCode::Enter => {
                let state = state.clone();
                // A refusal is already on the dialog, which draws the
                // same check; it stays open on it.
                let Ok(id) = self.game.start_mission(&state.script, &state.parked_choices(), &state.contract_choices()) else {
                    return;
                };
                self.exit_modal();
                let runs = &self.game.mission_runs;
                let at = runs.iter().position(|r| r.id == id).expect("just started");
                self.status_message = Some(match &runs[at].state {
                    RunState::Stopped { reason, .. } => format!("{} stopped: {reason}", state.script.name),
                    _ => format!("{} is under way", state.script.name),
                });
                self.active_tab = Tab::Launches;
                self.focused_pane = FocusedPane::Content;
                self.content_scroll = 0;
                self.selected_item = self.game.player_company.manufacturing.inventory.rockets.len() + at;
            }
            _ => {}
        }
    }

    pub(super) fn handle_confirm_delete_script_key(&mut self, index: usize, key: KeyCode) {
        self.exit_modal();
        if !matches!(key, KeyCode::Char('y') | KeyCode::Char('Y')) {
            self.status_message = Some("Cancelled".into());
            return;
        }
        let scripts = &mut self.game.player_company.mission_scripts;
        if index < scripts.len() {
            let gone = scripts.remove(index);
            self.status_message = Some(format!("Deleted {}", gone.name));
            let len = scripts.len();
            self.game.player_company.sweep_drafts();
            clamp_cursor(&mut self.selected_item, len);
        }
    }

    /// The mission under the Launches cursor, whose list runs over the
    /// ready rockets, the missions and then the spacecraft
    /// (29_SPACECRAFT_UI.md §3).
    pub fn selected_mission_run(&self) -> Option<usize> {
        let rockets = self.game.player_company.manufacturing.inventory.rockets.len();
        self.selected_item.checked_sub(rockets).filter(|i| *i < self.game.mission_runs.len())
    }

    /// The spacecraft under the Launches cursor.
    pub fn selected_spacecraft(&self) -> Option<usize> {
        let above = self.game.player_company.manufacturing.inventory.rockets.len() + self.game.mission_runs.len();
        self.selected_item.checked_sub(above).filter(|i| *i < self.game.spacecraft.len())
    }

    /// Launches keys that act on the spacecraft under the cursor.
    /// Whether the key was for it.
    pub(super) fn handle_spacecraft_key(&mut self, index: usize, key: KeyCode) -> bool {
        let KeyCode::Char(c) = key else { return false };
        let id = self.game.spacecraft[index].id;
        match c.to_ascii_lowercase() {
            'f' => self.fly_from(index),
            'd' => self.dock_from(index),
            'u' => self.undock_from(index),
            'c' => self.open_cargo_loading(Some(index)),
            't' => self.open_cargo_transfer(Some(index)),
            'p' => self.plan_with_spacecraft(index),
            'x' => {
                if self.held_by_mission(index) {
                    return true;
                }
                // One with nothing aboard and nowhere to go is no loss.
                let sc = &self.game.spacecraft[index];
                if sc.payloads.is_empty() && reachable_destinations(sc).is_empty() {
                    self.remove_spacecraft(id);
                } else {
                    self.enter_modal(InputMode::ConfirmRemoveSpacecraft { id });
                }
            }
            'n' => {
                let buffer = self.game.spacecraft[index].name.clone();
                self.enter_modal(InputMode::SpacecraftName { id, buffer });
            }
            _ => return false,
        }
        true
    }

    /// Launches keys with the cursor on a mission. Whether the key was
    /// for it.
    pub(super) fn handle_mission_run_key(&mut self, run: usize, key: KeyCode) -> bool {
        match key {
            KeyCode::Enter => {
                let id = self.game.mission_runs[run].id;
                self.enter_modal(InputMode::MissionRunDetail { id });
            }
            KeyCode::Char('x') | KeyCode::Char('X') => {
                if self.game.mission_runs[run].is_running() {
                    self.status_message = Some("That mission is still flying".into());
                } else {
                    let gone = self.game.mission_runs.remove(run);
                    self.status_message = Some(format!("Cleared {}", gone.script.name));
                    let len = self.list_len_for(Tab::Launches);
                    clamp_cursor(&mut self.selected_item, len);
                }
            }
            KeyCode::Char('l') | KeyCode::Char('L') | KeyCode::Char('k') | KeyCode::Char('K') => {
                self.status_message = Some("Select a ready rocket to launch".into());
            }
            _ => return false,
        }
        true
    }

    /// Whether the spacecraft at `index` of the fleet belongs to a
    /// running mission, which alone may fly, dock, undock or load it; says so.
    pub(super) fn held_by_mission(&mut self, index: usize) -> bool {
        let sc = &self.game.spacecraft[index];
        let Some(run) = self.game.vehicle_on_mission(sc.rocket.id) else { return false };
        self.status_message = Some(format!("{} is on a mission: {}", sc.name, run.script.name));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_state::tests::missions::{apollo, comsat, tug_and_comsat, tug_again};
    use crate::ui::modals::help_tests::render;

    fn on_missions((mut game, script): (GameState, MissionScript)) -> App {
        game.player_company.mission_scripts.push(script);
        let mut app = App::new(game);
        app.active_tab = Tab::Missions;
        app.focused_pane = FocusedPane::Content;
        app
    }

    fn press(app: &mut App, keys: &[KeyCode]) {
        for k in keys {
            app.handle_key(*k);
        }
    }

    /// Days pass until the first mission is over.
    fn fly_out(app: &mut App) {
        for _ in 0..60 {
            if !app.game.mission_runs[0].is_running() {
                return;
            }
            app.game.advance_day();
        }
        panic!("{:?}", app.game.mission_runs[0].state);
    }

    #[test]
    fn a_script_shows_its_roles_margins_and_hardware() {
        let mut app = on_missions(apollo());
        for (w, h) in [(80, 40), (120, 40)] {
            let screen = render(&app, w, h);
            for text in ["Lunar landing", "closes", "CSM, on Saturn", "Fly      LEM → Lunar Surface", "Δv left", "LEM 1/1"] {
                assert!(screen.contains(text), "{text} missing at {w}:\n{screen}");
            }
        }
        // On a short screen the end is a page or two away.
        let last = "Fly      CSM → Earth Surface";
        assert!(!render(&app, 80, 24).contains(last) && render(&app, 80, 24).contains("[PgDn] more"));
        press(&mut app, &[KeyCode::PageDown; 4]);
        let screen = render(&app, 80, 24);
        assert!(screen.contains(last) && !screen.contains("[PgDn] more"), "{screen}");
        press(&mut app, &[KeyCode::PageUp; 4]);

        // A lander that cannot get back up is named, with its reason.
        app.game.player_company.rocket_projects[2].design.stage_groups[0][0].propellant_mass_kg = 6_500.0;
        app.game.player_company.manufacturing.inventory.rockets.pop();
        let screen = render(&app, 120, 40);
        for text in ["does not close", "LEM cannot reach Lunar Orbit", "LEM 0/1"] {
            assert!(screen.contains(text), "{text} missing:\n{screen}");
        }
    }

    /// The whole of §6 from the keyboard: pick the contract, launch,
    /// land on the mission in Launches, watch it, and clear it.
    #[test]
    fn a_mission_from_the_tab_to_the_bank() {
        let mut app = on_missions(tug_and_comsat());
        press(&mut app, &[KeyCode::Char('l')]);
        let screen = render(&app, 120, 40);
        assert!(screen.contains("Comsat 1") && screen.contains("Ready to launch"), "{screen}");
        press(&mut app, &[KeyCode::Enter]);
        assert!(matches!(app.input_mode, InputMode::Scene(_)), "its launch is shown");
        app.sit_through();
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!((app.active_tab, app.selected_mission_run()), (Tab::Launches, Some(0)));

        let screen = render(&app, 120, 50);
        assert!(screen.contains("step 1/6") && screen.contains("Fly Booster → Low Earth Orbit"), "{screen}");
        assert_eq!(screen.matches("[Comsat by tug]").count(), 1, "its flight is marked");
        press(&mut app, &[KeyCode::Char('x')]);
        assert_eq!(app.game.mission_runs.len(), 1, "a flying mission is not cleared");
        press(&mut app, &[KeyCode::Enter]);
        let screen = render(&app, 120, 40);
        assert!(screen.contains("Comsat 1") && screen.contains("aboard Booster"), "{screen}");
        press(&mut app, &[KeyCode::Esc]);

        fly_out(&mut app);
        assert!(app.game.player_company.active_contracts.is_empty(), "delivered");
        assert!(render(&app, 120, 50).contains("complete"));
        press(&mut app, &[KeyCode::Char('x')]);
        assert!(app.game.mission_runs.is_empty());
        assert_eq!(app.game.player_company.mission_scripts.len(), 1, "the script is kept");
    }

    /// What cannot fly says why on the dialog, and Enter does nothing.
    #[test]
    fn the_launch_dialog_refuses_in_words() {
        let (mut game, script) = tug_and_comsat();
        game.player_company.active_contracts.push(comsat(2, "leo"));
        let mut app = on_missions((game, script));
        // It starts on the one it can fly.
        press(&mut app, &[KeyCode::Char('l')]);
        let screen = render(&app, 120, 40);
        assert!(screen.contains("Comsat 1") && screen.contains("Ready to launch"), "{screen}");
        press(&mut app, &[KeyCode::Right]);
        let screen = render(&app, 120, 40);
        assert!(screen.contains("is wanted at Low Earth Orbit"), "{screen}");
        press(&mut app, &[KeyCode::Enter]);
        assert!(matches!(app.input_mode, InputMode::MissionLaunch { .. }));
        assert!(app.game.mission_runs.is_empty());
        // On past the last contract is back to empty.
        press(&mut app, &[KeyCode::Right]);
        let InputMode::MissionLaunch { state } = &app.input_mode else { panic!() };
        assert!(state.contract_choices().is_empty());
        press(&mut app, &[KeyCode::Esc]);
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    /// Of the contracts it could fly, the launch dialog starts on the
    /// one due soonest.
    #[test]
    fn the_launch_dialog_starts_on_the_contract_due_soonest() {
        let (mut game, script) = tug_and_comsat();
        let mut sooner = game.player_company.active_contracts[0].clone();
        sooner.id = ContractId(2);
        game.player_company.active_contracts[0].deadline = sooner.deadline.add_days(30);
        game.player_company.active_contracts.push(sooner);
        let state = MissionLaunchState::new(&game, &script);
        assert_eq!(state.contract_choices(), vec![(ContractSlotId(0), ContractId(2))]);
    }

    /// Cargo no step delivers can take no contract, and every place the
    /// script is shown says so.
    #[test]
    fn cargo_never_delivered_is_pointed_out() {
        let said = |app: &App, w| {
            let screen = render(app, w, 40);
            // Across the wrap.
            let words: Vec<&str> = screen.split(|c: char| c.is_whitespace() || c == '│').filter(|w| !w.is_empty()).collect();
            words.join(" ").contains("Payload is never delivered")
        };
        assert!(!said(&on_missions(tug_and_comsat()), 120), "delivered");
        let (game, mut script) = tug_and_comsat();
        script.steps.retain(|s| !matches!(s, crate::mission::Step::Deliver { .. }));
        let mut app = on_missions((game, script));
        for w in [80, 120] {
            assert!(said(&app, w), "tab at {w}:\n{}", render(&app, w, 40));
            for key in [KeyCode::Enter, KeyCode::Char('l')] {
                press(&mut app, &[key]);
                assert!(said(&app, w), "{key:?} at {w}:\n{}", render(&app, w, 40));
                press(&mut app, &[KeyCode::Esc]);
            }
        }
    }

    /// A parked role is played by a spacecraft picked at launch, and
    /// the margins are shown for one that could play it.
    #[test]
    fn a_parked_role_is_picked_at_launch() {
        let (game, script, tug) = tug_again();
        let mut app = on_missions((game, script));
        assert!(render(&app, 120, 40).contains("closes"));
        press(&mut app, &[KeyCode::Char('l')]);
        let InputMode::MissionLaunch { state } = &app.input_mode else { panic!() };
        assert_eq!(state.parked_choices(), vec![(RoleId(0), tug)]);
        press(&mut app, &[KeyCode::Enter]);
        app.sit_through();
        assert_eq!(app.game.mission_runs.len(), 1);

        // It is the mission's now: not the player's to fly or dock.
        for key in ['f', 'd'] {
            press(&mut app, &[KeyCode::Char(key)]);
            if matches!(app.input_mode, InputMode::Normal) {
                continue; // docking needs a second spacecraft
            }
            press(&mut app, &[KeyCode::Enter]);
            assert!(app.status_message.as_deref().is_some_and(|m| m.contains("is on a mission")), "{:?}", app.status_message);
            press(&mut app, &[KeyCode::Esc]);
        }
        assert_eq!(app.game.spacecraft.iter().filter(|s| s.id == tug).count(), 1);

        // Nobody to play it: no margins, and the reason.
        let (mut game, script, _) = tug_again();
        game.spacecraft.clear();
        let mut app = on_missions((game, script));
        assert!(render(&app, 120, 40).contains("no spacecraft"), "{}", render(&app, 120, 40));
        press(&mut app, &[KeyCode::Char('l'), KeyCode::Right, KeyCode::Enter]);
        assert!(app.game.mission_runs.is_empty());
    }

    #[test]
    fn scripts_are_copied_and_deleted() {
        let mut app = on_missions(apollo());
        press(&mut app, &[KeyCode::Char('c')]);
        press(&mut app, &[KeyCode::Char('c')]);
        let names = |app: &App| app.game.player_company.mission_scripts.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&app), ["Lunar landing", "Lunar landing 2", "Lunar landing 3"]);
        assert_eq!(app.selected_item, 2, "on the copy");
        press(&mut app, &[KeyCode::Char('x'), KeyCode::Esc]);
        assert_eq!(names(&app).len(), 3, "asked first");
        press(&mut app, &[KeyCode::Char('x'), KeyCode::Char('y')]);
        assert_eq!(names(&app), ["Lunar landing", "Lunar landing 2"]);
        assert_eq!(app.selected_item, 1);
        // Scripts are in the save.
        let saved = serde_json::to_string(&app.game).unwrap();
        let back: GameState = serde_json::from_str(&saved).unwrap();
        assert_eq!(back.player_company.mission_scripts, app.game.player_company.mission_scripts);
    }

    /// A stopped mission says where and why, on its line and inside.
    #[test]
    fn a_stopped_mission_says_why() {
        let mut app = on_missions(apollo());
        press(&mut app, &[KeyCode::Char('l'), KeyCode::Enter]);
        app.sit_through();
        for _ in 0..30 {
            if app.game.mission_runs[0].cursor == 6 {
                break;
            }
            app.game.advance_day();
        }
        app.game.spacecraft.retain(|s| s.name != "CSM 1");
        app.game.advance_day();
        let screen = render(&app, 120, 50);
        assert!(screen.contains("stopped at step 7: CSM was lost"), "{screen}");
        press(&mut app, &[KeyCode::Enter]);
        for (w, h) in [(80, 30), (120, 40)] {
            let screen = render(&app, w, h);
            assert!(screen.contains("CSM was lost") && screen.contains("lost"), "{screen}");
        }
    }

    /// Launches with the cursor on the spacecraft `down` rows into the
    /// fleet, and three in LEO: a tug, another, and one on the Moon.
    fn on_a_spacecraft(down: usize) -> App {
        let (mut game, _, _) = tug_again();
        let first = game.spacecraft[0].clone();
        for (id, name, at) in [(701, "CSM 2", "leo"), (702, "CSM 3", "lunar_surface")] {
            game.spacecraft.push(crate::game_state::Spacecraft {
                id: crate::game_state::SpacecraftId(id), name: name.into(),
                location: crate::location::LocationId::of(at),
                rocket: first.design.instantiate(crate::rocket::RocketId(id), 0.0), ..first.clone()
            });
        }
        let mut app = App::new(game);
        app.active_tab = Tab::Launches;
        app.focused_pane = FocusedPane::Content;
        let rockets = app.game.player_company.manufacturing.inventory.rockets.len();
        press(&mut app, &vec![KeyCode::Down; rockets + down]);
        assert_eq!(app.selected_spacecraft(), Some(down));
        app
    }

    fn names(app: &App) -> Vec<&str> {
        app.game.spacecraft.iter().map(|s| s.name.as_str()).collect()
    }

    /// With the cursor on a spacecraft the keys act on that one, with no
    /// asking which (29_SPACECRAFT_UI.md §3).
    #[test]
    fn launches_keys_act_on_the_spacecraft_under_the_cursor() {
        let key = |c| KeyCode::Char(c);
        let mut app = on_a_spacecraft(1);
        assert!(render(&app, 120, 40).lines().any(|l| l.contains("▶ ◆ CSM 2")));
        press(&mut app, &[key('f')]);
        assert!(matches!(app.input_mode, InputMode::FlySelectDestination { spacecraft_index: 1, .. }));
        press(&mut app, &[KeyCode::Esc]);

        // Docked, it is gone from the list; the cursor stays on it.
        press(&mut app, &[key('d')]);
        assert!(matches!(&app.input_mode, InputMode::DockSelectLarge { small_idx: 1, candidates, .. } if *candidates == [0]));
        press(&mut app, &[KeyCode::Enter]);
        assert!(matches!(app.input_mode, InputMode::Scene(_)), "they are seen to meet");
        app.sit_through();
        assert_eq!(app.status_message.as_deref(), Some("Docked"));
        assert_eq!(names(&app), ["CSM 1", "CSM 3"]);
        press(&mut app, &[key('u')]);
        assert_eq!(app.status_message.as_deref(), Some("Nothing is docked to CSM 3"));
        press(&mut app, &[KeyCode::Up, key('p')]);
        assert_eq!(app.status_message.as_deref(), Some("CSM 1 is carrying something, and a mission takes it empty"));
        press(&mut app, &[key('u')]);
        assert!(matches!(app.input_mode, InputMode::UndockSelectPayload { carrier_idx: 0, .. }));
        press(&mut app, &[KeyCode::Enter]);
        assert_eq!(names(&app), ["CSM 1", "CSM 3", "CSM 2"]);

        // Only what can be collected where it is.
        press(&mut app, &[key('c')]);
        assert_eq!(app.status_message.as_deref(), Some("There is no cargo to collect where CSM 1 is"));
        press(&mut app, &[KeyCode::Down, key('c')]);
        let InputMode::CargoPick { rows, .. } = &app.input_mode else { panic!("{:?}", app.input_mode) };
        assert!(!rows.is_empty() && rows.iter().all(|r| r.label.starts_with("CSM 3")));
        press(&mut app, &[KeyCode::Esc]);

        // Flown off the end of the list, the cursor comes back onto it.
        press(&mut app, &[KeyCode::Down, key('f'), KeyCode::Enter]);
        assert_eq!((names(&app).len(), app.selected_spacecraft()), (2, Some(1)));

        // On a rocket, they ask which, as ever.
        app.selected_item = 0;
        press(&mut app, &[key('f')]);
        assert!(matches!(app.input_mode, InputMode::FlySelectSpacecraft { .. }));
    }

    /// `[P]` on a spacecraft: a mission with it, parked where it is.
    #[test]
    fn a_mission_is_planned_with_the_spacecraft_under_the_cursor() {
        use crate::ui::script_editor::Planning;
        let mut app = on_a_spacecraft(2);
        press(&mut app, &[KeyCode::Char('p')]);
        let InputMode::ScriptEditor { state } = &app.input_mode else { panic!("{:?}", app.input_mode) };
        assert_eq!(state.script.roles.len(), 1);
        assert_eq!(state.script.roles[0].start, crate::mission::RoleStart::Parked);
        assert_eq!(state.planning, [Planning::Spacecraft(crate::game_state::SpacecraftId(702))]);
        press(&mut app, &[KeyCode::Esc]);
        assert!(matches!(app.input_mode, InputMode::Normal), "nothing to lose yet");
    }

    /// `[N]` renames it, and `[X]` removes it with what is docked to it,
    /// once `[Y]` says so (29_SPACECRAFT_UI.md §4).
    #[test]
    fn a_spacecraft_is_renamed_and_removed() {
        let key = |c| KeyCode::Char(c);
        let mut app = on_a_spacecraft(1);
        press(&mut app, &[key('n'), key('b'), KeyCode::Enter]);
        assert_eq!(names(&app), ["CSM 1", "CSM 2b", "CSM 3"]);
        press(&mut app, &[key('n')]);
        press(&mut app, &[KeyCode::Backspace; 6]);
        press(&mut app, &[KeyCode::Enter]);
        assert_eq!(names(&app)[1], "CSM 2b", "never without a name");

        press(&mut app, &[key('d'), KeyCode::Enter]);
        app.sit_through();
        press(&mut app, &[KeyCode::Up, key('x')]);
        let screen = render(&app, 80, 24);
        assert!(screen.contains("Remove CSM 1 at Low Earth Orbit?") && screen.contains("CSM 2b"), "{screen}");
        let money = app.game.player_company.money;
        press(&mut app, &[KeyCode::Enter]);
        assert_eq!(names(&app), ["CSM 1", "CSM 3"], "only [Y] does it");
        press(&mut app, &[key('x'), key('y')]);
        assert_eq!(names(&app), ["CSM 3"]);
        assert_eq!(app.game.player_company.money, money);
        assert!(app.game.event_log.recent(1).iter().any(|(_, e)| e.to_string() == "Removed: CSM 1 at Low Earth Orbit"));
    }

    /// A spent one with nothing aboard goes without asking; with
    /// something aboard, or somewhere it can still get to, it asks.
    #[test]
    fn a_spent_empty_spacecraft_is_removed_without_asking() {
        let mut app = on_a_spacecraft(1);
        let spend = |app: &mut App, i: usize| for s in app.game.spacecraft[i].rocket.stage_states.iter_mut().flatten() {
            s.propellant_remaining_kg = 0.0;
        };
        press(&mut app, &[KeyCode::Char('x')]);
        assert!(matches!(app.input_mode, InputMode::ConfirmRemoveSpacecraft { .. }), "it can still fly");
        press(&mut app, &[KeyCode::Esc]);

        spend(&mut app, 1);
        app.game.spacecraft[1].payloads.push(crate::flight::Payload::TestMass { mass_kg: 1.0 });
        press(&mut app, &[KeyCode::Char('x')]);
        assert!(matches!(app.input_mode, InputMode::ConfirmRemoveSpacecraft { .. }), "it has something aboard");
        press(&mut app, &[KeyCode::Esc]);

        app.game.spacecraft[1].payloads.clear();
        press(&mut app, &[KeyCode::Char('x')]);
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!(names(&app), ["CSM 1", "CSM 3"]);
        assert_eq!(app.status_message.as_deref(), Some("Removed CSM 2"));
    }

    /// One on a running mission stays, and so does one that carries it.
    #[test]
    fn a_spacecraft_on_a_mission_is_not_removed() {
        let mut app = on_missions(apollo());
        press(&mut app, &[KeyCode::Char('l'), KeyCode::Enter]);
        let on_mission = |app: &App| app.game.spacecraft.iter()
            .find(|s| app.game.vehicle_on_mission(s.rocket.id).is_some()).map(|s| s.id);
        for _ in 0..30 {
            if on_mission(&app).is_some() {
                break;
            }
            app.game.advance_day();
        }
        let id = on_mission(&app).expect("one parks along the way");
        assert!(app.game.remove_spacecraft(id).unwrap_err().contains("is on a mission"));

        // Aboard one that is not itself on the mission.
        let i = app.game.spacecraft.iter().position(|s| s.id == id).unwrap();
        let sc = app.game.spacecraft[i].clone();
        let carrier = &mut app.game.spacecraft[i];
        carrier.rocket.id = crate::rocket::RocketId(9_000);
        carrier.payloads = vec![crate::flight::Payload::Spacecraft {
            deploy_at: None, design: sc.design, rocket: sc.rocket, nested_payloads: sc.payloads, name: sc.name,
            rocket_project_id: sc.rocket_project_id, rocket_flaws: sc.rocket_flaws, stage_engine_flaws: sc.stage_engine_flaws,
        }];
        assert!(app.game.remove_spacecraft(id).unwrap_err().contains("is on a mission"));
        app.game.mission_runs[0].state = crate::mission::RunState::Done;
        let fleet = app.game.spacecraft.len();
        assert!(app.game.remove_spacecraft(id).is_ok());
        assert_eq!(app.game.spacecraft.len(), fleet - 1);
    }
}
