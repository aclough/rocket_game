//! Flying a mission script (28_NONLINEAR_STAGING.md §7.3): a
//! `MissionRun` issues each step of its script as one of the
//! operations the player has by hand — launch, fly, undock, dock —
//! waits for it to finish, and moves on. When a step cannot be done
//! the run stops and everything that survives is the player's.

use super::*;
use crate::cargo::LoadFor;
use super::market_ops::CostBasis;
use crate::contract::ContractId;
use crate::flight::{contracts_aboard, Payload};
use crate::launch::LaunchOutcome;
use crate::mission::{
    Bound, ContractSlotId, MissionRun, MissionRunId, MissionScript, RoleId, RoleRun, RoleStart, RoleVehicle, RunState,
    SlotCargo, SlotRun, Step,
};
use crate::rocket::RocketId;

/// Where a vehicle that is off the ground is today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Located {
    /// `active_flights[i]`
    Flight(usize),
    /// `spacecraft[i]`
    Spacecraft(usize),
    /// A payload of some flight or spacecraft, at any depth.
    Aboard,
    /// Nowhere: destroyed, stranded, or gone dark.
    Missing,
}

/// Whether `payloads` hold the vehicle, at any depth.
fn aboard_any(payloads: &[Payload], id: RocketId) -> bool {
    payloads.iter().any(|p| match p {
        Payload::Spacecraft { rocket, nested_payloads, .. } => rocket.id == id || aboard_any(nested_payloads, id),
        _ => false,
    })
}

/// What a step came to today.
enum Progress {
    /// Done: on to the next step.
    Next,
    /// Under way, or held up for a reason that passes; look again
    /// tomorrow.
    Wait,
}

/// What a mission that can be launched would fly with.
pub struct MissionCheck {
    pub dry: crate::mission::DryRun,
    /// Per role: the unit off the shelf, or the spacecraft's vehicle.
    picks: Vec<Result<crate::manufacturing::InventoryItemId, RocketId>>,
    slots: Vec<SlotRun>,
}

impl GameState {
    fn locate_vehicle(&self, id: RocketId) -> Located {
        if let Some(i) = self.active_flights.iter().position(|f| f.rocket.id == id) {
            return Located::Flight(i);
        }
        if let Some(i) = self.spacecraft.iter().position(|s| s.rocket.id == id) {
            return Located::Spacecraft(i);
        }
        let carried = self.active_flights.iter().any(|f| aboard_any(&f.payloads, id))
            || self.spacecraft.iter().any(|s| aboard_any(&s.payloads, id));
        if carried { Located::Aboard } else { Located::Missing }
    }

    /// The slot of a running mission that `contract` fills.
    pub(super) fn mission_slot(&self, contract: ContractId) -> Option<&SlotRun> {
        self.mission_runs.iter().filter(|r| r.is_running())
            .flat_map(|r| &r.contracts).find(|s| s.contract == Some(contract))
    }

    pub(super) fn mission_slot_mut(&mut self, contract: ContractId) -> Option<&mut SlotRun> {
        self.mission_runs.iter_mut().filter(|r| r.is_running())
            .flat_map(|r| &mut r.contracts).find(|s| s.contract == Some(contract))
    }

    /// Contracts whose cargo is already on its way — aboard a flight or
    /// a spacecraft, at any depth — or promised to a running mission.
    /// They need no rocket from the shelf and cannot be flown again.
    pub fn contracts_spoken_for(&self) -> std::collections::HashSet<ContractId> {
        self.active_flights.iter().map(|f| &f.payloads)
            .chain(self.spacecraft.iter().map(|s| &s.payloads))
            .flat_map(|p| contracts_aboard(p))
            .chain(self.mission_runs.iter().filter(|r| r.is_running())
                .flat_map(|r| &r.contracts).filter_map(|s| s.contract))
            .collect()
    }

    fn rocket_design(&self, project: RocketProjectId) -> Option<&RocketDesign> {
        self.player_company.rocket_projects.iter().find(|rp| rp.project_id == project).map(|rp| &rp.design)
    }

    /// The vehicles `script` would fly with today, for its dry run: a
    /// fresh unit of each role's design, and for a parked role the
    /// spacecraft `parked` names. `None` where a role has no design or
    /// no spacecraft chosen.
    pub fn mission_vehicles(&self, script: &MissionScript, parked: &[(RoleId, SpacecraftId)]) -> Vec<Option<RoleVehicle>> {
        script.roles.iter().enumerate().map(|(i, role)| match role.start {
            RoleStart::Parked => {
                let (_, id) = parked.iter().find(|(r, _)| *r == RoleId(i))?;
                let sc = self.spacecraft.iter().find(|s| s.id == *id)?;
                Some(RoleVehicle { design: sc.design.clone(), rocket: sc.rocket.clone(), parked_at: Some(sc.location) })
            }
            RoleStart::OnPad | RoleStart::CarriedBy(_) => self.rocket_design(role.project).map(RoleVehicle::fresh),
        }).collect()
    }

    /// Rename a rocket design with every unit that has not launched,
    /// those a mission is keeping for later included.
    pub fn rename_rocket(&mut self, id: RocketProjectId, name: &str) -> Result<(), String> {
        self.player_company.rename_rocket(id, name)?;
        for role in self.mission_runs.iter_mut().flat_map(|r| &mut r.roles) {
            if let Bound::Held(unit) = &mut role.bound {
                if unit.rocket_project_id == id {
                    unit.rocket_name = name.into();
                }
            }
        }
        Ok(())
    }

    /// The running mission a vehicle belongs to.
    pub fn vehicle_on_mission(&self, id: RocketId) -> Option<&MissionRun> {
        self.mission_runs.iter().filter(|r| r.is_running())
            .find(|r| r.roles.iter().any(|role| matches!(role.bound, Bound::Vehicle(v) if v == id)))
    }

    /// Spacecraft that could play a parked role of design `project`:
    /// parked, carrying nothing, and on no mission.
    pub fn spacecraft_free_for(&self, project: RocketProjectId) -> Vec<SpacecraftId> {
        self.spacecraft.iter()
            .filter(|s| s.rocket_project_id == project && s.payloads.is_empty() && self.vehicle_on_mission(s.rocket.id).is_none())
            .map(|s| s.id).collect()
    }

    /// Contracts a mission's slot could take: on the books, wanting
    /// what the slot carries, one way, and not spoken for.
    pub fn contracts_free_for_slot(&self, slot: &crate::mission::ContractSlot) -> Vec<ContractId> {
        let spoken_for = self.contracts_spoken_for();
        self.player_company.active_contracts.iter()
            .filter(|c| c.itinerary.is_none() && c.collect == slot.collected() && !spoken_for.contains(&c.id))
            .map(|c| c.id).collect()
    }

    /// The dry run of a script nobody has launched: fresh units, slots
    /// at their planning mass, and for each parked role the first
    /// spacecraft free to play it. `Err` names a role with none.
    pub fn planning_dry_run(&self, script: &MissionScript) -> Result<crate::mission::DryRun, RoleId> {
        self.planning_dry_run_with(script, &script.planned_cargo())
    }

    fn planning_dry_run_with(&self, script: &MissionScript, cargo: &[Option<SlotCargo>]) -> Result<crate::mission::DryRun, RoleId> {
        let mut parked: Vec<(RoleId, SpacecraftId)> = Vec::new();
        for (i, role) in script.roles.iter().enumerate().filter(|(_, r)| r.start == RoleStart::Parked) {
            let free = self.spacecraft_free_for(role.project).into_iter()
                .find(|id| parked.iter().all(|(_, taken)| taken != id)).ok_or(RoleId(i))?;
            parked.push((RoleId(i), free));
        }
        let pad = crate::location::LocationId::of("earth_surface");
        Ok(crate::mission::planning_run(script, &self.mission_vehicles(script, &parked), cargo, pad, &self.balance))
    }

    /// The cheapest saved script that fetches `payload_kg` of what
    /// `mission` wants collected and hands it over where it is wanted, on
    /// designs that are finished and not retired, and what flying it
    /// uses up (28_2_DOCKING_AND_CARGO.md §3.3).
    pub fn script_for_mission(&self, mission: &crate::contract::Mission, payload_kg: f64) -> Option<(&MissionScript, f64, CostBasis)> {
        let wanted = mission.collect?;
        let destination = Some(crate::location::LocationId::of(&mission.destination));
        self.player_company.mission_scripts.iter().filter_map(|script| {
            let slot = script.contracts.iter().position(|s| s.collected() == Some(wanted))?;
            let flyable = script.roles.iter().all(|r| self.player_company.rocket_projects.iter()
                .any(|rp| rp.project_id == r.project && rp.is_flyable()));
            if !script.delivers(ContractSlotId(slot)) || !flyable || !script.validate().is_empty() {
                return None;
            }
            // The other slots flown with no contract.
            let cargo: Vec<Option<SlotCargo>> = script.contracts.iter().enumerate().map(|(i, s)| {
                if i == slot {
                    Some(SlotCargo { kg: payload_kg, destination })
                } else {
                    s.collected().map(|_| SlotCargo { kg: s.planning_kg, destination: None })
                }
            }).collect();
            if !self.planning_dry_run_with(script, &cargo).ok()?.closes() {
                return None;
            }
            let (cost, basis) = self.script_cost(script);
            Some((script, cost, basis))
        }).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// One of each unit the script takes off the shelf. An estimate if
    /// any of them has not been built yet.
    fn script_cost(&self, script: &MissionScript) -> (f64, CostBasis) {
        let mut total = 0.0;
        let mut all = CostBasis::BuildHistory;
        for (project, units) in script.units_needed() {
            let Some(rp) = self.player_company.rocket_projects.iter().find(|rp| rp.project_id == project) else { continue };
            let (cost, basis) = self.unit_cost(rp);
            total += cost * units as f64;
            if basis == CostBasis::MaterialEstimate {
                all = basis;
            }
        }
        (total, all)
    }

    /// Whether every unit the script takes off the shelf is on it.
    pub fn script_in_stock(&self, script: &MissionScript) -> bool {
        script.units_needed().iter().all(|(project, units)| {
            self.player_company.manufacturing.inventory.rockets.iter().filter(|r| r.rocket_project_id == *project).count() >= *units
        })
    }

    /// Where the vehicle playing `role` is, in words.
    pub fn mission_role_place(&self, run: &MissionRun, role: RoleId) -> String {
        let id = match &run.roles[role.0].bound {
            Bound::Held(unit) => return match unit.grounded_until.filter(|d| *d > self.date) {
                Some(until) => format!("on the ground, standing down until {until}"),
                None => "on the ground".into(),
            },
            Bound::Released => return "out of the mission".into(),
            Bound::Vehicle(id) => *id,
        };
        match self.locate_vehicle(id) {
            Located::Flight(i) => {
                let f = &self.active_flights[i];
                format!("in flight to {}, {} days", contract::destination_display_name(f.destination()), f.eta_days())
            }
            Located::Spacecraft(i) => format!("at {}", self.spacecraft[i].location.location().display_name),
            Located::Aboard => match run.roles[role.0].aboard.and_then(|on| run.script.role(on)) {
                Some(on) => format!("aboard {}", on.name),
                None => "aboard another vehicle".into(),
            },
            Located::Missing => "lost".into(),
        }
    }

    /// Whether `script` can be launched with the hardware at hand, the
    /// chosen spacecraft for each parked role and `contracts` in its
    /// slots (one not named flies empty), and what it would fly with;
    /// or why not. Changes nothing, so a dialog can ask as often as it
    /// likes.
    pub fn check_mission(
        &self, script: &MissionScript, parked: &[(RoleId, SpacecraftId)], contracts: &[(ContractSlotId, ContractId)],
    ) -> Result<MissionCheck, String> {
        if let Some(problem) = script.validate().into_iter().next() {
            return Err(problem);
        }
        // Who plays what.
        let mut units: Vec<crate::manufacturing::InventoryItemId> = Vec::new();
        let mut picks: Vec<Result<crate::manufacturing::InventoryItemId, RocketId>> = Vec::new();
        for (i, role) in script.roles.iter().enumerate() {
            match role.start {
                RoleStart::Parked => {
                    let sc = parked.iter().find(|(r, _)| *r == RoleId(i))
                        .and_then(|(_, id)| self.spacecraft.iter().find(|s| s.id == *id))
                        .ok_or_else(|| format!("no spacecraft chosen for {}", role.name))?;
                    if sc.rocket_project_id != role.project {
                        return Err(format!("{} is not the design {} calls for", sc.name, role.name));
                    }
                    if !sc.payloads.is_empty() {
                        return Err(format!("{} is carrying something already", sc.name));
                    }
                    let id = sc.rocket.id;
                    if self.vehicle_on_mission(id).is_some() || picks.contains(&Err(id)) {
                        return Err(format!("{} is already on a mission", sc.name));
                    }
                    picks.push(Err(id));
                }
                RoleStart::OnPad | RoleStart::CarriedBy(_) => {
                    let design = self.rocket_design(role.project)
                        .ok_or_else(|| format!("{} has no design", role.name))?;
                    let unit = self.player_company.manufacturing.inventory.rockets.iter()
                        .find(|r| r.rocket_project_id == role.project && !units.contains(&r.item_id))
                        .ok_or_else(|| format!("no {} in inventory for {}", design.name, role.name))?;
                    units.push(unit.item_id);
                    picks.push(Ok(unit.item_id));
                }
            }
        }
        // Whose cargo goes.
        let spoken_for = self.contracts_spoken_for();
        let mut slots: Vec<SlotRun> = Vec::new();
        let mut cargo: Vec<Option<SlotCargo>> = Vec::new();
        let mut deadlines = Vec::new();
        for (i, slot) in script.contracts.iter().enumerate() {
            let id = contracts.iter().find(|(s, _)| *s == ContractSlotId(i)).map(|(_, c)| *c);
            let contract = match id {
                None => None,
                Some(id) => Some(self.player_company.active_contracts.iter().find(|c| c.id == id)
                    .ok_or_else(|| format!("the contract for {} is not on the books", slot.name))?),
            };
            if let Some(c) = contract {
                match (slot.collected(), c.collect) {
                    (wanted, has) if wanted == has => {}
                    (_, Some(has)) => return Err(format!(
                        "{} wants {} from {}, which is not what {} collects",
                        c.name, has.kind.name(), has.from.location().display_name, slot.name,
                    )),
                    (_, None) => return Err(format!("{} is handed over on the ground, not collected", c.name)),
                }
                if spoken_for.contains(&c.id) || slots.iter().any(|s| s.contract == id) {
                    return Err(format!("{} is already on its way or on a mission", c.name));
                }
                if c.itinerary.is_some() {
                    return Err(format!("{} is a there-and-back contract, which a mission cannot fly yet", c.name));
                }
                let step = script.steps.iter().position(|s| *s == Step::Deliver { slot: ContractSlotId(i) })
                    .ok_or_else(|| format!("no step delivers {}", slot.name))?;
                deadlines.push((step, c.name.clone(), c.deadline));
            }
            cargo.push(match contract {
                Some(c) => Some(SlotCargo {
                    kg: c.payload_kg, destination: Some(crate::location::LocationId::of(&c.destination)),
                }),
                // Nobody's order: collected all the same, for the player.
                None => slot.collected().map(|_| SlotCargo { kg: slot.planning_kg, destination: None }),
            });
            slots.push(SlotRun { contract: id, aboard: slot.packed_on(), partial: None });
        }
        // Does it close, with these?
        let pad = crate::location::LocationId::of("earth_surface");
        let dry = crate::mission::dry_run(script, &self.mission_vehicles(script, parked), &cargo, pad, &self.balance);
        if let Some((step, problem)) = dry.first_problem() {
            return Err(format!("step {}: {}", step + 1, problem.describe(script)));
        }
        // In time? A flight that arrives the day it leaves is still
        // seen to arrive the day after.
        for (step, name, deadline) in deadlines {
            let days: u32 = script.steps[..step].iter().zip(&dry.steps)
                .map(|(s, r)| if matches!(s, Step::Fly { .. }) { r.days.max(1) } else { r.days })
                .sum();
            let there = self.date.add_days(days);
            if there > deadline {
                return Err(format!("step {}: {name} is due {deadline}, and gets there {there}", step + 1));
            }
        }

        Ok(MissionCheck { dry, picks, slots })
    }

    /// Launch `script`, if `check_mission` finds nothing against it:
    /// take a unit of each role's design out of inventory (and the
    /// chosen spacecraft for each parked role), and issue its first
    /// step. Nothing is taken when it is refused.
    pub fn start_mission(
        &mut self, script: &MissionScript, parked: &[(RoleId, SpacecraftId)], contracts: &[(ContractSlotId, ContractId)],
    ) -> Result<MissionRunId, String> {
        let MissionCheck { picks, slots, .. } = self.check_mission(script, parked, contracts)?;
        let roles = script.roles.iter().zip(picks).map(|(role, pick)| RoleRun {
            bound: match pick {
                Ok(item_id) => Bound::Held(Box::new(
                    self.player_company.manufacturing.inventory.take_rocket(item_id).expect("found above"),
                )),
                Err(id) => Bound::Vehicle(id),
            },
            aboard: match role.start {
                RoleStart::CarriedBy(carrier) => Some(carrier),
                RoleStart::OnPad | RoleStart::Parked => None,
            },
        }).collect();
        let id = self.next_mission_run_id.mint();
        self.mission_runs.push(MissionRun {
            id, script: script.clone(), cursor: 0, roles, contracts: slots, issued: false, wait_until: None,
            state: RunState::Running, started: self.date,
        });
        self.log(GameEvent::MissionStarted { mission: script.name.clone() });
        let mut events = Vec::new();
        self.advance_missions(&mut events);
        Ok(id)
    }

    /// The daily turn of every running mission: finish the step that
    /// was under way if it has finished, and issue steps until one has
    /// to be waited for.
    pub(super) fn advance_missions(&mut self, events: &mut Vec<GameEvent>) {
        for i in 0..self.mission_runs.len() {
            if !self.mission_runs[i].is_running() {
                continue;
            }
            // Out of the list while it is driven: its steps are the
            // game's own operations and need the whole state.
            let mut run = self.mission_runs.remove(i);
            self.drive_mission(&mut run, events);
            self.mission_runs.insert(i, run);
        }
    }

    fn drive_mission(&mut self, run: &mut MissionRun, events: &mut Vec<GameEvent>) {
        loop {
            // A role that is nowhere any more ends the mission, whatever
            // step it was wanted for.
            let lost = run.roles.iter().position(|r| matches!(r.bound, Bound::Vehicle(id) if self.locate_vehicle(id) == Located::Missing));
            if let Some(role) = lost {
                let reason = format!("{} was lost", run.script.roles[role].name);
                return self.stop_mission(run, reason, events);
            }
            let Some(step) = run.script.steps.get(run.cursor).copied() else {
                run.state = RunState::Done;
                self.release_held(run);
                self.settle_in_place(run, events);
                return self.emit(events, GameEvent::MissionCompleted { mission: run.script.name.clone() });
            };
            match self.do_step(run, step, events) {
                Ok(Progress::Next) => {
                    run.cursor += 1;
                    run.issued = false;
                    run.wait_until = None;
                }
                Ok(Progress::Wait) => return,
                Err(reason) => return self.stop_mission(run, reason, events),
            }
        }
    }

    /// Stop the run where it is and hand everything back: units still
    /// on the ground return to inventory, vehicles stay where they are
    /// in the fleet. The game pauses on it.
    fn stop_mission(&mut self, run: &mut MissionRun, reason: String, events: &mut Vec<GameEvent>) {
        self.release_held(run);
        self.settle_in_place(run, events);
        run.state = RunState::Stopped { step: run.cursor, reason: reason.clone() };
        self.emit(events, GameEvent::MissionStopped { mission: run.script.name.clone(), step: run.cursor + 1, reason });
        self.speed = GameSpeed::Paused;
    }

    /// Cargo that is where its customer wants it when the run ends,
    /// though no `Deliver` was reached, is handed over: from here on it
    /// is settled on arrival, and it has arrived.
    fn settle_in_place(&mut self, run: &MissionRun, events: &mut Vec<GameEvent>) {
        for slot in &run.contracts {
            let Some(id) = slot.contract else { continue };
            let Some(wanted) = self.player_company.active_contracts.iter().find(|c| c.id == id)
                .map(|c| crate::location::LocationId::of(&c.destination)) else { continue };
            let there = self.spacecraft.iter().position(|s| s.location == wanted && contracts_aboard(&s.payloads).contains(&id));
            if let Some(i) = there {
                self.deliver_from_spacecraft(i, id, slot.partial.is_some(), events);
            }
        }
    }

    /// Units the run still holds on the ground go back on the shelf.
    fn release_held(&mut self, run: &mut MissionRun) {
        for role in &mut run.roles {
            if matches!(role.bound, Bound::Held(_)) {
                if let Bound::Held(unit) = std::mem::replace(&mut role.bound, Bound::Released) {
                    self.player_company.manufacturing.inventory.rockets.push(*unit);
                }
            }
        }
    }

    /// The parked spacecraft playing `role`, by its place in the fleet.
    fn parked_role(&self, run: &MissionRun, role: RoleId) -> Result<usize, String> {
        let name = &run.script.roles[role.0].name;
        match run.roles[role.0].bound {
            Bound::Vehicle(id) => match self.locate_vehicle(id) {
                Located::Spacecraft(i) => Ok(i),
                Located::Flight(_) => Err(format!("{name} is in flight")),
                Located::Aboard => Err(format!("{name} is aboard another vehicle")),
                Located::Missing => Err(format!("{name} was lost")),
            },
            Bound::Held(_) => Err(format!("{name} has not launched")),
            Bound::Released => Err(format!("{name} is out of the mission")),
        }
    }

    fn do_step(&mut self, run: &mut MissionRun, step: Step, events: &mut Vec<GameEvent>) -> Result<Progress, String> {
        match step {
            Step::Fly { who, to } => self.do_fly(run, who, to, events),
            Step::Release { carrier, who } => {
                let ci = self.parked_role(run, carrier)?;
                let Bound::Vehicle(id) = run.roles[who.0].bound else {
                    return Err(format!("{} is not aboard {}", run.script.roles[who.0].name, run.script.roles[carrier.0].name));
                };
                let pi = self.spacecraft[ci].payloads.iter()
                    .position(|p| matches!(p, Payload::Spacecraft { rocket, .. } if rocket.id == id))
                    .ok_or_else(|| format!("{} is not aboard {}", run.script.roles[who.0].name, run.script.roles[carrier.0].name))?;
                self.undock_payload(ci, pi);
                run.roles[who.0].aboard = None;
                Ok(Progress::Next)
            }
            Step::Dock { who, onto } => {
                let (small, large) = (self.parked_role(run, who)?, self.parked_role(run, onto)?);
                self.dock_spacecraft(small, large)?;
                run.roles[who.0].aboard = Some(onto);
                Ok(Progress::Next)
            }
            Step::Wait { days } => {
                let until = *run.wait_until.get_or_insert(self.date.add_days(days));
                Ok(if self.date >= until { Progress::Next } else { Progress::Wait })
            }
            Step::Abandon { who } => {
                self.parked_role(run, who)?;
                // What is aboard it goes with it.
                let mut going = vec![who];
                while let Some(role) = going.pop() {
                    run.roles[role.0].bound = Bound::Released;
                    going.extend((0..run.roles.len()).map(RoleId).filter(|r| run.roles[r.0].aboard == Some(role)
                        && !matches!(run.roles[r.0].bound, Bound::Released)));
                }
                Ok(Progress::Next)
            }
            Step::Deliver { slot } => self.do_deliver(run, slot, events),
            Step::Load { slot, who } => {
                let Some(collect) = run.script.contracts[slot.0].collected() else { return Ok(Progress::Next) };
                let sc = self.parked_role(run, who)?;
                let load = match run.contracts[slot.0].contract {
                    Some(id) => LoadFor::Contract(id),
                    None => LoadFor::Own { kg: run.script.contracts[slot.0].planning_kg },
                };
                self.load_cargo(sc, collect.kind, load)?;
                run.contracts[slot.0].aboard = Some(who);
                Ok(Progress::Next)
            }
            Step::Transfer { slot, to } => self.do_transfer(run, slot, to),
        }
    }

    /// Where the slot's cargo is among the payloads of what carries it.
    /// The player's own has no tag to go by, but one lot of the same is
    /// as good as another.
    fn slot_item(run: &MissionRun, slot: ContractSlotId, payloads: &[Payload]) -> Result<usize, String> {
        let written = &run.script.contracts[slot.0];
        payloads.iter().position(|p| match (run.contracts[slot.0].contract, written.collected()) {
            (Some(id), _) => p.contract() == Some(id),
            (None, Some(c)) => matches!(p, Payload::Cargo { kind, mass_kg, origin, contract: None }
                if *kind == c.kind && *origin == c.from && *mass_kg == written.planning_kg),
            (None, None) => false,
        }).ok_or_else(|| format!("{} was lost", written.name))
    }

    fn do_transfer(&mut self, run: &mut MissionRun, slot: ContractSlotId, to: RoleId) -> Result<Progress, String> {
        let written = &run.script.contracts[slot.0];
        if run.contracts[slot.0].contract.is_none() && written.collected().is_none() {
            return Ok(Progress::Next); // flown empty
        }
        let name = |r: RoleId| run.script.roles[r.0].name.as_str();
        let from = run.contracts[slot.0].aboard.ok_or_else(|| format!("{} has not been loaded", written.name))?;
        let (carrier, docked, down) = if run.roles[from.0].aboard == Some(to) {
            (to, from, false)
        } else if run.roles[to.0].aboard == Some(from) {
            (from, to, true)
        } else {
            return Err(format!("{} is not docked with {}", name(from), name(to)));
        };
        let sc = self.parked_role(run, carrier)?;
        let hold = &self.spacecraft[sc].payloads;
        let docked_at = hold.iter()
            .position(|p| matches!((p, &run.roles[docked.0].bound), (Payload::Spacecraft { rocket, .. }, Bound::Vehicle(id)) if rocket.id == *id))
            .ok_or_else(|| format!("{} is not docked with {}", name(docked), name(carrier)))?;
        let source = match &hold[docked_at] {
            Payload::Spacecraft { nested_payloads, .. } if !down => nested_payloads,
            _ => hold,
        };
        let item = Self::slot_item(run, slot, source)?;
        self.transfer_cargo(sc, docked_at, down, item)?;
        run.contracts[slot.0].aboard = Some(to);
        Ok(Progress::Next)
    }

    fn do_deliver(&mut self, run: &MissionRun, slot: ContractSlotId, events: &mut Vec<GameEvent>) -> Result<Progress, String> {
        let SlotRun { contract, aboard, partial } = &run.contracts[slot.0];
        if contract.is_none() && run.script.contracts[slot.0].collected().is_none() {
            return Ok(Progress::Next); // flown empty
        }
        let name = run.script.slot_name(slot);
        let carrier = self.parked_role(run, aboard.ok_or_else(|| format!("{name} has not been loaded"))?)?;
        let item = Self::slot_item(run, slot, &self.spacecraft[carrier].payloads);
        let Some(id) = contract else {
            // Nobody asked for it, and on Earth it went on landing.
            if self.spacecraft[carrier].location.name() != "earth_surface" {
                self.put_off_cargo(carrier, None, item?)?;
            }
            return Ok(Progress::Next);
        };
        item?;
        // A contract that expired on the way has no customer left to
        // want it anywhere: the cargo is put off and nothing is paid.
        let wanted = self.player_company.active_contracts.iter().find(|c| c.id == *id)
            .map(|c| crate::location::LocationId::of(&c.destination));
        let at = self.spacecraft[carrier].location;
        if wanted.is_some_and(|w| w != at) {
            return Err(format!("{name} is not wanted at {}", at.location().display_name));
        }
        self.deliver_from_spacecraft(carrier, *id, partial.is_some(), events);
        Ok(Progress::Next)
    }

    fn do_fly(&mut self, run: &mut MissionRun, who: RoleId, to: crate::location::LocationId, events: &mut Vec<GameEvent>) -> Result<Progress, String> {
        let name = run.script.roles[who.0].name.clone();
        if let Bound::Held(unit) = &run.roles[who.0].bound {
            return self.launch_role(run, who, to, (**unit).clone(), events);
        }
        let Bound::Vehicle(id) = run.roles[who.0].bound else {
            return Err(format!("{name} is out of the mission"));
        };
        match self.locate_vehicle(id) {
            Located::Flight(_) => Ok(Progress::Wait),
            Located::Spacecraft(i) if run.issued => {
                let at = self.spacecraft[i].location;
                if at == to { Ok(Progress::Next) } else {
                    Err(format!("{name} stopped at {}", at.location().display_name))
                }
            }
            Located::Spacecraft(i) => {
                self.fly_spacecraft(i, to.name());
                if !matches!(self.locate_vehicle(id), Located::Flight(_)) {
                    return Err(format!("{name} cannot reach {}", to.location().display_name));
                }
                run.issued = true;
                Ok(Progress::Wait)
            }
            Located::Aboard => Err(format!("{name} is aboard another vehicle")),
            Located::Missing => Err(format!("{name} was lost")),
        }
    }

    /// Pack the contract cargo of `carrier`, and every role still on the
    /// ground that is aboard it with what is aboard those, as
    /// spacecraft payloads that stay aboard until the script lets them
    /// go. The ids minted for them are reported in `packed`; nothing is
    /// bound until the launch has gone.
    fn pack_carried(&mut self, run: &MissionRun, carrier: RoleId, packed: &mut Vec<(RoleId, RocketId)>) -> Result<Vec<Payload>, String> {
        let mut payloads = Vec::new();
        for (slot, filled) in run.script.contracts.iter().zip(&run.contracts) {
            let Some(id) = filled.contract.filter(|_| slot.packed_on() == Some(carrier)) else { continue };
            let contract = self.player_company.active_contracts.iter().find(|c| c.id == id)
                .ok_or_else(|| format!("the contract for {} has expired", slot.name))?;
            payloads.push(Payload::ContractDelivery { contract_id: id, payload_kg: contract.payload_kg });
        }
        for i in 0..run.roles.len() {
            let Bound::Held(unit) = &run.roles[i].bound else { continue };
            if run.roles[i].aboard != Some(carrier) {
                continue;
            }
            let design = self.rocket_design(unit.rocket_project_id).cloned()
                .ok_or_else(|| format!("{} has no design", run.script.roles[i].name))?;
            let nested_payloads = self.pack_carried(run, RoleId(i), packed)?;
            let nested_kg: f64 = nested_payloads.iter().map(|p| p.mass_kg()).sum();
            let rocket_id = self.next_rocket_id.mint();
            packed.push((RoleId(i), rocket_id));
            payloads.push(Payload::Spacecraft {
                deploy_at: None,
                rocket: unit.instantiate(&design, rocket_id, nested_kg),
                design,
                nested_payloads,
                rocket_project_id: unit.rocket_project_id,
                name: unit.rocket_name.clone(),
                rocket_flaws: unit.rocket_flaws.clone(),
                stage_engine_flaws: unit.stage_engine_flaws.clone(),
            });
        }
        Ok(payloads)
    }

    /// A role's first flight: its launch, with everything that starts
    /// aboard it. A pad abort or a blocked pad is waited out; a vehicle
    /// lost on the way up ends the mission.
    fn launch_role(
        &mut self, run: &mut MissionRun, who: RoleId, to: crate::location::LocationId,
        unit: crate::manufacturing::InventoryRocket, events: &mut Vec<GameEvent>,
    ) -> Result<Progress, String> {
        let name = run.script.roles[who.0].name.clone();
        if unit.grounded_until.is_some_and(|until| until > self.date) {
            return Ok(Progress::Wait);
        }
        let item_id = unit.item_id;
        let mut packed = Vec::new();
        let payloads = self.pack_carried(run, who, &mut packed)?;
        // The pad takes the unit from the shelf, so it goes back there
        // for the moment of the launch.
        self.player_company.manufacturing.inventory.rockets.push(unit);
        let speed = self.speed;
        let launched = self.launch_mission(item_id, &crate::contract::Mission::to(to.name()), payloads, true);
        // Every launch stops the clock; a script's only if there is
        // something to look at (30_ANIMATIONS.md §8.4).
        if matches!(launched, Some((_, None))) && self.scenes.last().is_some_and(|s| !s.trouble()) {
            self.speed = speed;
        }
        let retake = |game: &mut GameState, run: &mut MissionRun| {
            if let Some(unit) = game.player_company.manufacturing.inventory.take_rocket(item_id) {
                run.roles[who.0].bound = Bound::Held(Box::new(unit));
            }
        };
        match launched {
            // Something stands in the way today (no recovery ship free).
            None => {
                retake(self, run);
                Ok(Progress::Wait)
            }
            Some((launch_events, Some(record))) => {
                events.extend(launch_events);
                match record.outcome {
                    // Back on the shelf, grounded: held again, and the
                    // roles aboard it never left.
                    LaunchOutcome::Scrubbed { .. } => {
                        retake(self, run);
                        Ok(Progress::Wait)
                    }
                    _ => {
                        // Everything aboard went with it.
                        run.roles[who.0].bound = Bound::Released;
                        for (role, _) in packed {
                            run.roles[role.0].bound = Bound::Released;
                        }
                        Err(format!("{name} was lost at launch"))
                    }
                }
            }
            Some((launch_events, None)) => {
                events.extend(launch_events);
                let flight = self.active_flights.last().expect("a launch that left is a flight");
                run.roles[who.0].bound = Bound::Vehicle(flight.rocket.id);
                for (role, id) in packed {
                    run.roles[role.0].bound = Bound::Vehicle(id);
                }
                run.issued = true;
                Ok(Progress::Wait)
            }
        }
    }
}
