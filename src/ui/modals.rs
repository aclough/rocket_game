//! `handle_input_mode_key`: one arm per modal, from the help screen to
//! mission scripts. The single biggest match in the UI.

use super::*;
use super::text_field::{edit_text_field, FieldEdit, FieldKind};

/// A bid typed in $M, as dollars; `None` unless it is a positive number.
fn parse_bid_millions(buffer: &str) -> Option<f64> {
    match buffer.trim().parse::<f64>() {
        Ok(m) if m > 0.0 => Some(m * 1_000_000.0),
        _ => None,
    }
}

impl App {
    pub(super) fn handle_input_mode_key(&mut self, key: KeyCode) {
        match &mut self.input_mode {
            InputMode::Normal => unreachable!(),
            InputMode::Intro => {
                // Any key dismisses.
                self.exit_modal();
            }
            InputMode::ScriptEditor { .. } => self.handle_script_editor_key(key),
            InputMode::MissionLaunch { .. } => self.handle_mission_launch_key(key),
            InputMode::MissionRunDetail { .. } => self.exit_modal(),
            InputMode::ConfirmLeave { .. } => {
                let InputMode::ConfirmLeave { back } = std::mem::replace(&mut self.input_mode, InputMode::Normal) else { unreachable!() };
                self.handle_confirm_leave_key(key, *back);
            }
            InputMode::ConfirmDeleteScript { index } => {
                let index = *index;
                self.handle_confirm_delete_script_key(index, key);
            }
            InputMode::ConfirmRemoveSpacecraft { id } => {
                let id = *id;
                self.handle_confirm_remove_key(id, key);
            }
            InputMode::SpacecraftName { id, buffer } => match edit_text_field(key, buffer, FieldKind::Text) {
                FieldEdit::Continue => {}
                FieldEdit::Cancel => self.exit_modal(),
                FieldEdit::Commit => {
                    let (id, name) = (*id, buffer.trim().to_string());
                    self.exit_modal();
                    self.status_message = Some(match self.game.rename_spacecraft(id, &name) {
                        Ok(()) => format!("Renamed {name}"),
                        Err(why) => why,
                    });
                }
            },
            InputMode::ConfirmRetire { target, .. } => {
                // Only `Y` retires. Deliberately no Enter default —
                // Enter confirms in half the other modals, and muscle
                // memory shouldn't be able to retire a design.
                let target = *target;
                if !matches!(key, KeyCode::Char('y') | KeyCode::Char('Y')) {
                    self.exit_modal();
                    self.status_message = Some("Cancelled".into());
                    return;
                }
                self.exit_modal();
                // Re-planned inside `retire`, so a day tick that landed
                // while the prompt was open is accounted for rather than
                // acted on from a stale snapshot.
                match self.game.player_company.retire(target) {
                    Ok(e) => {
                        let mut parts = vec![format!("Retired {}", e.design_name)];
                        if e.teams_released > 0 {
                            parts.push(format!("{} team(s) freed", e.teams_released));
                        }
                        if !e.cancelled.is_empty() {
                            parts.push(format!("{} order(s) cancelled", e.cancelled.len()));
                        }
                        if !e.reassigned_engine_orders.is_empty() {
                            parts.push(format!(
                                "{} engine build(s) kept", e.reassigned_engine_orders.len()));
                        }
                        self.status_message = Some(parts.join(" — "));
                        // The row is gone. Only pull the cursor back if
                        // it now points past the end — retiring row 0 of
                        // three shouldn't move the selection at all.
                        let remaining = self.game.player_company
                            .visible_projects(target.kind()).count();
                        clamp_cursor(&mut self.selected_item, remaining);
                    }
                    Err(_) => {
                        self.status_message = Some("Could not retire that design".into());
                    }
                }
            }
            InputMode::Help { .. } => {
                // Any key dismisses.
                self.exit_modal();
            }
            InputMode::Guide { achieved, next } => {
                let (achieved, next) = (*achieved, *next);
                self.handle_guide_key(key, achieved, next);
            }
            InputMode::GuideStop { achieved, next } => {
                let (achieved, next) = (*achieved, *next);
                self.handle_guide_stop_key(key, achieved, next);
            }
            InputMode::ReactorEditor { .. }
            | InputMode::ReactorEditorField { .. } => {
                let old_mode = std::mem::replace(&mut self.input_mode, InputMode::Normal);
                match old_mode {
                    InputMode::ReactorEditor { project_id, cursor } => {
                        self.handle_reactor_editor_key(key, project_id, cursor);
                    }
                    InputMode::ReactorEditorField { project_id, cursor, field, mut buffer } => {
                        match edit_text_field(key, &mut buffer, field.kind()) {
                            FieldEdit::Continue => {
                                self.input_mode = InputMode::ReactorEditorField {
                                    project_id, cursor, field, buffer,
                                };
                            }
                            FieldEdit::Commit => {
                                self.commit_reactor_field(project_id, field, &buffer);
                                self.input_mode = InputMode::ReactorEditor { project_id, cursor };
                            }
                            FieldEdit::Cancel => {
                                self.input_mode = InputMode::ReactorEditor { project_id, cursor };
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }
            InputMode::EngineEditor { .. }
            | InputMode::EngineEditorField { .. } => {
                // Extract and dispatch separately to avoid holding a
                // mutable borrow on self.input_mode while calling self
                // methods.
                let old_mode = std::mem::replace(&mut self.input_mode, InputMode::Normal);
                match old_mode {
                    InputMode::EngineEditor { project_id, cursor, state } => {
                        self.handle_engine_editor_key(key, project_id, cursor, state);
                    }
                    InputMode::EngineEditorField { project_id, cursor, field, mut buffer, mut state } => {
                        match edit_text_field(key, &mut buffer, field.kind()) {
                            FieldEdit::Continue => {
                                self.input_mode = InputMode::EngineEditorField {
                                    project_id, cursor, field, buffer, state,
                                };
                            }
                            FieldEdit::Commit => {
                                self.commit_engine_field(project_id, field, &buffer, &mut state);
                                self.input_mode = InputMode::EngineEditor { project_id, cursor, state };
                            }
                            FieldEdit::Cancel => {
                                self.input_mode = InputMode::EngineEditor { project_id, cursor, state };
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }
            InputMode::SelectThirdParty { selected } => {
                let catalog_len = self.game.player_company.third_party_catalog.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, catalog_len),
                    KeyCode::Enter => {
                        let idx = *selected;
                        let date = self.game.date;
                        self.exit_modal();
                        let seed_clone = self.game.seed.clone();
                        if let Some(evt) = self.game.player_company.contract_third_party(idx, date, &seed_clone, &self.game.balance) {
                            self.game.log(evt);
                            self.status_message = Some("Engine contracted".into());
                        }
                    }
                    _ => {}
                }
            }
            InputMode::BidEntry { contract_index, buffer, .. } => {
                let index = *contract_index;
                match edit_text_field(key, buffer, FieldKind::Number) {
                    FieldEdit::Continue => {}
                    FieldEdit::Cancel => { self.exit_modal(); }
                    FieldEdit::Commit => {
                        let bid = parse_bid_millions(buffer);
                        self.exit_modal();
                        match bid {
                            Some(bid) => {
                                if let Some(evt) = self.game.place_bid(index, bid) {
                                    self.status_message = Some(format!("{}", evt));
                                    // Placed by hand, so the tick never sees it.
                                    self.guide_observe(&[evt]);
                                } else {
                                    self.status_message = Some("Could not place bid".into());
                                }
                            }
                            None => {
                                self.status_message = Some("Bid must be a positive number of $M".into());
                            }
                        }
                    }
                }
            }
            InputMode::BidRules { selected } => {
                let market_ids: Vec<crate::contract::MarketId> = self.game.markets.iter()
                    .filter(|m| m.active)
                    .map(|m| m.id)
                    .collect();
                match key {
                    KeyCode::Esc | KeyCode::Char('r') | KeyCode::Char('R') => {
                        self.exit_modal();
                    }
                    KeyCode::Up | KeyCode::Char('k') => cursor_up(selected),
                    KeyCode::Down | KeyCode::Char('j') => cursor_down(selected, market_ids.len()),
                    KeyCode::Char(' ') | KeyCode::Enter => {
                        if let Some(&id) = market_ids.get(*selected) {
                            let rule = self.game.player_company.bid_rules
                                .entry(id).or_default();
                            rule.enabled = !rule.enabled;
                        }
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        if let Some(&id) = market_ids.get(*selected) {
                            let rule = self.game.player_company.bid_rules
                                .entry(id).or_default();
                            rule.margin = (rule.margin - 0.25).max(0.0);
                        }
                    }
                    KeyCode::Right | KeyCode::Char('l') => {
                        if let Some(&id) = market_ids.get(*selected) {
                            let rule = self.game.player_company.bid_rules
                                .entry(id).or_default();
                            rule.margin = (rule.margin + 0.25).min(9.0);
                        }
                    }
                    _ => {}
                }
            }
            InputMode::AwardHistory { scroll } => {
                let len = self.game.award_history.len();
                match key {
                    KeyCode::Esc | KeyCode::Char('h') | KeyCode::Char('H') => {
                        self.exit_modal();
                    }
                    KeyCode::Up | KeyCode::Char('k') => cursor_up(scroll),
                    KeyCode::Down | KeyCode::Char('j') => cursor_down(scroll, len),
                    _ => {}
                }
            }
            InputMode::Campaigns { selected } => {
                let len = self.game.active_campaigns.len();
                match key {
                    KeyCode::Esc | KeyCode::Char('p') | KeyCode::Char('P') => {
                        self.exit_modal();
                    }
                    KeyCode::Up | KeyCode::Char('k') => cursor_up(selected),
                    KeyCode::Down | KeyCode::Char('j') => cursor_down(selected, len),
                    KeyCode::Enter | KeyCode::Char('b') | KeyCode::Char('B') => {
                        let sel = *selected;
                        let Some(c) = self.game.active_campaigns.get(sel) else {
                            return;
                        };
                        match c.status {
                            crate::contract::CampaignStatus::Soliciting { player_bid, .. } => {
                                // Seed the buffer with any pending bid
                                // so it can be revised.
                                let buffer = player_bid
                                    .map(|b| format!("{}", b / 1_000_000.0))
                                    .unwrap_or_default();
                                let id = c.id;
                                self.input_mode = InputMode::CampaignBidEntry {
                                    basis: self.game.campaign_bid_basis(id),
                                    campaign_id: id,
                                    selected: sel,
                                    buffer,
                                };
                            }
                            crate::contract::CampaignStatus::Won { .. } => {
                                self.status_message =
                                    Some("Program already awarded".into());
                            }
                        }
                    }
                    _ => {}
                }
            }
            InputMode::CampaignBidEntry { campaign_id, selected, buffer, .. } => {
                let id = *campaign_id;
                let back = *selected;
                match edit_text_field(key, buffer, FieldKind::Number) {
                    FieldEdit::Continue => {}
                    FieldEdit::Cancel => {
                        self.input_mode = InputMode::Campaigns { selected: back };
                    }
                    FieldEdit::Commit => {
                        match parse_bid_millions(buffer) {
                            Some(bid) => {
                                if let Some(evt) = self.game.place_campaign_bid(id, bid) {
                                    self.status_message = Some(format!("{}", evt));
                                } else {
                                    self.status_message = Some("Could not place block bid".into());
                                }
                            }
                            None => {
                                self.status_message =
                                    Some("Bid must be a positive number of $M per mission".into());
                            }
                        }
                        self.input_mode = InputMode::Campaigns { selected: back };
                    }
                }
            }
            InputMode::ReportNote { buffer, back } => {
                match edit_text_field(key, buffer, FieldKind::Text) {
                    FieldEdit::Continue => {}
                    FieldEdit::Cancel => {
                        let back = back.take();
                        self.close_report_note(back);
                        self.status_message = Some("Report cancelled".into());
                    }
                    FieldEdit::Commit => {
                        let note = buffer.trim().to_string();
                        let back = back.take();
                        self.close_report_note(back);
                        self.write_report((!note.is_empty()).then_some(note.as_str()));
                    }
                }
            }
            InputMode::RocketName { buffer, naming } => {
                match edit_text_field(key, buffer, FieldKind::Text) {
                    FieldEdit::Continue => {}
                    FieldEdit::Cancel => { self.exit_modal(); }
                    FieldEdit::Commit => {
                        let (name, naming) = (buffer.trim().to_string(), *naming);
                        self.name_rocket(name, naming);
                    }
                }
            }
            InputMode::RocketDesigner { .. } => {
                // Take the state out before calling handlers, so none
                // holds a borrow on self.input_mode; each puts it back.
                let old_mode = std::mem::replace(&mut self.input_mode, InputMode::Normal);
                let InputMode::RocketDesigner { state, sub } = old_mode else { unreachable!() };
                match sub {
                    DesignerSubMode::Main => self.handle_rocket_designer_key(key, state),
                    DesignerSubMode::PickEngine(pick) => {
                        self.handle_rocket_pick_engine_key(key, state, pick);
                    }
                    DesignerSubMode::PayloadInput { buffer } => {
                        self.handle_rocket_payload_input_key(key, state, buffer);
                    }
                    DesignerSubMode::LocationPicker { target, locations, selected } => {
                        self.handle_rocket_designer_location_picker_key(
                            key, state, target, locations, selected,
                        );
                    }
                    DesignerSubMode::PowerEditor { group_index, stage_index, cursor } => {
                        self.handle_power_editor_key(key, state, group_index, stage_index, cursor);
                    }
                    DesignerSubMode::LandingEditor { group_index, stage_index, cursor } => {
                        self.handle_landing_editor_key(key, state, group_index, stage_index, cursor);
                    }
                    // Any key closes help and returns to the design in
                    // progress.
                    DesignerSubMode::Help => self.input_mode = InputMode::designer(state),
                }
            }
            InputMode::LaunchManifest {
                rocket_item_id, persist, contract_picks, spacecraft_picks,
                spacecraft_item_ids, cursor,
            } => {
                let rocket_item_id = *rocket_item_id;
                let persist = *persist;
                let num_contracts = contract_picks.len();
                let num_spacecraft = spacecraft_picks.len();
                let total_rows = num_contracts + num_spacecraft;
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(cursor),
                    KeyCode::Down => cursor_down(cursor, total_rows),
                    KeyCode::Char(' ') => {
                        if *cursor < num_contracts {
                            contract_picks[*cursor].1 = !contract_picks[*cursor].1;
                        } else if *cursor - num_contracts < num_spacecraft {
                            let idx = *cursor - num_contracts;
                            spacecraft_picks[idx] = !spacecraft_picks[idx];
                        }
                    }
                    KeyCode::Enter => {
                        // Snapshot picks (we'll need to mutate game state).
                        let contract_picks = contract_picks.clone();
                        let spacecraft_picks = spacecraft_picks.clone();
                        let spacecraft_item_ids = spacecraft_item_ids.clone();
                        self.submit_manifest_launch(
                            rocket_item_id, persist,
                            contract_picks, spacecraft_picks, spacecraft_item_ids,
                        );
                    }
                    _ => {}
                }
            }
            InputMode::Scene(_) => self.handle_scene_key(),
            InputMode::LaunchResult { .. } | InputMode::LandingResult { .. } => {
                // Any key dismisses the result
                match key {
                    KeyCode::Enter | KeyCode::Esc | KeyCode::Char(_) => {
                        self.result_dismissed();
                    }
                    _ => {}
                }
            }
            InputMode::FlySelectSpacecraft { selected } => {
                let num_spacecraft = self.game.spacecraft.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, num_spacecraft),
                    KeyCode::Enter => {
                        let selected = *selected;
                        self.fly_from(selected);
                    }
                    _ => {}
                }
            }
            InputMode::FlySelectDestination { spacecraft_index, destinations, selected, .. } => {
                let spacecraft_index = *spacecraft_index;
                let num_destinations = destinations.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, num_destinations),
                    KeyCode::Enter => {
                        let selected = *selected;
                        if let InputMode::FlySelectDestination { destinations, .. } = &self.input_mode {
                            let dest_id = destinations[selected].0.clone();
                            self.game.fly_spacecraft(spacecraft_index, &dest_id);
                            self.status_message = Some("Spacecraft flight departed".into());
                            self.exit_modal();
                            self.keep_cursor_on_list();
                        }
                    }
                    _ => {}
                }
            }
            InputMode::DockSelectSmall { selected } => {
                let num = self.game.spacecraft.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, num),
                    KeyCode::Enter => {
                        let selected = *selected;
                        self.dock_from(selected);
                    }
                    _ => {}
                }
            }
            InputMode::DockSelectLarge { small_idx, candidates, selected } => {
                let small_idx = *small_idx;
                let num = candidates.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, num),
                    KeyCode::Enter => {
                        let selected = *selected;
                        let large_idx = candidates[selected];
                        if self.held_by_mission(large_idx) {
                            return;
                        }
                        self.status_message = Some(match self.game.dock_spacecraft(small_idx, large_idx) {
                            Ok(()) => "Docked".into(),
                            Err(why) => why,
                        });
                        self.exit_modal();
                        self.keep_cursor_on_list();
                    }
                    _ => {}
                }
            }
            InputMode::CargoPick { .. } | InputMode::CargoMass { .. } => self.handle_cargo_key(key),
            InputMode::UndockSelectCarrier { candidates, selected } => {
                let num = candidates.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, num),
                    KeyCode::Enter => {
                        let selected = *selected;
                        let carrier_idx = candidates[selected];
                        self.undock_from(carrier_idx);
                    }
                    _ => {}
                }
            }
            InputMode::UndockSelectPayload { carrier_idx, payload_indices, selected } => {
                let carrier_idx = *carrier_idx;
                let num = payload_indices.len();
                match key {
                    KeyCode::Esc => { self.exit_modal(); }
                    KeyCode::Up => cursor_up(selected),
                    KeyCode::Down => cursor_down(selected, num),
                    KeyCode::Enter => {
                        let selected = *selected;
                        let payload_idx = payload_indices[selected];
                        if self.game.undock_payload(carrier_idx, payload_idx) {
                            self.status_message = Some("Undocked".into());
                        } else {
                            self.status_message = Some("Undock failed".into());
                        }
                        self.exit_modal();
                    }
                    _ => {}
                }
            }
        }
    }
}

impl App {
    /// A rocket design's name as typed: on to the designer with it, or
    /// the design renamed. One that will not do is asked for again.
    fn name_rocket(&mut self, name: String, naming: Naming) {
        let renamed = if let Naming::Rename(id) = naming { Some(id) } else { None };
        let company = &self.game.player_company;
        if let Some(why) = company.rocket_name_problem(&name, renamed) {
            self.status_message = Some(why);
            return;
        }
        let state = match naming {
            Naming::New => RocketDesignerState::new(name),
            Naming::Variant(parent) => {
                let Some(project) = company.rocket_projects.iter().find(|p| p.project_id == parent) else { return self.exit_modal() };
                RocketDesignerState::variant_of(project, name, company)
            }
            Naming::Rename(id) => {
                self.exit_modal();
                self.status_message = Some(match self.game.rename_rocket(id, &name) {
                    Ok(()) => format!("Renamed {name}"),
                    Err(why) => why,
                });
                return;
            }
        };
        self.input_mode = self.designer_on(state);
    }
}

/// One spacecraft picked, from a list or under the Launches cursor:
/// what comes next, or why nothing does.
impl App {
    /// The next dialog, whether or not one is open.
    fn go_on_to(&mut self, mode: InputMode) {
        if matches!(self.input_mode, InputMode::Normal) {
            self.enter_modal(mode);
        } else {
            self.input_mode = mode;
        }
    }

    pub(super) fn fly_from(&mut self, index: usize) {
        if self.held_by_mission(index) {
            return;
        }
        let sc = &self.game.spacecraft[index];
        let remaining_dv = sc.remaining_delta_v();
        // Use the live sum of carried payload masses rather than
        // the cached `payload_mass_kg`, which may be stale if
        // payloads were detached on a previous flight.
        let payload_mass: f64 = sc.payloads.iter().map(|p| p.mass_kg()).sum();
        let mut destinations = reachable_destinations(sc);
        // A surface is reachable on delta-v alone; say
        // here how the stage would come down there, so
        // "no landing burn" is read before the flight,
        // not in the crash report (25_2_EDL_CORE.md §2.3).
        for (id, display, _) in destinations.iter_mut() {
            if crate::location::DELTA_V_MAP.surface_properties(id).is_none() {
                continue;
            }
            let bal = &self.game.balance;
            let mut notes: Vec<String> = Vec::new();
            if let Some(entry) = self.game.entry_verdict_for(&sc.design, sc.location.name(), id, payload_mass) {
                if !matches!(entry, crate::edl::EntryVerdict::Ok { .. }) {
                    notes.push(format!("▲ {}", entry.summary()));
                }
            }
            if let Some(v) = crate::edl::landing_verdict(&sc.design, payload_mass, id, &bal.edl, &bal.bodies) {
                notes.push(if v.can_land() { v.summary() } else { format!("▲ {}", v.summary()) });
            }
            if !notes.is_empty() {
                *display = format!("{} — {}", display, notes.join(", "));
            }
        }
        if destinations.is_empty() {
            self.status_message = Some(format!("{} cannot reach anywhere from here", self.game.spacecraft[index].name));
            return;
        }
        self.go_on_to(InputMode::FlySelectDestination {
            spacecraft_index: index,
            destinations,
            remaining_dv,
            selected: 0,
        });
    }

    pub(super) fn dock_from(&mut self, index: usize) {
        if self.held_by_mission(index) {
            return;
        }
        let sc = &self.game.spacecraft[index];
        if !sc.design.has_docking_port() {
            self.status_message = Some(crate::mission::no_port_words(&sc.name));
            return;
        }
        // Build candidate list: other spacecraft at the
        // same location as the chosen "small" one.
        let small_loc = &self.game.spacecraft[index].location;
        let candidates: Vec<usize> = self.game.spacecraft.iter().enumerate()
            .filter(|(i, sc)| *i != index && sc.location == *small_loc)
            .map(|(i, _)| i)
            .collect();
        if candidates.is_empty() {
            self.status_message = Some(
                "No other spacecraft at this location".into());
            return;
        }
        self.go_on_to(InputMode::DockSelectLarge {
            small_idx: index, candidates, selected: 0,
        });
    }

    pub(super) fn undock_from(&mut self, index: usize) {
        if self.held_by_mission(index) {
            return;
        }
        let payload_indices: Vec<usize> = self.game.spacecraft[index]
            .payloads.iter().enumerate()
            .filter(|(_, p)| matches!(p, crate::flight::Payload::Spacecraft { .. }))
            .map(|(i, _)| i)
            .collect();
        if payload_indices.is_empty() {
            self.status_message = Some(format!("Nothing is docked to {}", self.game.spacecraft[index].name));
            return;
        }
        self.go_on_to(InputMode::UndockSelectPayload {
            carrier_idx: index, payload_indices, selected: 0,
        });
    }

    /// `[X]` on a spacecraft: `Y` removes it.
    fn handle_confirm_remove_key(&mut self, id: crate::game_state::SpacecraftId, key: KeyCode) {
        self.exit_modal();
        if matches!(key, KeyCode::Char('y') | KeyCode::Char('Y')) {
            self.remove_spacecraft(id);
        } else {
            self.status_message = Some("Cancelled".into());
        }
    }

    pub(super) fn remove_spacecraft(&mut self, id: crate::game_state::SpacecraftId) {
        self.status_message = Some(match self.game.remove_spacecraft(id) {
            Ok(name) => format!("Removed {name}"),
            Err(why) => why,
        });
        self.keep_cursor_on_list();
    }
}

/// Where a parked spacecraft can get to on what it has left, nearest in
/// delta-v first: id, display name and cost.
pub(super) fn reachable_destinations(sc: &crate::game_state::Spacecraft) -> Vec<(String, String, f64)> {
    let from = sc.location.name();
    let remaining_dv = sc.remaining_delta_v();
    let mut dests: Vec<(String, String, f64)> = DELTA_V_MAP.locations().iter().filter(|l| l.id != from)
        .filter_map(|l| {
            let (_, dv) = DELTA_V_MAP.shortest_path_for_rocket_state(from, l.id, &sc.design, &sc.rocket)?;
            (dv <= remaining_dv).then(|| (l.id.to_string(), l.display_name.to_string(), dv))
        }).collect();
    dests.sort_by(|a, b| a.2.total_cmp(&b.2));
    dests
}

#[cfg(test)]
pub(super) mod help_tests {
    use super::*;
    use ratatui::backend::TestBackend;

    pub(in crate::ui) fn render(app: &App, w: u16, h: u16) -> String {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw::draw(frame, app)).unwrap();
        let buf = terminal.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One rocket, up to LEO.
    pub(in crate::ui) fn one_rocket_script(project: crate::rocket_project::RocketProjectId) -> crate::mission::MissionScript {
        use crate::mission::{MissionScript, Role, RoleId, RoleStart, Step};
        MissionScript {
            name: "To orbit".into(),
            roles: vec![Role { name: "Rocket".into(), project, start: RoleStart::OnPad }],
            steps: vec![Step::Fly { who: RoleId(0), to: crate::location::LocationId::of("leo") }],
            contracts: Vec::new(),
        }
    }

    /// A game with one of everything the panes act on, so that
    /// selection-dependent keys have something to select. Without this
    /// the completeness test below would pass vacuously on an empty
    /// company.
    /// Shared fixture: a company with an engine, a reactor, a rocket
    /// design built from that engine, and one finished rocket in
    /// inventory. Used by the retire tests too.
    pub(in crate::ui) fn app() -> App {
        let mut game = crate::game_state::GameState::new("Help Test".into(), 7);
        let bal = game.balance.clone();
        let company = &mut game.player_company;

        for i in 0..4 {
            company.hire_team(format!("Team {i}"), &bal);
        }
        for i in 0..2 {
            company.hire_manufacturing_team(format!("Mfg {i}"), &bal);
        }
        company.start_engine_project(
            "E1".into(), EngineCycle::GasGenerator,
            PropellantPreset::Kerolox, 1.0, None, &bal,
        );
        company.start_proposed_reactor(
            "R1".into(), 1.0, crate::reactor::EnrichmentLevel::Leu, &bal,
        );
        company.promote_proposed(ProjectRef::Reactor(company.reactor_projects[0].project_id,));

        // A rocket project built from the engine above, plus one
        // finished rocket sitting in inventory for the Launches tab.
        let engine = company.engine_projects[0].design_variant(false, &bal.nozzle);
        let design = crate::rocket::RocketDesign {
            id: crate::rocket::RocketDesignId(1),
            name: "Fixture-1".into(),
            stage_groups: vec![vec![Stage {
                id: StageId(1), name: "S1".into(), engine,
                engine_count: 1,
                propellant_mass_kg: 40_000.0,
                structural_mass_kg: 3_000.0,
                fairing: None,
                material: crate::structure::StructuralMaterial::Aluminium,
                power_sources: Vec::new(),
                landing: None, heat_shield: None, legs: None, recovery: None,
                docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
            }]],
        };
        company.start_rocket_project(design.name.clone(), design.stage_groups.clone(), &bal);
        let rpid = company.rocket_projects[0].project_id;
        company.manufacturing.inventory.rockets.push(
            crate::manufacturing::InventoryRocket {
                stage_costs: Vec::new(), stage_flights: Vec::new(),
                item_id: crate::manufacturing::InventoryItemId(1),
                rocket_project_id: rpid,
                design_id: design.id,
                rocket_name: "Fixture-1".into(),
                build_cost: 1_000_000.0,
                revision: 0,
                rocket_flaws: Vec::new(),
                grounded_until: None,
                stage_engine_flaws: Vec::new(),
            },
        );

        // Staff each project so the "release a team" keys have a team
        // to release.
        company.add_team(ProjectRef::Engine(company.engine_projects[0].project_id));
        company.add_team(ProjectRef::Reactor(company.reactor_projects[0].project_id));
        company.add_team(ProjectRef::Rocket(company.rocket_projects[0].project_id));

        // One contract to bid on.
        game.available_contracts.push(crate::contract::Contract {
            id: crate::contract::ContractId(9001),
            name: "Fixture Sat".into(),
            destination: "leo".into(),
            payload_kg: 400.0,
            payment: 12_000_000.0,
            deadline: crate::calendar::GameDate::new(2001, 12, 1),
            status: crate::contract::ContractStatus::Available,
            market_id: crate::contract::MARKET_SMALLSAT,
            campaign_id: None,
            bid_deadline: Some(crate::calendar::GameDate::new(2001, 6, 1)),
            budget_ceiling: 20_000_000.0,
            player_bid: None, itinerary: None, collect: None,
        });

        // A spacecraft in orbit for the fly/dock/undock keys.
        let rocket = design.instantiate(crate::rocket::RocketId(1), 0.0);
        game.spacecraft.push(crate::game_state::Spacecraft {
            id: crate::game_state::SpacecraftId(1),
            name: "Fixture Craft".into(),
            rocket,
            design,
            location: crate::location::LocationId::of("leo"),
            rocket_project_id: rpid,
            payloads: Vec::new(),
            rocket_flaws: Vec::new(),
            stage_engine_flaws: Vec::new(),
        });

// A script for the Missions tab.
        let rocket = game.player_company.rocket_projects[0].project_id;
        game.player_company.mission_scripts.push(one_rocket_script(rocket));
        App::new(game)
    }

    /// The bug a Windows screenshot caught in M5 Task 7: hint lines
    /// were assembled from the help modal's long descriptions, came
    /// out at 302 characters for Engines, and the pane clipped them
    /// mid-word — `[R] Revise discovered flaws and pending impro`.
    /// Four of that tab's eight keys were off-screen at any normal
    /// width.
    ///
    /// Renders for real rather than measuring the table, because the
    /// table being short enough is only half of it: the pane has to
    /// actually contain the result.
    #[test]
    fn pane_hints_fit_and_always_offer_the_help_modal() {
        let engines = Tab::Engines;
        let mut a = app();
        a.active_tab = engines;

        for width in [160u16, 120, 100, 80, 60] {
            let screen = render(&a, width, 40);
            let hint = screen.lines()
                .find(|l| l.contains(keys::HELP_HINT))
                .unwrap_or_else(|| panic!(
                    "at {width} cols nothing offers {:?} — the pointer to \
                     the full key list must survive any width:\n{screen}",
                    keys::HELP_HINT,
                ))
                .trim_end();

            // Nothing may spill past the pane's right border. A hint
            // that overruns eats the border character, so the border
            // still being there is the check.
            assert!(
                hint.ends_with('│'),
                "at {width} cols the hint overran the pane's right \
                 border: {hint:?}",
            );

            // Clipping is allowed; losing the help pointer is not.
            // `…` marks where the keys were cut, so everything after
            // it must be the pointer that was appended afterwards.
            if let Some((_, tail)) = hint.split_once('…') {
                assert!(
                    tail.contains(keys::HELP_HINT),
                    "at {width} cols the line was clipped and the help \
                     pointer went with it: {hint:?}",
                );
            }
        }

        // At a width that fits everything, the keys really are all
        // there — otherwise the assertions above pass on a line that
        // silently dropped half the table.
        let wide = render(&a, 160, 40);
        for fragment in ["[N] New", "[R] Revise", "[O] Order", "[E] Hire"] {
            assert!(
                wide.contains(fragment),
                "{fragment} missing from a 160-column render:\n{wide}",
            );
        }
    }

    /// Everything a keypress could plausibly change, flattened to a
    /// string so it can grow past Rust's 12-element tuple limit.
    fn observable(a: &App) -> String {
        let c = &a.game.player_company;
        format!(
            "{:?}|{:?}|eng{} rkt{} rct{} team{} mfg{} ord{} inv{} \
             asg{}/{}/{} auto{} money{:.0} contracts{}/{} scripts{} scroll{}",
            a.input_mode, a.status_message,
            c.engine_projects.len(), c.rocket_projects.len(),
            c.reactor_projects.len(), c.teams.len(),
            c.manufacturing_teams.len(), c.manufacturing.orders.len(),
            c.manufacturing.inventory.rockets.len(),
            c.engine_projects.iter().map(|p| p.teams_assigned).sum::<u32>(),
            c.rocket_projects.iter().map(|p| p.teams_assigned).sum::<u32>(),
            c.reactor_projects.iter().map(|p| p.teams_assigned).sum::<u32>(),
            c.auto_build_targets.len(), c.money,
            a.game.available_contracts.len(), c.active_contracts.len(),
            c.mission_scripts.len(), a.content_scroll,
        )
    }

    /// The documented keys must actually do something. This is the
    /// direction that rots in practice: a key gets renamed or dropped
    /// in `handle_*_key` and the help text quietly lies. Feeding each
    /// documented key to its tab's handler and requiring *some*
    /// observable change catches that.
    ///
    /// It cannot catch the opposite (an undocumented key), which is
    /// why `keys.rs` asks you to add both in one edit.
    #[test]
    fn documented_keys_still_do_something() {
        for tab in Tab::ALL {
            for binding in keys::for_tab(*tab) {
                // Take the first key of a "B / A / Enter" style label.
                let label = binding.keys.split(" / ").next().unwrap();
                let key = match label {
                    "Shift+M" => KeyCode::Char('M'),
                    "Shift+V" => KeyCode::Char('V'),
                    "Shift+N" => KeyCode::Char('N'),
                    "+" => KeyCode::Char('+'),
                    "-" => KeyCode::Char('-'),
                    l if l.chars().count() == 1 => {
                        KeyCode::Char(l.chars().next().unwrap())
                    }
                    "Enter" => KeyCode::Enter,
                    "PgUp PgDn" => KeyCode::PageDown,
                    other => panic!("unhandled key label {other:?} on {}", tab.name()),
                };

                let mut a = app();
                a.active_tab = *tab;
                a.focused_pane = FocusedPane::Content;
                let before = observable(&a);
                a.handle_key(key);
                let after = observable(&a);
                assert_ne!(
                    before, after,
                    "{} tab documents [{}] {} but pressing it changed nothing — \
                     either the handler dropped the key or keys.rs is stale",
                    tab.name(), binding.keys, binding.action,
                );
            }
        }
    }

    /// `[Shift+V]` asks for the variant's name, with the family's next
    /// free letter filled in, and `[Shift+N]` renames a design later
    /// (29_SPACECRAFT_UI.md §4c).
    #[test]
    fn a_variant_is_named_and_a_design_renamed() {
        fn keys(a: &mut App, keys: &str) {
            for c in keys.chars() {
                a.handle_key(match c { '⏎' => KeyCode::Enter, '⎋' => KeyCode::Esc, '⌫' => KeyCode::Backspace, c => KeyCode::Char(c) });
            }
        }
        let typed = |a: &App| match &a.input_mode {
            InputMode::RocketName { buffer, .. } => buffer.clone(),
            other => panic!("{other:?}"),
        };
        let designs = |a: &App| a.game.player_company.rocket_projects.iter().map(|p| p.design.name.clone()).collect::<Vec<_>>();
        let mut a = app();
        a.active_tab = Tab::Rockets;
        a.focused_pane = FocusedPane::Content;
        a.game.player_company.rocket_projects[0].flaws_drawn = true;

        keys(&mut a, "V");
        assert_eq!(typed(&a), "Fixture-1 B");
        keys(&mut a, "⎋");
        assert_eq!(designs(&a), ["Fixture-1"], "nothing made");
        // A variant of a variant is the family's next letter.
        keys(&mut a, "V⏎d");
        assert_eq!(designs(&a), ["Fixture-1", "Fixture-1 B"]);
        a.game.player_company.rocket_projects[1].flaws_drawn = true;
        a.selected_item = 1;
        keys(&mut a, "V");
        assert_eq!(typed(&a), "Fixture-1 C");
        // A name that is taken is asked for again.
        keys(&mut a, "⌫B⏎");
        assert_eq!(a.status_message.as_deref(), Some("There is already a design called Fixture-1 B"));
        assert_eq!(typed(&a), "Fixture-1 B");
        keys(&mut a, "⎋");

        keys(&mut a, "N");
        assert_eq!(typed(&a), "Fixture-1 B");
        assert!(render(&a, 80, 24).contains("[Enter] Rename"));
        keys(&mut a, "ig⏎");
        assert!(matches!(a.input_mode, InputMode::Normal));
        assert_eq!(designs(&a), ["Fixture-1", "Fixture-1 Big"]);
    }

    /// `?` opens the reference, and it describes the tab you were on.
    #[test]
    fn question_mark_opens_help_for_the_current_tab() {
        let mut a = app();
        a.active_tab = Tab::Launches;
        a.handle_key(KeyCode::Char('?'));

        assert!(matches!(a.input_mode, InputMode::Help { .. }), "? should open help");
        let text = render(&a, 120, 44);
        assert!(text.contains("Launches tab"), "help should name the current tab");
        assert!(text.contains("Plan a mission"), "help should list that tab's keys");
        assert!(text.contains("Everywhere"), "help should list the global keys");
        assert!(text.contains("Quit"), "global keys should include Quit");

        // Any key dismisses.
        a.handle_key(KeyCode::Char('z'));
        assert!(matches!(a.input_mode, InputMode::Normal), "any key should close help");
    }

    /// Help inside the designer describes the designer — and closing it
    /// puts the player back in their half-finished design, not on a tab.
    #[test]
    fn help_in_the_designer_returns_to_the_designer() {
        let mut a = app();
        let state = Box::new(RocketDesignerState::new("Half Built".into()));
        a.input_mode = InputMode::designer(state);

        a.handle_key(KeyCode::Char('?'));
        let text = render(&a, 120, 44);
        assert!(text.contains("Rocket designer"), "should describe the designer");
        assert!(text.contains("Swap the sea-level and vacuum nozzle"),
            "designer help should cover [V]");

        a.handle_key(KeyCode::Esc);
        match &a.input_mode {
            InputMode::RocketDesigner { state, sub: DesignerSubMode::Main } => {
                assert_eq!(state.rocket_name, "Half Built",
                    "the in-progress design must survive a help detour");
            }
            other => panic!("should be back in the designer, got {other:?}"),
        }
    }

    /// Every tab's help renders without overflowing an 80-column
    /// terminal — the reference is useless if it's cut off.
    #[test]
    fn help_fits_an_80_column_terminal() {
        for tab in Tab::ALL {
            let mut a = app();
            a.active_tab = *tab;
            a.handle_key(KeyCode::Char('?'));
            let text = render(&a, 80, 40);
            for line in text.lines() {
                assert!(line.chars().count() <= 80,
                    "{} help overflows 80 columns", tab.name());
            }
            // The modal actually drew something.
            assert!(text.contains("Keys"), "{} help should render", tab.name());
        }
    }
}

#[cfg(test)]
mod onboarding_tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn render(app: &App, w: u16, h: u16) -> String {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw::draw(frame, app)).unwrap();
        let buf = terminal.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn fresh() -> crate::game_state::GameState {
        crate::game_state::GameState::new("Onboard Co".into(), 7)
    }

    /// A new company opens on the orientation screen; any key dismisses
    /// it and it does not come back.
    #[test]
    fn a_new_game_opens_on_the_intro_and_dismisses_for_good() {
        let mut app = App::new_game(fresh());
        assert!(matches!(app.input_mode, InputMode::Intro));

        let text = render(&app, 100, 40);
        assert!(text.contains("Welcome"), "the intro should render");
        assert!(text.contains("Onboard Co"), "it should name the company");
        assert!(text.contains("fireball"),
            "it should warn that early failures are normal");

        app.handle_key(KeyCode::Char('x'));
        assert!(matches!(app.input_mode, InputMode::Normal));

        // Ticking the game must not bring it back.
        for _ in 0..40 {
            app.game.advance_day();
        }
        assert!(matches!(app.input_mode, InputMode::Normal),
            "the intro is a one-time screen");
    }

    /// Loading a save skips the intro — it's for first-time players,
    /// not every session.
    #[test]
    fn loading_a_game_skips_the_intro() {
        let app = App::new(fresh());
        assert!(matches!(app.input_mode, InputMode::Normal));
        let text = render(&app, 100, 40);
        assert!(!text.contains("Welcome"), "a loaded game shouldn't be lectured");
    }

    /// The Next steps panel appears on Overview for a new company and
    /// names both the tab and the key to press.
    #[test]
    fn overview_shows_next_steps_with_a_tab_and_key() {
        // Deliberately a short terminal: the panel must survive above
        // the fold, which is why it renders before the stats block.
        let app = App::new(fresh());
        let text = render(&app, 100, 30);
        assert!(text.contains("Next steps"), "the panel should render:\n{text}");
        assert!(text.contains("first engine"), "it should suggest the first action");
        assert!(text.contains("Engines tab"), "it should name the tab");
        assert!(text.contains("[N]"), "it should name the key");
    }

    /// Idle engineering teams get put to work by themselves. Before M5
    /// only manufacturing teams did, so the bot had an advantage the
    /// player didn't.
    #[test]
    fn idle_engineering_teams_are_auto_assigned() {
        let mut game = fresh();
        game.player_company.start_engine_project(
            "Booster".into(),
            EngineCycle::GasGenerator,
            PropellantPreset::Kerolox,
            1.0, None, &game.balance,
        );
        assert_eq!(game.player_company.engine_projects[0].teams_assigned, 0);
        assert!(game.player_company.unassigned_team_count() > 0);

        game.advance_day();

        assert_eq!(game.player_company.unassigned_team_count(), 0,
            "an idle engineering team is pure salary burn");
        assert!(game.player_company.engine_projects[0].teams_assigned > 0);
    }

    /// Auto-revise starts a revision on its own, logs it, and can be
    /// turned off per project.
    #[test]
    fn auto_revise_fires_and_can_be_switched_off() {
        use crate::engine_project::EngineDesignStatus;

        // Run until an engine reaches Testing with a discovered flaw.
        let mut game = fresh();
        game.player_company.start_engine_project(
            "Booster".into(),
            EngineCycle::GasGenerator,
            PropellantPreset::Kerolox,
            1.0, None, &game.balance,
        );
        let mut saw_auto_revision = false;
        for _ in 0..900 {
            let events = game.advance_day();
            if events.iter().any(|e| matches!(
                e, crate::event::GameEvent::AutoRevisionStarted { .. },
            )) {
                saw_auto_revision = true;
                break;
            }
        }
        assert!(saw_auto_revision,
            "auto-revise should kick in once testing finds a flaw");
        assert!(matches!(
            game.player_company.engine_projects[0].status,
            EngineDesignStatus::Revising { .. },
        ));

        // With the flag off, a discovered flaw is left alone.
        let mut game = fresh();
        game.player_company.start_engine_project(
            "Booster".into(),
            EngineCycle::GasGenerator,
            PropellantPreset::Kerolox,
            1.0, None, &game.balance,
        );
        game.player_company.engine_projects[0].auto_revise = false;
        let mut ever_revised = false;
        for _ in 0..900 {
            game.advance_day();
            if matches!(
                game.player_company.engine_projects[0].status,
                EngineDesignStatus::Revising { .. },
            ) {
                ever_revised = true;
                break;
            }
        }
        assert!(!ever_revised,
            "auto-revise off means the player decides when to revise");
        assert!(game.player_company.engine_projects[0].discovered_flaw_count() > 0,
            "precondition: a flaw was found and left unrevised");
    }

    /// Pre-M5 saves have no `auto_revise` field; they should load with
    /// it on, matching the default for new projects.
    #[test]
    fn old_saves_default_auto_revise_on() {
        let mut game = fresh();
        game.player_company.start_engine_project(
            "Booster".into(),
            EngineCycle::GasGenerator,
            PropellantPreset::Kerolox,
            1.0, None, &game.balance,
        );
        let mut json = serde_json::to_value(&game).unwrap();
        // Strip the field the way a pre-M5 save would lack it.
        json["player_company"]["engine_projects"][0]
            .as_object_mut().unwrap().remove("auto_revise");
        let reloaded: crate::game_state::GameState =
            serde_json::from_value(json).expect("pre-M5 save should load");
        assert!(reloaded.player_company.engine_projects[0].auto_revise);
    }
}

#[cfg(test)]
mod report_note_tests {
    use super::*;

    /// F12 asks what went wrong before writing anything, and pauses
    /// the game while the player types; Esc puts everything back.
    #[test]
    fn f12_asks_for_a_note_and_esc_cancels() {
        let mut app = help_tests::app();
        app.input_mode = InputMode::Normal;
        app.game.speed = GameSpeed::Fast;
        app.handle_key(KeyCode::F(12));
        assert!(matches!(app.input_mode, InputMode::ReportNote { back: None, .. }));
        assert_eq!(app.game.speed, GameSpeed::Paused);
        for c in "boom".chars() {
            app.handle_key(KeyCode::Char(c));
        }
        let InputMode::ReportNote { buffer, .. } = &app.input_mode else { panic!("still asking") };
        assert_eq!(buffer, "boom");
        let rendered = help_tests::render(&app, 120, 40);
        assert!(rendered.contains("What went wrong?"), "{rendered}");
        assert!(rendered.contains("> boom"), "{rendered}");

        app.handle_key(KeyCode::Esc);
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!(app.game.speed, GameSpeed::Fast, "cancelling restores the speed");
        assert_eq!(app.status_message.as_deref(), Some("Report cancelled"));
    }

    /// A bug can show in a popup; F12 over it returns to that popup.
    #[test]
    fn f12_over_a_popup_returns_to_it() {
        let mut app = help_tests::app();
        app.input_mode = InputMode::Normal;
        app.handle_key(KeyCode::Char('?'));
        assert!(matches!(app.input_mode, InputMode::Help { .. }));
        app.handle_key(KeyCode::F(12));
        assert!(matches!(app.input_mode, InputMode::ReportNote { back: Some(_), .. }));
        app.handle_key(KeyCode::Esc);
        assert!(matches!(app.input_mode, InputMode::Help { .. }), "back on the help popup");
        assert_eq!(app.game.speed, GameSpeed::Paused, "still paused under the popup");
    }
}
