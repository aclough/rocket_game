//! Cargo by hand on the Launches tab (28_2_DOCKING_AND_CARGO.md
//! §3.2.1): `[C]` collects it where it is found, `[T]` moves it between
//! docked spacecraft or puts it off. Each is one list of everything
//! that can be done now.

use super::text_field::{edit_text_field, FieldEdit, FieldKind};
use super::*;
use crate::cargo::{CargoKind, LoadFor};
use crate::contract::ContractId;
use crate::flight::Payload;

/// What picking a row does. Spacecraft and payloads are by their place
/// in the lists; the game is paused under the modal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CargoAction {
    LoadFor { spacecraft: usize, kind: CargoKind, contract: ContractId },
    /// Our own: how much is asked next.
    LoadOwn { spacecraft: usize, kind: CargoKind },
    Transfer { spacecraft: usize, docked: usize, down: bool, item: usize },
    PutOff { spacecraft: usize, docked: Option<usize>, item: usize },
}

#[derive(Debug, Clone)]
pub struct CargoRow {
    pub label: String,
    pub action: CargoAction,
}

fn load_rows(game: &GameState) -> Vec<CargoRow> {
    let mut rows = Vec::new();
    for (spacecraft, sc) in game.spacecraft.iter().enumerate().filter(|(_, sc)| game.vehicle_on_mission(sc.rocket.id).is_none()) {
        for &kind in sc.location.cargo_offered() {
            let wanted = game.contracts_collecting(kind, sc.location).into_iter()
                .filter_map(|id| game.player_company.active_contracts.iter().find(|c| c.id == id));
            rows.extend(wanted.map(|c| CargoRow {
                label: format!("{}: {:.0} kg of {} for {}", sc.name, c.payload_kg, kind.name(), c.name),
                action: CargoAction::LoadFor { spacecraft, kind, contract: c.id },
            }));
            rows.push(CargoRow {
                label: format!("{}: {} for no contract", sc.name, kind.name()),
                action: CargoAction::LoadOwn { spacecraft, kind },
            });
        }
    }
    rows
}

fn transfer_rows(game: &GameState) -> Vec<CargoRow> {
    let mut rows = Vec::new();
    let mut put_off = Vec::new();
    for (spacecraft, sc) in game.spacecraft.iter().enumerate().filter(|(_, sc)| game.vehicle_on_mission(sc.rocket.id).is_none()) {
        let mut leave = |name: &str, docked: Option<usize>, hold: &[Payload]| {
            put_off.extend(hold.iter().enumerate().filter(|(_, p)| matches!(p, Payload::Cargo { .. })).map(|(item, p)| CargoRow {
                label: format!("Put off {} from {name}", p.describe()),
                action: CargoAction::PutOff { spacecraft, docked, item },
            }));
        };
        leave(&sc.name, None, &sc.payloads);
        for (docked, p) in sc.payloads.iter().enumerate() {
            let Payload::Spacecraft { name, nested_payloads, .. } = p else { continue };
            leave(name, Some(docked), nested_payloads);
            for (down, from, to, hold) in [(true, &sc.name, name, &sc.payloads), (false, name, &sc.name, nested_payloads)] {
                rows.extend(hold.iter().enumerate().filter(|(_, p)| p.is_cargo()).map(|(item, p)| CargoRow {
                    label: format!("{}: {from} → {to}", p.describe()),
                    action: CargoAction::Transfer { spacecraft, docked, down, item },
                }));
            }
        }
    }
    rows.extend(put_off);
    rows
}

impl App {
    pub(super) fn open_cargo_loading(&mut self) {
        let rows = load_rows(&self.game);
        if rows.is_empty() {
            self.status_message = Some("No spacecraft of yours is where there is cargo to collect".into());
            return;
        }
        self.enter_modal(InputMode::CargoPick { title: "Collect Cargo", rows, selected: 0 });
    }

    pub(super) fn open_cargo_transfer(&mut self) {
        let rows = transfer_rows(&self.game);
        if rows.is_empty() {
            self.status_message = Some("No spacecraft of yours has cargo to move".into());
            return;
        }
        self.enter_modal(InputMode::CargoPick { title: "Transfer Cargo", rows, selected: 0 });
    }

    pub(super) fn handle_cargo_key(&mut self, key: KeyCode) {
        match &mut self.input_mode {
            InputMode::CargoPick { rows, selected, .. } => match key {
                KeyCode::Esc => self.exit_modal(),
                KeyCode::Up => cursor_up(selected),
                KeyCode::Down => cursor_down(selected, rows.len()),
                KeyCode::Enter => {
                    let action = rows[*selected].action;
                    self.do_cargo_action(action);
                }
                _ => {}
            },
            InputMode::CargoMass { spacecraft, kind, buffer } => match edit_text_field(key, buffer, FieldKind::Number) {
                FieldEdit::Cancel => self.exit_modal(),
                FieldEdit::Continue => {}
                FieldEdit::Commit => {
                    let (spacecraft, kind) = (*spacecraft, *kind);
                    let load = LoadFor::Own { kg: buffer.trim().parse().unwrap_or(0.0) };
                    let done = self.game.load_cargo(spacecraft, kind, load);
                    // Nothing typed that can be loaded: ask again.
                    if done.is_ok() {
                        self.exit_modal();
                    }
                    self.status_message = Some(done.map_or_else(|why| why, |()| "Loaded".into()));
                }
            },
            _ => {}
        }
    }

    fn do_cargo_action(&mut self, action: CargoAction) {
        let (done, words) = match action {
            CargoAction::LoadOwn { spacecraft, kind } => {
                self.input_mode = InputMode::CargoMass { spacecraft, kind, buffer: String::new() };
                return;
            }
            CargoAction::LoadFor { spacecraft, kind, contract } =>
                (self.game.load_cargo(spacecraft, kind, LoadFor::Contract(contract)), "Loaded"),
            CargoAction::Transfer { spacecraft, docked, down, item } =>
                (self.game.transfer_cargo(spacecraft, docked, down, item), "Transferred"),
            CargoAction::PutOff { spacecraft, docked, item } => (self.game.put_off_cargo(spacecraft, docked, item), "Put off"),
        };
        self.exit_modal();
        self.status_message = Some(done.map_or_else(|why| why, |()| words.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_state::tests::missions::sample_return;
    use crate::ui::modals::help_tests::render;

    fn press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.handle_key(match c {
                '⏎' => KeyCode::Enter,
                '↓' => KeyCode::Down,
                c => KeyCode::Char(c),
            });
        }
    }

    /// Collecting for a contract and for nobody, moving one lot to the
    /// other vehicle and putting the other off, all from the keys.
    #[test]
    fn cargo_is_handled_from_the_launches_tab() {
        let (mut game, script) = sample_return();
        for (n, role) in [(700, 2), (701, 1)] {
            let project = script.roles[role].project;
            let design = game.player_company.rocket_projects.iter().find(|p| p.project_id == project).unwrap().design.clone();
            game.spacecraft.push(crate::game_state::Spacecraft {
                id: crate::game_state::SpacecraftId(n), name: design.name.clone(),
                rocket: design.instantiate(crate::rocket::RocketId(n), 0.0), design,
                location: crate::location::LocationId::of("bennu_surface"), rocket_project_id: project,
                payloads: Vec::new(), rocket_flaws: Vec::new(), stage_engine_flaws: Vec::new(),
            });
        }
        let mut app = App::new(game);
        app.active_tab = Tab::Launches;
        app.focused_pane = FocusedPane::Content;
        press(&mut app, "t");
        assert_eq!(app.status_message.as_deref(), Some("No spacecraft of yours has cargo to move"));
        press(&mut app, "c");
        let screen = render(&app, 80, 24);
        assert!(screen.contains("Hopper: 60 kg of asteroid regolith for Bennu sample"), "{screen}");
        press(&mut app, "⏎c");
        // The contract is spoken for now: only our own is left.
        press(&mut app, "⏎⏎");
        assert!(matches!(app.input_mode, InputMode::CargoMass { .. }), "nothing typed is asked again");
        press(&mut app, "25⏎");
        assert_eq!(app.status_message.as_deref(), Some("Loaded"));
        app.game.dock_spacecraft(0, 1).unwrap();
        press(&mut app, "t");
        let InputMode::CargoPick { rows, .. } = &app.input_mode else { panic!() };
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, [
            "asteroid regolith for a contract (60 kg): Hopper → Returner",
            "asteroid regolith (25 kg): Hopper → Returner",
            "Put off asteroid regolith for a contract (60 kg) from Hopper",
            "Put off asteroid regolith (25 kg) from Hopper",
        ]);
        press(&mut app, "⏎t");
        press(&mut app, "↓↓↓⏎");
        assert_eq!(app.status_message.as_deref(), Some("Put off"));
        let kept: Vec<f64> = app.game.spacecraft[0].payloads.iter().filter(|p| p.is_cargo()).map(|p| p.mass_kg()).collect();
        assert_eq!(kept, [60.0], "on the carrier, and the other lot is gone");
        let screen = render(&app, 120, 40);
        assert!(screen.contains("asteroid regolith for a contract (60 kg)") && screen.contains("[T]ransfer"), "{screen}");
        assert!(render(&app, 80, 24).contains("[T]ransfer"), "{}", render(&app, 80, 24));
    }
}
