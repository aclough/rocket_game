//! The mission script editor (28_1_MISSIONS_TAB.md §3): full screen,
//! roles and contract slots on the left, steps with live margins on the
//! right. What it offers for a step is what can be done at that line of
//! the script, read off the same dry run that shows the margins.

use super::text_field::{edit_text_field, FieldEdit, FieldKind};
use super::*;
use crate::game_state::SpacecraftId;
use crate::cargo::Collect;
use crate::location::LocationId;
use crate::rocket::RocketDesign;
use crate::mission::{
    planning_run, stand_after, ContractSlot, ContractSlotId, DryRun, MissionScript, Role, RoleId, RoleStart, RoleVehicle, SlotStart,
    Stand, Step, StepProblem, Whereabouts,
};
use crate::rocket_project::RocketProjectId;

/// Where new missions start from.
fn pad() -> LocationId {
    LocationId::of("earth_surface")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorPane {
    /// Roles, then contract slots, on one cursor.
    Roles,
    Steps,
}

/// The spacecraft the margins assume for a parked role. The script does
/// not name one; it is picked at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Planning {
    FreshAt(LocationId),
    Spacecraft(SpacecraftId),
}

/// What is being typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptField {
    MissionName,
    RoleName(RoleId),
    SlotName(ContractSlotId),
    SlotMass(ContractSlotId),
    WaitDays,
    /// Of a new rocket design, for a role that is there or one that
    /// will start this way.
    DesignName { role: Option<RoleId>, start: RoleStart },
}

/// A rocket to be designed: the designer is opened on it when the
/// editor asks.
#[derive(Debug, Clone)]
pub struct NewDraft {
    pub name: String,
    pub role: Option<RoleId>,
    pub start: RoleStart,
}

/// What a role does, for its designer to start from.
pub struct RoleTask {
    /// Aboard at its first flight, or at the start if it makes none.
    pub load_kg: f64,
    /// From where to where that flight is.
    pub flight: Option<(LocationId, LocationId)>,
}

impl ScriptField {
    fn kind(self) -> FieldKind {
        match self {
            ScriptField::SlotMass(_) | ScriptField::WaitDays => FieldKind::Number,
            _ => FieldKind::Text,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ScriptField::MissionName => "Mission name",
            ScriptField::RoleName(_) | ScriptField::SlotName(_) => "Name",
            ScriptField::SlotMass(_) => "Planning mass, kg",
            ScriptField::WaitDays => "Days to wait",
            ScriptField::DesignName { .. } => "Name of the new rocket",
        }
    }
}

/// What picking a row of a list does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PickAction {
    /// A design: for a new role, or to change one.
    Design(Option<RoleId>, RocketProjectId),
    /// A design still to be drawn, for the same.
    NewDesign(Option<RoleId>),
    /// How it starts. No role adds one; no design draws one.
    Start(Option<RoleId>, Option<RocketProjectId>, RoleStart),
    Plan(RoleId, Planning),
    /// A new slot, its cargo coming aboard this way.
    NewSlot(SlotStart),
    SlotMass(ContractSlotId, f64),
    TypeSlotMass(ContractSlotId),
    /// This vehicle flies; now where.
    Flyer(RoleId),
    Step(Step),
}

#[derive(Debug, Clone)]
pub struct PickRow {
    pub label: String,
    pub note: String,
    /// Whether it can be done as things stand. One that cannot is
    /// still offered: the design may be what is about to change.
    pub ok: bool,
    pub action: PickAction,
}

impl PickRow {
    fn new(label: impl Into<String>, note: impl Into<String>, action: PickAction) -> Self {
        PickRow { label: label.into(), note: note.into(), ok: true, action }
    }
}

/// What the editor has open over itself.
#[derive(Debug, Clone)]
pub enum EditorSub {
    Main,
    /// `[A]` in the steps: which kind of step.
    Verb,
    Pick { title: String, rows: Vec<PickRow>, selected: usize },
    Text { field: ScriptField, buffer: String },
    Help,
}

#[derive(Debug, Clone)]
pub struct ScriptEditorState {
    pub script: MissionScript,
    /// The script as the editor was opened on it.
    pub(super) opened: MissionScript,
    /// The saved script being edited; `None` for a new one.
    pub index: Option<usize>,
    pub pane: EditorPane,
    pub left: usize,
    pub step: usize,
    /// One per role; used for the parked ones.
    pub planning: Vec<Planning>,
    pub sub: EditorSub,
    /// Asked for and not yet opened.
    pub(super) new_draft: Option<NewDraft>,
}

impl ScriptEditorState {
    pub fn new(name: String) -> Self {
        let script = MissionScript { name, roles: Vec::new(), steps: Vec::new(), contracts: Vec::new() };
        ScriptEditorState {
            opened: script.clone(), script, index: None, pane: EditorPane::Roles, left: 0, step: 0, planning: Vec::new(), sub: EditorSub::Main,
            new_draft: None,
        }
    }

    pub fn edit(game: &GameState, index: usize) -> Self {
        let script = game.player_company.mission_scripts[index].clone();
        let mut state = ScriptEditorState { index: Some(index), pane: EditorPane::Steps, ..Self::new(String::new()) };
        for role in &script.roles {
            let first = state.default_planning(game, role.project);
            state.planning.push(first);
        }
        state.opened = script.clone();
        state.script = script;
        state
    }

    /// On a new script with one vehicle in it, off the pad with a
    /// payload aboard: what is left to write is where it goes.
    fn one_vehicle(game: &GameState, name: String, project: RocketProjectId, design: &str) -> Self {
        let mut state = Self::new(name);
        let role = state.set_role(game, None, project, design, RoleStart::OnPad);
        state.add_slot(SlotStart::Aboard(role));
        state.left = role.0;
        state.pane = EditorPane::Steps;
        state.opened = state.script.clone();
        state
    }

    /// On a new script with one vehicle in it that is out there already.
    fn one_spacecraft(game: &GameState, name: String, sc: &crate::game_state::Spacecraft, design: &str) -> Self {
        let mut state = Self::new(name);
        let role = state.set_role(game, None, sc.rocket_project_id, design, RoleStart::Parked);
        state.planning[role.0] = Planning::Spacecraft(sc.id);
        state.pane = EditorPane::Steps;
        state.opened = state.script.clone();
        state
    }

    pub(super) fn changed(&self) -> bool {
        self.script != self.opened
    }

    /// A slot for cargo that comes aboard this way, at a mass to plan
    /// with until the player gives one.
    fn add_slot(&mut self, start: SlotStart) {
        let (name, planning_kg) = match start {
            SlotStart::Aboard(_) => ("Payload", 1_000.0),
            SlotStart::Collected(_) => ("Sample", 100.0),
        };
        self.script.contracts.push(ContractSlot { name: self.unused_name(name), start, planning_kg });
        self.left = self.left_rows() - 1;
    }

    /// A free spacecraft of the design if there is one no other role is
    /// planned with, else a fresh one in LEO.
    fn default_planning(&self, game: &GameState, project: RocketProjectId) -> Planning {
        game.spacecraft_free_for(project).into_iter().map(Planning::Spacecraft)
            .find(|p| !self.planning.contains(p))
            .unwrap_or(Planning::FreshAt(LocationId::of("leo")))
    }

    /// What each role flies. With `flying`, that role flies the design
    /// given in place of its project's.
    fn vehicles(&self, game: &GameState, flying: Option<(RoleId, &RocketDesign)>) -> Vec<Option<RoleVehicle>> {
        let parked: Vec<(RoleId, SpacecraftId)> = self.planning.iter().enumerate()
            .filter_map(|(i, p)| match p {
                Planning::Spacecraft(id) => Some((RoleId(i), *id)),
                Planning::FreshAt(_) => None,
            }).collect();
        let mut vehicles = game.mission_vehicles(&self.script, &parked);
        for (i, role) in self.script.roles.iter().enumerate().filter(|(_, r)| r.start == RoleStart::Parked) {
            if let Planning::FreshAt(at) = self.planning[i] {
                vehicles[i] = game.player_company.rocket_projects.iter().find(|rp| rp.project_id == role.project)
                    .map(|rp| RoleVehicle { parked_at: Some(at), ..RoleVehicle::fresh(&rp.design) });
            }
        }
        if let Some((role, design)) = flying {
            let parked_at = match (self.script.roles[role.0].start, self.planning[role.0]) {
                (RoleStart::Parked, Planning::FreshAt(at)) => Some(at),
                (RoleStart::Parked, Planning::Spacecraft(id)) => game.spacecraft.iter().find(|s| s.id == id).map(|s| s.location),
                _ => None,
            };
            vehicles[role.0] = Some(RoleVehicle { parked_at, ..RoleVehicle::fresh(design) });
        }
        vehicles
    }

    /// The script on paper with `role` flying `design`.
    pub(super) fn dry_run_with(&self, game: &GameState, role: RoleId, design: &RocketDesign) -> Option<DryRun> {
        let vehicles = self.vehicles(game, Some((role, design)));
        Some(planning_run(&self.script, &vehicles, &self.script.planned_cargo(), pad(), &game.balance))
    }

    /// What `role` is asked to do, were it to fly `design`.
    pub(super) fn role_task(&self, game: &GameState, role: RoleId, design: &RocketDesign) -> Option<RoleTask> {
        let first = self.script.steps.iter().enumerate().find_map(|(i, s)| match s {
            Step::Fly { who, to } if *who == role => Some((i, *to)),
            _ => None,
        });
        let vehicles = self.vehicles(game, Some((role, design)));
        let stand = stand_after(
            &self.script, &vehicles, &self.script.planned_cargo(), pad(), &game.balance, first.map_or(0, |(i, _)| i),
        )?;
        let from = match stand.whereabouts(role) {
            Whereabouts::At(at) => at,
            _ => pad(),
        };
        Some(RoleTask { load_kg: stand.load_kg(role), flight: first.map(|(_, to)| (from, to)) })
    }

    /// Give `role` a design and a start, or add a role that has them.
    pub(super) fn set_role(
        &mut self, game: &GameState, role: Option<RoleId>, project: RocketProjectId, design: &str, start: RoleStart,
    ) -> RoleId {
        let role = role.unwrap_or_else(|| {
            let name = self.unused_name(design);
            self.planning.push(self.default_planning(game, project));
            self.script.roles.push(Role { name, project, start });
            RoleId(self.script.roles.len() - 1)
        });
        if self.script.roles[role.0].project != project {
            self.script.roles[role.0].project = project;
            self.planning[role.0] = self.default_planning(game, project);
        }
        self.script.roles[role.0].start = start;
        self.left = role.0;
        role
    }

    /// The script on paper as it stands; `None` while there is nothing
    /// to fly.
    pub fn dry_run(&self, game: &GameState) -> Option<DryRun> {
        (!self.script.roles.is_empty()).then(|| {
            planning_run(&self.script, &self.vehicles(game, None), &self.script.planned_cargo(), pad(), &game.balance)
        })
    }

    /// The line a new step goes in at: after the selected one.
    fn insert_at(&self) -> usize {
        if self.script.steps.is_empty() { 0 } else { self.step + 1 }
    }

    /// How things stand where a new step would go.
    fn stand(&self, game: &GameState) -> Option<Stand> {
        stand_after(&self.script, &self.vehicles(game, None), &self.script.planned_cargo(), pad(), &game.balance, self.insert_at())
    }

    pub fn left_rows(&self) -> usize {
        self.script.roles.len() + self.script.contracts.len()
    }

    pub fn selected_role(&self) -> Option<RoleId> {
        (self.left < self.script.roles.len()).then_some(RoleId(self.left))
    }

    pub fn selected_slot(&self) -> Option<ContractSlotId> {
        self.left.checked_sub(self.script.roles.len()).filter(|i| *i < self.script.contracts.len()).map(ContractSlotId)
    }

    fn role_name(&self, id: RoleId) -> &str {
        &self.script.roles[id.0].name
    }

    fn open(&mut self, title: impl Into<String>, rows: Vec<PickRow>, empty: &str) -> Option<String> {
        if rows.is_empty() {
            return Some(empty.to_string());
        }
        self.sub = EditorSub::Pick { title: title.into(), rows, selected: 0 };
        None
    }

    // ── What is on offer ────────────────────────────────────────────

    fn pick_design(&mut self, game: &GameState, role: Option<RoleId>) -> Option<String> {
        let mut rows = vec![PickRow::new("[N] A new design", "drawn here, for this mission", PickAction::NewDesign(role))];
        rows.extend(game.player_company.rocket_projects.iter().filter(|rp| !rp.retired).map(|rp| {
            let status = if rp.is_proposed() { "draft" } else { rp.status.label() };
            PickRow::new(rp.design.name.clone(), status, PickAction::Design(role, rp.project_id))
        }));
        self.open("Which design?", rows, "")
    }

    fn pick_start(&mut self, role: Option<RoleId>, project: Option<RocketProjectId>) -> Option<String> {
        let mut starts = vec![RoleStart::OnPad];
        starts.extend((0..self.script.roles.len()).map(RoleId).filter(|r| Some(*r) != role).map(RoleStart::CarriedBy));
        starts.push(RoleStart::Parked);
        if let Some(role) = role {
            // Not aboard something it is itself carrying.
            starts.retain(|s| self.script.can_start(role, *s));
        }
        let rows = starts.into_iter().map(|s| {
            let label = match s {
                RoleStart::OnPad => "On the pad: its first flight is its launch".to_string(),
                RoleStart::CarriedBy(on) => format!("Aboard {}", self.role_name(on)),
                RoleStart::Parked => "Already in space: picked at launch".to_string(),
            };
            PickRow::new(label, "", PickAction::Start(role, project, s))
        }).collect();
        self.open("How does it start?", rows, "")
    }

    fn pick_planning(&mut self, game: &GameState, role: RoleId) -> Option<String> {
        let project = self.script.roles[role.0].project;
        let others: Vec<Planning> = (0..self.planning.len()).filter(|i| *i != role.0 && self.script.roles[*i].start == RoleStart::Parked)
            .map(|i| self.planning[i]).collect();
        let mut rows: Vec<PickRow> = game.spacecraft_free_for(project).into_iter()
            .filter(|id| !others.contains(&Planning::Spacecraft(*id)))
            .filter_map(|id| game.spacecraft.iter().find(|s| s.id == id))
            .map(|s| PickRow::new(
                format!("{} at {}", s.name, s.location.location().display_name),
                format!("{:.0} m/s left", s.remaining_delta_v()),
                PickAction::Plan(role, Planning::Spacecraft(s.id)),
            )).collect();
        rows.extend(DELTA_V_MAP.locations().iter().map(|l| LocationId::of(l.id)).filter(|l| *l != pad())
            .map(|l| PickRow::new(format!("A fresh one at {}", l.location().display_name), "", PickAction::Plan(role, Planning::FreshAt(l)))));
        let now = self.planning[role.0];
        let selected = rows.iter().position(|r| r.action == PickAction::Plan(role, now)).unwrap_or(0);
        self.sub = EditorSub::Pick { title: format!("Plan with which {}?", self.role_name(role)), rows, selected };
        None
    }

    /// Packed on a role on the ground, or collected at any of the places
    /// that have something.
    fn pick_slot_start(&mut self) -> Option<String> {
        let mut rows: Vec<PickRow> = (0..self.script.roles.len()).map(RoleId).filter(|r| self.script.starts_on_ground(*r))
            .map(|r| PickRow::new(self.role_name(r), "packed on the ground", PickAction::NewSlot(SlotStart::Aboard(r)))).collect();
        rows.extend(DELTA_V_MAP.locations().iter().map(|l| LocationId::of(l.id)).flat_map(|from| {
            from.cargo_offered().iter().map(move |&kind| PickRow::new(
                format!("Collected at {}", from.location().display_name), kind.name(),
                PickAction::NewSlot(SlotStart::Collected(Collect { kind, from })),
            ))
        }));
        self.open("Cargo aboard which role, or from where?", rows, "")
    }

    fn pick_slot_mass(&mut self, game: &GameState, slot: ContractSlotId) -> Option<String> {
        let mut rows = vec![PickRow::new("Type a mass", "", PickAction::TypeSlotMass(slot))];
        rows.extend(game.contracts_free_for_slot(&self.script.contracts[slot.0]).into_iter()
            .filter_map(|id| game.player_company.active_contracts.iter().find(|c| c.id == id))
            .map(|c| PickRow::new(format!("As {}", c.name), format!("{:.0} kg", c.payload_kg), PickAction::SlotMass(slot, c.payload_kg))));
        self.open(format!("Plan {} at what mass?", self.script.contracts[slot.0].name), rows, "")
    }

    fn pick_flyer(&mut self, game: &GameState) -> Option<String> {
        let stand = self.stand(game)?;
        let who: Vec<RoleId> = stand.roles().filter(|r| matches!(stand.whereabouts(*r), Whereabouts::OnPad | Whereabouts::At(_))).collect();
        if let [only] = who[..] {
            return self.pick_destination(game, only);
        }
        let rows = who.into_iter().map(|r| {
            let at = match stand.whereabouts(r) {
                Whereabouts::At(l) => format!("at {}", l.location().display_name),
                _ => "on the pad".into(),
            };
            PickRow::new(self.role_name(r), at, PickAction::Flyer(r))
        }).collect();
        self.open("Who flies?", rows, "Nothing is free to fly at this point")
    }

    /// Every place, those the vehicle can get to from here first and
    /// cheapest first, by the flight the dry run would make of it.
    fn pick_destination(&mut self, game: &GameState, who: RoleId) -> Option<String> {
        let stand = self.stand(game)?;
        let mut found = stand.destinations(who, pad(), &game.balance);
        let cost = |r: &crate::mission::StepReport| r.dv_needed.unwrap_or(f64::INFINITY);
        found.sort_by(|(_, a), (_, b)| a.problem.is_some().cmp(&b.problem.is_some()).then(cost(a).total_cmp(&cost(b))));
        let rows = found.into_iter().map(|(to, report)| PickRow {
            label: to.location().display_name.to_string(),
            note: match &report.problem {
                // Nearly all of them, for most vehicles: the list says
                // who, from where and to where already.
                Some(StepProblem::Unreachable { .. }) => "out of reach".into(),
                Some(p) => p.describe(&self.script),
                None => format!("{:.0} m/s, leaves {:.0}", report.dv_needed.unwrap_or(0.0), report.dv_left.unwrap_or(0.0)),
            },
            ok: report.problem.is_none(),
            action: PickAction::Step(Step::Fly { who, to }),
        }).collect();
        self.open(format!("{} flies where?", self.role_name(who)), rows, "There is nowhere to go")
    }

    fn pick_pair(&mut self, game: &GameState, docking: bool) -> Option<String> {
        let stand = self.stand(game)?;
        let mut rows = Vec::new();
        for a in stand.roles() {
            let Whereabouts::At(at) = stand.whereabouts(a) else { continue };
            for b in stand.roles().filter(|b| *b != a) {
                let (step, label) = if docking {
                    (Step::Dock { who: a, onto: b }, format!("{} onto {}", self.role_name(a), self.role_name(b)))
                } else {
                    (Step::Release { carrier: a, who: b }, format!("{} lets go {}", self.role_name(a), self.role_name(b)))
                };
                let wanted = if docking { Whereabouts::At(at) } else { Whereabouts::Aboard(a) };
                if stand.whereabouts(b) == wanted {
                    let portless = docking.then(|| stand.portless(a, b)).flatten();
                    let note = match portless {
                        Some(role) => StepProblem::NoPort { role }.describe(&self.script),
                        None => format!("at {}", at.location().display_name),
                    };
                    rows.push(PickRow { label, note, ok: portless.is_none(), action: PickAction::Step(step) });
                }
            }
        }
        if docking {
            self.open("Dock what?", rows, "No two vehicles are in the same place at this point")
        } else {
            self.open("Release what?", rows, "Nothing free is carrying anything at this point")
        }
    }

    fn pick_abandon(&mut self, game: &GameState) -> Option<String> {
        let stand = self.stand(game)?;
        let rows = stand.roles().filter_map(|r| match stand.whereabouts(r) {
            Whereabouts::At(l) => Some(PickRow::new(
                self.role_name(r), format!("at {}", l.location().display_name), PickAction::Step(Step::Abandon { who: r }),
            )),
            _ => None,
        }).collect();
        self.open("Abandon what?", rows, "Nothing is out there on its own at this point")
    }

    fn pick_delivery(&mut self, game: &GameState) -> Option<String> {
        let stand = self.stand(game)?;
        let rows = (0..self.script.contracts.len()).map(ContractSlotId).filter_map(|s| {
            let at = stand.deliverable_at(s)?;
            Some(PickRow::new(
                self.script.contracts[s.0].name.clone(), format!("at {}", at.location().display_name),
                PickAction::Step(Step::Deliver { slot: s }),
            ))
        }).collect();
        self.open("Deliver what?", rows, "No contract cargo is on a free vehicle at this point")
    }

    fn pick_load(&mut self, game: &GameState) -> Option<String> {
        let stand = self.stand(game)?;
        let mut rows = Vec::new();
        for (i, slot) in self.script.contracts.iter().enumerate() {
            let Some(collect) = slot.collected() else { continue };
            let slot_id = ContractSlotId(i);
            // Once per slot, anywhere in the script.
            if self.script.steps.iter().any(|s| matches!(s, Step::Load { slot, .. } if *slot == slot_id)) {
                continue;
            }
            rows.extend(stand.roles().filter(|r| stand.whereabouts(*r) == Whereabouts::At(collect.from)).map(|r| PickRow::new(
                format!("{} aboard {}", slot.name, self.role_name(r)), format!("at {}", collect.from.location().display_name),
                PickAction::Step(Step::Load { slot: slot_id, who: r }),
            )));
        }
        self.open("Load what?", rows, "No vehicle is where cargo still to be loaded is found: add the cargo with [←] then [C]")
    }

    fn pick_transfer(&mut self, game: &GameState) -> Option<String> {
        let stand = self.stand(game)?;
        let rows = (0..self.script.contracts.len()).map(ContractSlotId).flat_map(|slot| {
            stand.transferable_to(slot).into_iter().map(move |to| (slot, to))
        }).map(|(slot, to)| PickRow::new(
            format!("{} to {}", self.script.contracts[slot.0].name, self.role_name(to)), "",
            PickAction::Step(Step::Transfer { slot, to }),
        )).collect();
        self.open("Transfer what?", rows, "No cargo is on a vehicle docked with another at this point")
    }

    // ── What a pick or a typed value does ───────────────────────────

    fn add_step(&mut self, step: Step) {
        let at = self.insert_at();
        self.script.steps.insert(at, step);
        self.step = at;
    }

    fn unused_name(&self, base: &str) -> String {
        let taken = |n: &str| self.script.roles.iter().any(|r| r.name == n) || self.script.contracts.iter().any(|s| s.name == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).expect("numbers do not run out")
    }

    fn act(&mut self, game: &GameState, action: PickAction) -> Option<String> {
        match action {
            PickAction::Design(None, project) => return self.pick_start(None, Some(project)),
            PickAction::NewDesign(None) => return self.pick_start(None, None),
            PickAction::NewDesign(Some(role)) => self.ask_design_name(Some(role), self.script.roles[role.0].start),
            PickAction::Design(Some(role), project) => {
                self.script.roles[role.0].project = project;
                self.planning[role.0] = self.default_planning(game, project);
            }
            PickAction::Start(role, None, start) => self.ask_design_name(role, start),
            PickAction::Start(role, Some(project), start) => {
                let design = game.player_company.rocket_projects.iter().find(|rp| rp.project_id == project)
                    .map_or("Role", |rp| rp.design.name.as_str());
                let role = self.set_role(game, role, project, design, start);
                if start == RoleStart::Parked {
                    return self.pick_planning(game, role);
                }
            }
            PickAction::Plan(role, planning) => self.planning[role.0] = planning,
            PickAction::NewSlot(start) => {
                self.add_slot(start);
                return self.pick_slot_mass(game, ContractSlotId(self.script.contracts.len() - 1));
            }
            PickAction::SlotMass(slot, kg) => self.script.contracts[slot.0].planning_kg = kg,
            PickAction::TypeSlotMass(slot) => {
                let buffer = format!("{:.0}", self.script.contracts[slot.0].planning_kg);
                self.sub = EditorSub::Text { field: ScriptField::SlotMass(slot), buffer };
            }
            PickAction::Flyer(who) => return self.pick_destination(game, who),
            PickAction::Step(step) => self.add_step(step),
        }
        None
    }

    fn ask_design_name(&mut self, role: Option<RoleId>, start: RoleStart) {
        self.sub = EditorSub::Text { field: ScriptField::DesignName { role, start }, buffer: String::new() };
    }

    fn commit_text(&mut self, game: &GameState, field: ScriptField, text: &str) -> Option<String> {
        let text = text.trim();
        match field {
            ScriptField::SlotMass(slot) => match text.parse::<f64>() {
                Ok(kg) if kg.is_finite() => self.script.contracts[slot.0].planning_kg = kg,
                _ => return Some(format!("{text:?} is not a mass")),
            },
            ScriptField::WaitDays => match text.parse::<u32>() {
                Ok(days) if days > 0 => self.add_step(Step::Wait { days }),
                _ => return Some(format!("{text:?} is not a number of days")),
            },
            _ if text.is_empty() => return Some("A name cannot be empty".into()),
            ScriptField::DesignName { role, start } => {
                self.new_draft = Some(NewDraft { name: text.to_string(), role, start });
            }
            ScriptField::MissionName => {
                let taken = game.player_company.mission_scripts.iter().enumerate().any(|(i, s)| Some(i) != self.index && s.name == text);
                if taken {
                    return Some(format!("There is already a mission called {text}"));
                }
                self.script.name = text.to_string();
            }
            ScriptField::RoleName(role) => {
                if self.script.roles.iter().enumerate().any(|(i, r)| i != role.0 && r.name == text) {
                    return Some(format!("There is already a role called {text}"));
                }
                self.script.roles[role.0].name = text.to_string();
            }
            ScriptField::SlotName(slot) => {
                if self.script.contracts.iter().enumerate().any(|(i, s)| i != slot.0 && s.name == text) {
                    return Some(format!("There is already a slot called {text}"));
                }
                self.script.contracts[slot.0].name = text.to_string();
            }
        }
        None
    }

    // ── Keys ────────────────────────────────────────────────────────

    /// One key on the editor itself. A message for the player, if there
    /// is one.
    fn main_key(&mut self, game: &GameState, key: KeyCode) -> Option<String> {
        match key {
            KeyCode::Tab => {
                self.pane = if self.pane == EditorPane::Roles { EditorPane::Steps } else { EditorPane::Roles };
            }
            KeyCode::Left => self.pane = EditorPane::Roles,
            KeyCode::Right => self.pane = EditorPane::Steps,
            KeyCode::Char('?') => self.sub = EditorSub::Help,
            KeyCode::Char('n') | KeyCode::Char('N') => {
                self.sub = EditorSub::Text { field: ScriptField::MissionName, buffer: self.script.name.clone() };
            }
            _ => return match self.pane {
                EditorPane::Roles => self.roles_key(game, key),
                EditorPane::Steps => self.steps_key(key),
            },
        }
        None
    }

    fn roles_key(&mut self, game: &GameState, key: KeyCode) -> Option<String> {
        let (role, slot) = (self.selected_role(), self.selected_slot());
        match (key, role, slot) {
            (KeyCode::Up, ..) => cursor_up(&mut self.left),
            (KeyCode::Down, ..) => {
                let rows = self.left_rows();
                cursor_down(&mut self.left, rows);
            }
            (KeyCode::Char('a' | 'A'), ..) => return self.pick_design(game, None),
            (KeyCode::Char('c' | 'C'), ..) => return self.pick_slot_start(),
            (KeyCode::Enter, Some(role), _) => return self.pick_design(game, Some(role)),
            (KeyCode::Enter, _, Some(slot)) => return self.pick_slot_mass(game, slot),
            (KeyCode::Char('s' | 'S'), Some(role), _) => {
                let project = self.script.roles[role.0].project;
                return self.pick_start(Some(role), Some(project));
            }
            (KeyCode::Char('p' | 'P'), Some(role), _) => {
                if self.script.roles[role.0].start != RoleStart::Parked {
                    return Some("Only a role that is already in space is planned with a spacecraft".into());
                }
                return self.pick_planning(game, role);
            }
            (KeyCode::Char('r' | 'R'), Some(role), _) => {
                self.sub = EditorSub::Text { field: ScriptField::RoleName(role), buffer: self.role_name(role).to_string() };
            }
            (KeyCode::Char('r' | 'R'), _, Some(slot)) => {
                self.sub = EditorSub::Text { field: ScriptField::SlotName(slot), buffer: self.script.contracts[slot.0].name.clone() };
            }
            (KeyCode::Char('x' | 'X'), ..) => {
                let removed = match (role, slot) {
                    (Some(role), _) => self.script.remove_role(role).map(|()| { self.planning.remove(role.0); }),
                    (_, Some(slot)) => self.script.remove_slot(slot),
                    _ => return None,
                };
                let rows = self.left_rows();
                clamp_cursor(&mut self.left, rows);
                return removed.err();
            }
            _ => {}
        }
        None
    }

    fn steps_key(&mut self, key: KeyCode) -> Option<String> {
        let len = self.script.steps.len();
        match key {
            KeyCode::Up => cursor_up(&mut self.step),
            KeyCode::Down => cursor_down(&mut self.step, len),
            KeyCode::Char('a' | 'A') | KeyCode::Enter => {
                if self.script.roles.is_empty() {
                    return Some("Add a role first: [←] then [A]".into());
                }
                if let Some(problem) = self.script.validate().into_iter().next() {
                    return Some(format!("First put this right: {problem}"));
                }
                self.sub = EditorSub::Verb;
            }
            KeyCode::Char('x' | 'X') if len > 0 => {
                self.script.steps.remove(self.step);
                clamp_cursor(&mut self.step, len - 1);
            }
            KeyCode::Char('[') if len > 0 && self.step > 0 => {
                self.script.steps.swap(self.step, self.step - 1);
                self.step -= 1;
            }
            KeyCode::Char(']') if self.step + 1 < len => {
                self.script.steps.swap(self.step, self.step + 1);
                self.step += 1;
            }
            _ => {}
        }
        None
    }

    fn verb_key(&mut self, game: &GameState, key: KeyCode) -> Option<String> {
        let KeyCode::Char(c) = key else { return None };
        match c.to_ascii_lowercase() {
            'f' => self.pick_flyer(game),
            'r' => self.pick_pair(game, false),
            'd' => self.pick_pair(game, true),
            'w' => {
                self.sub = EditorSub::Text { field: ScriptField::WaitDays, buffer: String::new() };
                None
            }
            'b' => self.pick_abandon(game),
            'v' => self.pick_delivery(game),
            'l' => self.pick_load(game),
            't' => self.pick_transfer(game),
            _ => None,
        }
    }

    /// One key, anywhere in the editor but `Esc` and `D` on the editor itself.
    fn key(&mut self, game: &GameState, key: KeyCode) -> Option<String> {
        // Out of the state while it is acted on; what stays open goes
        // back.
        match std::mem::replace(&mut self.sub, EditorSub::Main) {
            EditorSub::Main => self.main_key(game, key),
            EditorSub::Help => None,
            EditorSub::Verb => self.verb_key(game, key),
            EditorSub::Pick { title, rows, mut selected } => {
                match key {
                    KeyCode::Esc => return None,
                    KeyCode::Enter => return self.act(game, rows[selected].action),
                    KeyCode::Char('n' | 'N') => if let Some(new) = rows.iter().find(|r| matches!(r.action, PickAction::NewDesign(_))) {
                        return self.act(game, new.action);
                    },
                    KeyCode::Up => cursor_up(&mut selected),
                    KeyCode::Down => cursor_down(&mut selected, rows.len()),
                    _ => {}
                }
                self.sub = EditorSub::Pick { title, rows, selected };
                None
            }
            EditorSub::Text { field, mut buffer } => match edit_text_field(key, &mut buffer, field.kind()) {
                FieldEdit::Cancel => None,
                FieldEdit::Commit => {
                    let refused = self.commit_text(game, field, &buffer);
                    if refused.is_some() {
                        self.sub = EditorSub::Text { field, buffer };
                    }
                    refused
                }
                FieldEdit::Continue => {
                    self.sub = EditorSub::Text { field, buffer };
                    None
                }
            },
        }
    }
}

impl App {
    /// The editor on a new script, under a name nothing else has.
    pub(super) fn new_mission_script(&mut self) {
        let state = Box::new(ScriptEditorState::new(self.unused_mission_name()));
        self.enter_modal(InputMode::ScriptEditor { state });
    }

    fn unused_mission_name(&self) -> String {
        let scripts = &self.game.player_company.mission_scripts;
        (1..).map(|n| format!("Mission {n}")).find(|n| scripts.iter().all(|s| s.name != *n)).expect("numbers do not run out")
    }

    /// `[P]` in Launches: the editor on a mission for the rocket under
    /// the cursor, or on an empty one when there is none
    /// (28_2_DOCKING_AND_CARGO.md §4).
    pub(super) fn plan_with_selected_rocket(&mut self) {
        let rockets = self.game.player_company.ready_rockets_in_display_order();
        let Some(rocket) = rockets.get(self.selected_item) else { return self.new_mission_script() };
        let state = ScriptEditorState::one_vehicle(
            &self.game, self.unused_mission_name(), rocket.rocket_project_id, &rocket.rocket_name,
        );
        self.enter_modal(InputMode::ScriptEditor { state: Box::new(state) });
    }

    /// `[P]` on a spacecraft: a mission that begins with it where it is.
    pub(super) fn plan_with_spacecraft(&mut self, index: usize) {
        if self.held_by_mission(index) {
            return;
        }
        let sc = &self.game.spacecraft[index];
        let project = self.game.player_company.rocket_projects.iter().find(|rp| rp.project_id == sc.rocket_project_id);
        let Some(design) = project.map(|rp| rp.design.name.clone()) else {
            self.status_message = Some(format!("{} has no design to plan with", sc.name));
            return;
        };
        if !sc.payloads.is_empty() {
            self.status_message = Some(format!("{} is carrying something, and a mission takes it empty", sc.name));
            return;
        }
        let state = ScriptEditorState::one_spacecraft(&self.game, self.unused_mission_name(), sc, &design);
        self.enter_modal(InputMode::ScriptEditor { state: Box::new(state) });
    }

    pub(super) fn handle_script_editor_key(&mut self, key: KeyCode) {
        self.status_message = None;
        let InputMode::ScriptEditor { state } = &mut self.input_mode else { return };
        if matches!(state.sub, EditorSub::Main) {
            match key {
                KeyCode::Esc => {
                    let state = state.clone();
                    return self.leave_editor(InputMode::ScriptEditor { state });
                }
                KeyCode::Char('d' | 'D') => {
                    let state = state.clone();
                    self.exit_modal();
                    return self.save_script(*state);
                }
                _ => {}
            }
        }
        // The keys that reach past the script, to the design of the
        // role under the cursor.
        let role = state.selected_role().filter(|_| state.pane == EditorPane::Roles && matches!(state.sub, EditorSub::Main));
        match (key, role) {
            (KeyCode::Char('e' | 'E'), Some(role)) => {
                let back = (**state).clone();
                return self.edit_role_draft(back, role);
            }
            (KeyCode::Char('g' | 'G'), Some(role)) => {
                let project = state.script.roles[role.0].project;
                return self.research_role_draft(project);
            }
            _ => {}
        }
        self.status_message = state.key(&self.game, key);
        if let Some(want) = state.new_draft.take() {
            let back = (**state).clone();
            self.design_for_mission(back, want);
        }
    }

    /// `[D]` keeps the script, and shows it on the Missions tab; one
    /// with nobody in it is dropped. So is a draft no script ended up
    /// using.
    fn save_script(&mut self, state: ScriptEditorState) {
        let scripts = &mut self.game.player_company.mission_scripts;
        match state.index {
            Some(i) => scripts[i] = state.script,
            None if state.script.roles.is_empty() => {}
            None => {
                scripts.push(state.script);
                self.selected_item = scripts.len() - 1;
                // It may have been begun on the Launches tab.
                self.active_tab = Tab::Missions;
            }
        }
        self.content_scroll = 0;
        self.game.player_company.sweep_drafts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_state::tests::missions::{apollo, sample_return, tug_again, tug_and_comsat};
    use crate::ui::modals::help_tests::render;

    fn app(game: GameState) -> App {
        let mut app = App::new(game);
        app.active_tab = Tab::Missions;
        app.focused_pane = FocusedPane::Content;
        app
    }

    fn state(app: &App) -> &ScriptEditorState {
        let InputMode::ScriptEditor { state } = &app.input_mode else { panic!("{:?}", app.input_mode) };
        state
    }

    /// Letters as typed; `⏎ ⎋ ↑ ↓ ← →` for the keys they look like.
    fn type_keys(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.handle_key(match c {
                '⏎' => KeyCode::Enter,
                '⎋' => KeyCode::Esc,
                '⌫' => KeyCode::Backspace,
                '↑' => KeyCode::Up,
                '↓' => KeyCode::Down,
                '←' => KeyCode::Left,
                '→' => KeyCode::Right,
                c => KeyCode::Char(c),
            });
        }
    }

    /// Move the open list to the row that starts with `label`, and take
    /// it.
    fn choose(app: &mut App, label: &str) {
        let EditorSub::Pick { rows, selected, .. } = &state(app).sub else {
            panic!("no list open for {label}: {:?} {:?}", state(app).sub, app.status_message)
        };
        let want = rows.iter().position(|r| r.label.starts_with(label))
            .unwrap_or_else(|| panic!("{label} not in {:?}", rows.iter().map(|r| &r.label).collect::<Vec<_>>()));
        let key = if want < *selected { "↑" } else { "↓" };
        let n = want.abs_diff(*selected);
        type_keys(app, &key.repeat(n));
        type_keys(app, "⏎");
    }

    /// The tug and comsat written from nothing at the keyboard, then
    /// launched and flown to payment.
    #[test]
    fn a_mission_written_at_the_keyboard_flies() {
        let (game, wanted) = tug_and_comsat();
        let mut app = app(game);
        type_keys(&mut app, "n");
        assert_eq!(state(&app).script.name, "Mission 1");
        type_keys(&mut app, "n⌫⌫⌫⌫⌫⌫⌫⌫⌫Comsat by tug⏎");
        // Roles.
        type_keys(&mut app, "a");
        choose(&mut app, "Saturn");
        choose(&mut app, "On the pad");
        type_keys(&mut app, "r⌫⌫⌫⌫⌫⌫Booster⏎a");
        choose(&mut app, "CSM");
        choose(&mut app, "Aboard Booster");
        type_keys(&mut app, "r⌫⌫⌫Tug⏎c");
        choose(&mut app, "Tug");
        choose(&mut app, "As Comsat 1");
        assert_eq!(state(&app).script.contracts[0].planning_kg, 500.0);
        type_keys(&mut app, "⏎");
        choose(&mut app, "Type a mass");
        type_keys(&mut app, "⌫⌫⌫1000⏎");
        // Steps. Only one vehicle can fly at first, so it is not asked.
        type_keys(&mut app, "→af");
        choose(&mut app, "Low Earth Orbit");
        type_keys(&mut app, "ar");
        choose(&mut app, "Booster lets go Tug");
        type_keys(&mut app, "ab");
        choose(&mut app, "Booster");
        type_keys(&mut app, "af");
        choose(&mut app, "Geostationary Orbit");
        type_keys(&mut app, "av");
        choose(&mut app, "Payload");
        type_keys(&mut app, "af");
        choose(&mut app, "Geostationary Transfer");

        for (w, h) in [(80, 24), (120, 40)] {
            let screen = render(&app, w, h);
            for text in ["Comsat by tug", "closes", "Deliver  Payload", "Δv left  days"] {
                assert!(screen.contains(text), "{text} missing at {w}:\n{screen}");
            }
        }
        type_keys(&mut app, "d");
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!(app.game.player_company.mission_scripts, vec![wanted]);

        type_keys(&mut app, "l⏎");
        for _ in 0..40 {
            app.game.advance_day();
        }
        assert_eq!(app.game.mission_runs[0].state, crate::mission::RunState::Done);
        assert!(app.game.player_company.active_contracts.is_empty(), "delivered");
    }

    /// `[P]` in Launches takes the rocket under the cursor, and the
    /// mission is kept only if it is saved.
    #[test]
    fn a_ready_rocket_is_planned_with_from_launches() {
        let mut app = app(tug_and_comsat().0);
        app.active_tab = Tab::Launches;
        let rocket = app.game.player_company.ready_rockets_in_display_order()[0].clone();

        // Looked at and left: nothing is kept or asked.
        type_keys(&mut app, "p⎋");
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(app.game.player_company.mission_scripts.is_empty());
        assert_eq!(app.active_tab, Tab::Launches);

        type_keys(&mut app, "p");
        assert_eq!(state(&app).script.roles[0].project, rocket.rocket_project_id);
        assert_eq!(state(&app).script.contracts[0].start, SlotStart::Aboard(RoleId(0)));
        type_keys(&mut app, "af");
        choose(&mut app, "Low Earth Orbit");
        type_keys(&mut app, "av");
        choose(&mut app, "Payload");
        let screen = render(&app, 80, 24);
        assert!(screen.contains("Deliver  Payload") && screen.contains("[D] Done"), "{screen}");

        // With something to lose it asks, and any key but Y goes back.
        type_keys(&mut app, "⎋");
        assert!(render(&app, 80, 24).contains("Leave without saving?"));
        type_keys(&mut app, "n");
        assert_eq!(state(&app).script.steps.len(), 2);
        type_keys(&mut app, "⎋y");
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(app.game.player_company.mission_scripts.is_empty());

        // Saved, it is there on the Missions tab.
        type_keys(&mut app, "paf");
        choose(&mut app, "Low Earth Orbit");
        type_keys(&mut app, "d");
        assert_eq!((app.active_tab, app.selected_item), (Tab::Missions, 0));
        assert_eq!(app.game.player_company.mission_scripts.len(), 1);

        // A change to a saved one can be dropped too.
        type_keys(&mut app, "⏎x⎋y");
        assert_eq!(app.game.player_company.mission_scripts[0].steps.len(), 1);

        // No rocket to take: an empty mission.
        app.active_tab = Tab::Launches;
        app.game.player_company.manufacturing.inventory.rockets.clear();
        type_keys(&mut app, "p");
        assert!(state(&app).script.roles.is_empty());
    }

    /// The choices for a step are what can be done at that line, not at
    /// the end of the script.
    #[test]
    fn a_step_is_offered_what_its_line_allows() {
        let (mut game, script) = apollo();
        game.player_company.mission_scripts.push(script);
        let mut app = app(game);
        type_keys(&mut app, "⏎");
        let labels = |app: &App| match &state(app).sub {
            EditorSub::Pick { rows, .. } => rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        // After step 1 the stack is in LEO, whole.
        type_keys(&mut app, "ar");
        assert_eq!(labels(&app), ["Saturn lets go CSM"], "the LEM is the CSM's to let go");
        type_keys(&mut app, "⎋ad");
        assert_eq!(app.status_message.as_deref(), Some("No two vehicles are in the same place at this point"));
        // After step 8 the lander is back in lunar orbit beside the ship.
        type_keys(&mut app, "↓↓↓↓↓↓↓ad");
        assert_eq!(labels(&app), ["CSM onto LEM", "LEM onto CSM"]);
        // Both can fly; the ship's list is sorted, and says why not.
        type_keys(&mut app, "⎋af");
        assert_eq!(labels(&app), ["CSM", "LEM"], "the abandoned Saturn is not offered");
        choose(&mut app, "LEM");
        let EditorSub::Pick { rows, .. } = &state(&app).sub else { panic!() };
        let bad = rows.iter().position(|r| !r.ok).expect("the spent lander cannot go everywhere");
        assert!(rows[bad..].iter().all(|r| !r.ok && !r.note.is_empty()), "the ones it cannot reach come last, with why");
        assert!(rows.iter().any(|r| r.label == "Mars Surface" && r.note == "out of reach"), "{rows:?}");
        type_keys(&mut app, "⎋");
        assert_eq!(state(&app).script.steps.len(), 12, "nothing was added");
    }

    /// A script that does not close can be written on past: the design
    /// may be what is wrong. It shows where, and cannot be launched.
    #[test]
    fn a_step_that_does_not_close_can_be_written_past() {
        let (mut game, script) = apollo();
        game.player_company.rocket_projects[2].design.stage_groups[0][0].propellant_mass_kg = 6_500.0;
        game.player_company.mission_scripts.push(script);
        let mut app = app(game);
        type_keys(&mut app, "⏎↓↓↓↓↓↓↓x"); // the ascent that does not close
        assert_eq!(state(&app).script.steps.len(), 11);
        type_keys(&mut app, "↑af");
        choose(&mut app, "LEM");
        let EditorSub::Pick { rows, .. } = &state(&app).sub else { panic!() };
        assert!(!rows.iter().find(|r| r.label == "Lunar Orbit").unwrap().ok);
        choose(&mut app, "Lunar Orbit");
        assert!(render(&app, 120, 40).contains("LEM cannot reach Lunar Orbit"));
        // The next step still knows where the lander is meant to be.
        type_keys(&mut app, "ad");
        choose(&mut app, "LEM onto CSM");
        assert_eq!(state(&app).script.steps[8], Step::Dock { who: RoleId(2), onto: RoleId(1) });
        assert!(render(&app, 120, 40).contains("does not close"));
    }

    /// A dock that wants a port is offered, marked, and says whose.
    #[test]
    fn a_dock_without_a_port_says_so() {
        let (mut game, script) = apollo();
        game.player_company.rocket_projects[1].design.stage_groups[0][0].docking_port = None;
        game.player_company.mission_scripts.push(script);
        let mut app = app(game);
        type_keys(&mut app, "⏎↓↓↓↓↓↓↓↓x"); // the dock
        type_keys(&mut app, "↑ad");
        let EditorSub::Pick { rows, .. } = &state(&app).sub else { panic!("{:?}", state(&app).sub) };
        let row = rows.iter().find(|r| r.label == "LEM onto CSM").unwrap();
        assert!(!row.ok && row.note == "CSM has no docking port", "{row:?}");
        choose(&mut app, "LEM onto CSM");
        assert!(render(&app, 120, 40).contains("CSM has no docking port"));
    }

    #[test]
    fn steps_move_and_go() {
        let (mut game, script) = apollo();
        game.player_company.mission_scripts.push(script.clone());
        let mut app = app(game);
        type_keys(&mut app, "⏎]");
        assert_eq!((state(&app).script.steps[1], state(&app).step), (script.steps[0], 1));
        type_keys(&mut app, "[[");
        assert_eq!((&state(&app).script, state(&app).step), (&script, 0), "back, and stopped at the top");
        type_keys(&mut app, "aw⏎");
        assert!(matches!(state(&app).sub, EditorSub::Text { .. }), "no days is refused");
        type_keys(&mut app, "12⏎");
        assert_eq!(state(&app).script.steps[1], Step::Wait { days: 12 });
        type_keys(&mut app, "xd");
        assert_eq!(app.game.player_company.mission_scripts, vec![script], "saved over itself");
    }

    /// Taking a role away keeps every other step, slot and carrier
    /// pointing at the role it meant; one still in use stays.
    #[test]
    fn roles_and_slots_are_removed_only_when_unused() {
        let (mut game, script) = tug_and_comsat();
        game.player_company.mission_scripts.push(script.clone());
        let mut app = app(game);
        type_keys(&mut app, "⏎←x");
        assert_eq!(app.status_message.as_deref(), Some("Booster is named by step 1"));
        type_keys(&mut app, "↓↓x");
        assert_eq!(app.status_message.as_deref(), Some("Payload is delivered by step 5"));
        // A spare on the end, then one in front of it in the list.
        type_keys(&mut app, "a");
        choose(&mut app, "CSM");
        choose(&mut app, "On the pad");
        assert_eq!(state(&app).script.roles[2].name, "CSM");
        type_keys(&mut app, "x");
        assert_eq!(state(&app).script, script);

        let mut s = script.clone();
        s.roles.insert(0, Role { name: "Spare".into(), ..script.roles[0].clone() });
        let up = |r: RoleId| RoleId(r.0 + 1);
        s.roles[2].start = RoleStart::CarriedBy(RoleId(1));
        s.contracts[0].start = SlotStart::Aboard(up(s.contracts[0].packed_on().unwrap()));
        for step in &mut s.steps {
            match step {
                Step::Fly { who, .. } | Step::Abandon { who } => *who = up(*who),
                Step::Release { carrier, who } => (*carrier, *who) = (up(*carrier), up(*who)),
                _ => {}
            }
        }
        s.remove_role(RoleId(0)).unwrap();
        assert_eq!(s, script);
    }

    /// A role changes design or start in place, and is never put aboard
    /// something it carries.
    #[test]
    fn a_role_can_be_changed() {
        let (mut game, script) = apollo();
        game.player_company.mission_scripts.push(script);
        let mut app = app(game);
        type_keys(&mut app, "⏎←s");
        let EditorSub::Pick { rows, .. } = &state(&app).sub else { panic!() };
        assert_eq!(rows.len(), 2, "on the pad or in space: both others ride on it: {rows:?}");
        type_keys(&mut app, "⎋↓↓⏎");
        choose(&mut app, "CSM");
        assert_eq!(state(&app).script.roles[2].project, RocketProjectId(2));
        assert_eq!(state(&app).script.roles[2].name, "LEM", "the role keeps its name");
        type_keys(&mut app, "r⌫⌫⌫CSM⏎");
        assert_eq!(app.status_message.as_deref(), Some("There is already a role called CSM"));
    }

    /// A parked role is planned with a spacecraft that is there, or a
    /// fresh one anywhere; the script says neither.
    #[test]
    fn a_parked_role_has_a_planning_assumption() {
        let (mut game, script, tug) = tug_again();
        game.player_company.mission_scripts.push(script.clone());
        let mut app = app(game);
        type_keys(&mut app, "⏎←");
        assert_eq!(state(&app).planning[0], Planning::Spacecraft(tug));
        assert!(state(&app).dry_run(&app.game).unwrap().closes());
        type_keys(&mut app, "p");
        choose(&mut app, "A fresh one at Lunar Orbit");
        assert!(!state(&app).dry_run(&app.game).unwrap().closes(), "the ship goes to LEO, and the tug is not there");
        assert!(render(&app, 120, 40).contains("Lunar Orbit"));
        type_keys(&mut app, "⎋");
        assert_eq!(app.game.player_company.mission_scripts, vec![script]);
        // Nobody out there: planned fresh in LEO.
        app.game.spacecraft.clear();
        type_keys(&mut app, "⏎");
        assert_eq!(state(&app).planning[0], Planning::FreshAt(LocationId::of("leo")));
        assert!(state(&app).dry_run(&app.game).unwrap().closes());
    }

    #[test]
    fn an_empty_new_script_is_dropped_and_names_are_kept_apart() {
        let (mut game, script) = apollo();
        game.player_company.mission_scripts.push(script);
        let mut app = app(game);
        type_keys(&mut app, "n→a");
        assert!(app.status_message.as_deref().is_some_and(|m| m.starts_with("Add a role first")));
        type_keys(&mut app, "n⌫⌫⌫⌫⌫⌫⌫⌫⌫Lunar landing⏎");
        assert!(matches!(state(&app).sub, EditorSub::Text { .. }), "taken");
        type_keys(&mut app, "⎋⎋");
        assert_eq!(app.game.player_company.mission_scripts.len(), 1);
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    /// The cargo half of a sample return written at the keyboard: a
    /// slot from a place, a `Load` offered only there, a `Transfer` only
    /// once docked.
    #[test]
    fn a_sample_is_collected_at_the_keyboard() {
        let (mut game, mut wanted) = sample_return();
        let whole = wanted.clone();
        wanted.contracts.clear();
        wanted.steps.truncate(6);
        game.player_company.mission_scripts.push(wanted);
        let mut app = app(game);
        type_keys(&mut app, "⏎←c");
        choose(&mut app, "Collected at Bennu Surface");
        choose(&mut app, "As Bennu sample");
        assert_eq!(state(&app).script.contracts[0].planning_kg, 60.0);
        assert_eq!(state(&app).script.contracts[0].name, "Sample");
        type_keys(&mut app, "→al");
        assert!(app.status_message.as_deref().is_some_and(|m| m.starts_with("No vehicle is where")), "nobody is down there yet");
        type_keys(&mut app, "↓↓↓↓↓al");
        choose(&mut app, "Sample aboard Lander");
        type_keys(&mut app, "at");
        assert!(app.status_message.as_deref().is_some_and(|m| m.starts_with("No cargo is on")));
        type_keys(&mut app, "al");
        assert!(app.status_message.is_some(), "once per slot");
        type_keys(&mut app, "af");
        choose(&mut app, "Lander");
        choose(&mut app, "Bennu Orbit");
        type_keys(&mut app, "ad");
        choose(&mut app, "Lander onto Tug");
        type_keys(&mut app, "at");
        choose(&mut app, "Sample to Tug");
        assert_eq!(state(&app).script.steps, whole.steps[..10]);
        assert!(state(&app).dry_run(&app.game).unwrap().closes());
        for (w, h) in [(80, 24), (120, 40)] {
            let screen = render(&app, w, h);
            for text in ["asteroid regolith", "Transfer Sample to Tug"] {
                assert!(screen.contains(text), "{text} missing at {w}:\n{screen}");
            }
        }
    }
}
