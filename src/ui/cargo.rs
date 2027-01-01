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

/// The spacecraft whose cargo the player handles: those on no mission,
/// or of them the one asked about.
fn at_hand(game: &GameState, only: Option<usize>) -> impl Iterator<Item = (usize, &crate::game_state::Spacecraft)> {
    game.spacecraft.iter().enumerate()
        .filter(move |(i, sc)| only.is_none_or(|o| o == *i) && game.vehicle_on_mission(sc.rocket.id).is_none())
}

fn load_rows(game: &GameState, only: Option<usize>) -> Vec<CargoRow> {
    let mut rows = Vec::new();
    for (spacecraft, sc) in at_hand(game, only) {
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

fn transfer_rows(game: &GameState, only: Option<usize>) -> Vec<CargoRow> {
    let mut rows = Vec::new();
    let mut put_off = Vec::new();
    for (spacecraft, sc) in at_hand(game, only) {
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
    pub(super) fn open_cargo_loading(&mut self, only: Option<usize>) {
        if only.is_some_and(|i| self.held_by_mission(i)) {
            return;
        }
        let rows = load_rows(&self.game, only);
        if rows.is_empty() {
            self.status_message = Some(match only {
                Some(i) => format!("There is no cargo to collect where {} is", self.game.spacecraft[i].name),
                None => "No spacecraft of yours is where there is cargo to collect".into(),
            });
            return;
        }
        self.enter_modal(InputMode::CargoPick { title: "Collect Cargo", rows, selected: 0 });
    }

    pub(super) fn open_cargo_transfer(&mut self, only: Option<usize>) {
        if only.is_some_and(|i| self.held_by_mission(i)) {
            return;
        }
        let rows = transfer_rows(&self.game, only);
        if rows.is_empty() {
            self.status_message = Some(match only {
                Some(i) => format!("{} has no cargo to move", self.game.spacecraft[i].name),
                None => "No spacecraft of yours has cargo to move".into(),
            });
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
        app.game.scenes.clear();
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

    /// A sample program on screen: what it needs, the warning until a
    /// saved mission can fly it and its cost after, the contract's
    /// colour, and no place for it on the launch screen.
    #[test]
    fn a_sample_program_is_bid_on_and_its_contract_listed() {
        use crate::game_state::tests::missions::{from_bennu, prospecting_program};
        use crate::ui::draw::contract_colour;
        use ratatui::style::Color;
        let (mut game, script) = sample_return();
        let program = prospecting_program(&mut game, from_bennu);
        game.active_campaigns = vec![program];
        let mut app = App::new(game);
        app.active_tab = Tab::Contracts;
        app.focused_pane = FocusedPane::Content;
        press(&mut app, "p");
        let screen = render(&app, 160, 40);
        for text in ["kg of asteroid regolith from Bennu Surface to Earth Surface", "days for each"] {
            assert!(screen.contains(text), "{text}:\n{screen}");
        }
        press(&mut app, "⏎");
        let screen = render(&app, 80, 24);
        assert!(screen.contains("No saved mission of yours can fly this yet.") && screen.contains("before it is due."), "{screen}");
        assert!(screen.contains("$M per mission"), "it can be bid on all the same:\n{screen}");
        app.exit_modal();
        let sample = app.game.player_company.active_contracts[0].clone();
        assert_eq!(contract_colour(&app.game, &sample), Some(Color::Red));

        app.game.player_company.mission_scripts.push(script);
        press(&mut app, "p⏎");
        let screen = render(&app, 80, 24);
        assert!(screen.contains("Your mission:   Bennu sample return") && screen.contains("one of each unit"), "{screen}");
        app.exit_modal();
        assert_eq!(contract_colour(&app.game, &sample), Some(Color::Green), "all of it is on the shelf");
        let unit = app.game.player_company.manufacturing.inventory.rockets.pop().unwrap();
        assert_eq!(contract_colour(&app.game, &sample), Some(Color::Yellow));
        app.game.player_company.manufacturing.inventory.rockets.push(unit);

        let mut other = sample.clone();
        (other.id, other.name, other.collect, other.destination) = (crate::contract::ContractId(78), "Weather to LEO".into(), None, "leo".into());
        app.game.player_company.active_contracts.push(other);
        app.active_tab = Tab::Launches;
        app.selected_item = 0;
        press(&mut app, "l ");
        let InputMode::LaunchManifest { contract_picks, .. } = &app.input_mode else { panic!() };
        assert_eq!(contract_picks[..], [(1, true)], "the sample is not on offer, and the pick is the right one");
        let screen = render(&app, 120, 40);
        assert!(screen.contains("[✓] Weather to LEO") && !screen.contains("Bennu sample ("), "{screen}");
    }
}
