//! Mission scripts (28_NONLINEAR_STAGING.md §7): a mission of several
//! vehicles that split and rejoin, written down before launch as a
//! list of steps over *roles*, and the dry run that checks it.
//!
//! The hierarchy is fixed: a vehicle aboard another is cargo, and only
//! a vehicle that is aboard nothing flies. The steps run in order, one
//! at a time; whatever the current step does not name waits where it
//! is.
//!
//! Named `MissionScript` because `path_planning::MissionPlan` is the
//! planner's verdict on a single route.

use serde::{Deserialize, Serialize};

use crate::balance_config::BalanceConfig;
use crate::cargo::Collect;
use crate::edl::{EntryVerdict, LandingVerdict};
use crate::location::{LocationId, DELTA_V_MAP};
use crate::rocket::{Rocket, RocketDesign};
use crate::rocket_project::RocketProjectId;

/// A role in a script, by its place in `MissionScript::roles`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoleId(pub usize);

/// Where a role is when the script begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoleStart {
    /// A unit from inventory, on the ground; its first `Fly` is its
    /// launch.
    OnPad,
    /// Packed aboard another role before that role flies.
    CarriedBy(RoleId),
    /// A spacecraft already out there, picked when the script is
    /// launched.
    Parked,
}

/// A part in the mission and the design that plays it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub name: String,
    pub project: RocketProjectId,
    pub start: RoleStart,
}

/// A contract slot in a script, by its place in
/// `MissionScript::contracts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContractSlotId(pub usize);

/// How the cargo of a slot comes aboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotStart {
    /// Handed over on the ground and packed on this role.
    Aboard(RoleId),
    /// Collected out there by a `Load` (28_2_DOCKING_AND_CARGO.md §3.2).
    Collected(Collect),
}

/// Room in a script for a customer's cargo (28_1_MISSIONS_TAB.md §5).
/// A script is flown again and a contract is not, so which contract
/// fills the slot is picked when the script is launched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContractSlot {
    pub name: String,
    pub start: SlotStart,
    /// The mass the dry run assumes while no contract is picked, kg —
    /// and what is loaded of a collected cargo flown with none.
    pub planning_kg: f64,
}

impl ContractSlot {
    /// The role it is packed on, if it is cargo from the ground.
    pub fn packed_on(&self) -> Option<RoleId> {
        match self.start {
            SlotStart::Aboard(role) => Some(role),
            SlotStart::Collected(_) => None,
        }
    }

    pub fn collected(&self) -> Option<Collect> {
        match self.start {
            SlotStart::Aboard(_) => None,
            SlotStart::Collected(c) => Some(c),
        }
    }
}

/// One thing the mission does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Step {
    /// `who` flies itself, and everything aboard it, to `to`. From the
    /// pad this is its launch; onto a surface, its landing.
    Fly { who: RoleId, to: LocationId },
    /// `carrier` lets go of `who`, which is then a vehicle of its own
    /// at the same place.
    Release { carrier: RoleId, who: RoleId },
    /// `who` goes aboard `onto`, at the same place.
    Dock { who: RoleId, onto: RoleId },
    /// Everything waits.
    Wait { days: u32 },
    /// `who` is left where it is, with whatever is aboard it, and takes
    /// no further part.
    Abandon { who: RoleId },
    /// The slot's cargo is handed over where the role carrying it is,
    /// which must be where its contract wants it. Nothing happens for a
    /// slot flown empty.
    Deliver { slot: ContractSlotId },
    /// `who` takes a collected slot's cargo aboard, where it is found:
    /// once per slot, at once and for nothing.
    Load { slot: ContractSlotId, who: RoleId },
    /// The slot's cargo moves to `to`, docked with whatever has it.
    Transfer { slot: ContractSlotId, to: RoleId },
}

impl Step {
    /// Whether the step is about `role`.
    fn names(&self, role: RoleId) -> bool {
        match *self {
            Step::Fly { who, .. } | Step::Abandon { who } | Step::Load { who, .. } | Step::Transfer { to: who, .. } => who == role,
            Step::Release { carrier: a, who: b } | Step::Dock { who: a, onto: b } => a == role || b == role,
            Step::Wait { .. } | Step::Deliver { .. } => false,
        }
    }

    /// The slot whose cargo the step handles.
    fn slot(&self) -> Option<ContractSlotId> {
        match *self {
            Step::Deliver { slot } | Step::Load { slot, .. } | Step::Transfer { slot, .. } => Some(slot),
            _ => None,
        }
    }

    fn slot_mut(&mut self) -> Option<&mut ContractSlotId> {
        match self {
            Step::Deliver { slot } | Step::Load { slot, .. } | Step::Transfer { slot, .. } => Some(slot),
            _ => None,
        }
    }
}

/// A mission written down: a template over designs, not units, so the
/// same script flies again with fresh hardware.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MissionScript {
    pub name: String,
    pub roles: Vec<Role>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub contracts: Vec<ContractSlot>,
}

impl MissionScript {
    pub fn role(&self, id: RoleId) -> Option<&Role> {
        self.roles.get(id.0)
    }

    fn role_name(&self, id: RoleId) -> &str {
        self.role(id).map_or("?", |r| r.name.as_str())
    }

    pub(crate) fn slot_name(&self, id: ContractSlotId) -> &str {
        self.contracts.get(id.0).map_or("?", |s| s.name.as_str())
    }

    /// Units the script takes off the shelf, per design, in the order
    /// its roles name them.
    pub fn units_needed(&self) -> Vec<(RocketProjectId, usize)> {
        let mut needs: Vec<(RocketProjectId, usize)> = Vec::new();
        for role in self.roles.iter().filter(|r| r.start != RoleStart::Parked) {
            match needs.iter_mut().find(|(p, _)| *p == role.project) {
                Some((_, n)) => *n += 1,
                None => needs.push((role.project, 1)),
            }
        }
        needs
    }

    /// Whether some step hands the slot's cargo over, without which it
    /// can take no contract.
    pub fn delivers(&self, slot: ContractSlotId) -> bool {
        self.steps.contains(&Step::Deliver { slot })
    }

    /// Slots no step delivers. Not a fault in the script: the cargo may
    /// be the player's own.
    pub fn undelivered(&self) -> impl Iterator<Item = &ContractSlot> {
        self.contracts.iter().enumerate().filter(|(i, _)| !self.delivers(ContractSlotId(*i))).map(|(_, s)| s)
    }

    /// The cargo the dry run assumes while the script is being written:
    /// each slot at its planning mass, bound for wherever the script
    /// delivers it.
    pub fn planned_cargo(&self) -> Vec<Option<SlotCargo>> {
        self.contracts.iter().map(|s| Some(SlotCargo { kg: s.planning_kg, destination: None })).collect()
    }

    /// What is wrong with the script as written, before any vehicle is
    /// considered: a step naming a role that does not exist, a role
    /// carried by itself or in a ring, a role nobody could tell apart.
    /// Empty when the script is well formed.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let n = self.roles.len();
        if n == 0 {
            problems.push("the mission has no roles".to_string());
        }
        for (i, role) in self.roles.iter().enumerate() {
            if role.name.trim().is_empty() {
                problems.push(format!("role {} has no name", i + 1));
            }
            if self.roles[..i].iter().any(|r| r.name == role.name) {
                problems.push(format!("two roles are named {}", role.name));
            }
            if let RoleStart::CarriedBy(carrier) = role.start {
                if carrier.0 >= n {
                    problems.push(format!("{} starts aboard a role that does not exist", role.name));
                } else if self.root_carrier(RoleId(i)).is_none() {
                    problems.push(format!("{} is carried in a ring", role.name));
                }
            }
        }
        for (i, slot) in self.contracts.iter().enumerate() {
            if slot.name.trim().is_empty() {
                problems.push(format!("contract slot {} has no name", i + 1));
            }
            if self.contracts[..i].iter().any(|s| s.name == slot.name) {
                problems.push(format!("two contract slots are named {}", slot.name));
            }
            if !(slot.planning_kg.is_finite() && slot.planning_kg >= 0.0) {
                problems.push(format!("{} has no sensible planning mass", slot.name));
            }
            match slot.start {
                SlotStart::Aboard(on) if on.0 >= n => {
                    problems.push(format!("{} is aboard a role that does not exist", slot.name));
                }
                SlotStart::Aboard(on) if self.root_carrier(on).is_some_and(|r| self.roles[r.0].start == RoleStart::Parked) => {
                    // Customers hand their cargo over on the ground.
                    problems.push(format!("{} is aboard {}, which does not start on the ground", slot.name, self.role_name(on)));
                }
                SlotStart::Collected(c) if !c.from.cargo_offered().contains(&c.kind) => {
                    problems.push(format!("there is no {} on {}", c.kind.name(), c.from.location().display_name));
                }
                _ => {}
            }
            let loads = self.steps.iter().filter(|s| matches!(s, Step::Load { slot, .. } if slot.0 == i)).count();
            if loads > 0 && slot.collected().is_none() {
                problems.push(format!("{} is aboard from the start and cannot be loaded", slot.name));
            } else if loads > 1 {
                problems.push(format!("{} is loaded twice", slot.name));
            }
        }
        for (i, step) in self.steps.iter().enumerate() {
            if step.slot().is_some_and(|s| s.0 >= self.contracts.len()) {
                problems.push(format!("step {} names a contract slot that does not exist", i + 1));
            }
            let named: &[RoleId] = match step {
                Step::Fly { who, .. } | Step::Abandon { who } | Step::Load { who, .. } | Step::Transfer { to: who, .. } => &[*who],
                Step::Release { carrier, who } => &[*carrier, *who],
                Step::Dock { who, onto } => &[*who, *onto],
                Step::Wait { .. } | Step::Deliver { .. } => &[],
            };
            if named.iter().any(|r| r.0 >= n) {
                problems.push(format!("step {} names a role that does not exist", i + 1));
            } else if named.len() == 2 && named[0] == named[1] {
                problems.push(format!("step {} names {} twice", i + 1, self.role_name(named[0])));
            }
        }
        problems
    }

    /// The role at the bottom of `id`'s starting stack — itself when it
    /// starts aboard nothing — or `None` when the carrying runs in a
    /// ring or off the list.
    fn root_carrier(&self, id: RoleId) -> Option<RoleId> {
        let mut at = id;
        for _ in 0..=self.roles.len() {
            match self.role(at)?.start {
                RoleStart::CarriedBy(carrier) => at = carrier,
                RoleStart::OnPad | RoleStart::Parked => return Some(at),
            }
        }
        None
    }

    /// Whether `role` could start this way without being carried in a
    /// ring.
    pub fn can_start(&self, role: RoleId, start: RoleStart) -> bool {
        let mut tried = self.clone();
        tried.roles[role.0].start = start;
        tried.root_carrier(role).is_some()
    }

    /// Whether `role` starts on the ground, itself or in what carries
    /// it: where a customer can put cargo on it.
    pub fn starts_on_ground(&self, role: RoleId) -> bool {
        self.root_carrier(role).is_some_and(|r| self.roles[r.0].start == RoleStart::OnPad)
    }

    /// Take a role out, if nothing in the script uses it; the roles
    /// after it move up, and what names them follows.
    pub fn remove_role(&mut self, id: RoleId) -> Result<(), String> {
        let name = self.role_name(id).to_string();
        if let Some(i) = self.steps.iter().position(|s| s.names(id)) {
            return Err(format!("{name} is named by step {}", i + 1));
        }
        if let Some(r) = self.roles.iter().find(|r| r.start == RoleStart::CarriedBy(id)) {
            return Err(format!("{name} is carrying {}", r.name));
        }
        if let Some(s) = self.contracts.iter().find(|s| s.packed_on() == Some(id)) {
            return Err(format!("{name} is carrying {}", s.name));
        }
        self.roles.remove(id.0);
        let follow = |r: &mut RoleId| if r.0 > id.0 { r.0 -= 1 };
        for role in &mut self.roles {
            if let RoleStart::CarriedBy(on) = &mut role.start {
                follow(on);
            }
        }
        for slot in &mut self.contracts {
            if let SlotStart::Aboard(on) = &mut slot.start {
                follow(on);
            }
        }
        for step in &mut self.steps {
            match step {
                Step::Fly { who, .. } | Step::Abandon { who } | Step::Load { who, .. } | Step::Transfer { to: who, .. } => follow(who),
                Step::Release { carrier: a, who: b } | Step::Dock { who: a, onto: b } => {
                    follow(a);
                    follow(b);
                }
                Step::Wait { .. } | Step::Deliver { .. } => {}
            }
        }
        Ok(())
    }

    /// Take a contract slot out, if no step handles it.
    pub fn remove_slot(&mut self, id: ContractSlotId) -> Result<(), String> {
        if let Some(i) = self.steps.iter().position(|s| s.slot() == Some(id)) {
            let done = match self.steps[i] {
                Step::Load { .. } => "loaded",
                Step::Transfer { .. } => "transferred",
                _ => "delivered",
            };
            return Err(format!("{} is {done} by step {}", self.slot_name(id), i + 1));
        }
        self.contracts.remove(id.0);
        for step in &mut self.steps {
            if let Some(slot) = step.slot_mut().filter(|s| s.0 > id.0) {
                slot.0 -= 1;
            }
        }
        Ok(())
    }

    /// The step as a line of the listing.
    pub fn describe_step(&self, step: &Step) -> String {
        match step {
            Step::Fly { who, to } => format!("Fly      {} → {}", self.role_name(*who), to.location().display_name),
            Step::Release { carrier, who } => format!("Release  {} lets go {}", self.role_name(*carrier), self.role_name(*who)),
            Step::Dock { who, onto } => format!("Dock     {} onto {}", self.role_name(*who), self.role_name(*onto)),
            Step::Wait { days } => format!("Wait     {days} days"),
            Step::Abandon { who } => format!("Abandon  {}", self.role_name(*who)),
            Step::Deliver { slot } => format!("Deliver  {}", self.slot_name(*slot)),
            Step::Load { slot, who } => format!("Load     {} aboard {}", self.slot_name(*slot), self.role_name(*who)),
            Step::Transfer { slot, to } => format!("Transfer {} to {}", self.slot_name(*slot), self.role_name(*to)),
        }
    }
}

// ── A script being flown ─────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MissionRunId(pub u64);

/// The hardware playing a role in a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Bound {
    /// Still on the ground: the unit, taken out of inventory and held
    /// by the run so nothing else flies, packs or retrofits it.
    Held(Box<crate::manufacturing::InventoryRocket>),
    /// Off the ground. A vehicle keeps its `RocketId` as a flight, a
    /// parked spacecraft and a payload aboard another, so the id is
    /// the role's handle and where it is now is looked up, not stored.
    Vehicle(crate::rocket::RocketId),
    /// Out of the mission: abandoned by the script, or handed back
    /// when the run stopped.
    Released,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleRun {
    pub bound: Bound,
    /// The role this one is aboard, as the script has it so far.
    pub aboard: Option<RoleId>,
}

/// What fills a contract slot in a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlotRun {
    /// `None` for a slot flown empty.
    pub contract: Option<crate::contract::ContractId>,
    /// The role its cargo is on, as the script has it so far; `None`
    /// before it is loaded.
    #[serde(default)]
    pub aboard: Option<RoleId>,
    /// Why the last flight that carried the cargo came up short, if it
    /// did: the flight that brings it to its destination decides the
    /// pay (28_1_MISSIONS_TAB.md §5.2), and a parked vehicle no longer
    /// knows how its flight went.
    pub partial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RunState {
    Running,
    Done,
    /// The step (0-based) that could not be done, and why. Everything
    /// that survives is the player's to fly by hand.
    Stopped { step: usize, reason: String },
}

/// A script in flight (28_NONLINEAR_STAGING.md §7.3). It holds its own
/// copy of the script, so editing the saved one changes nothing
/// already launched.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionRun {
    pub id: MissionRunId,
    pub script: MissionScript,
    /// The step being done.
    pub cursor: usize,
    /// One per role of the script, in its order.
    pub roles: Vec<RoleRun>,
    /// One per contract slot of the script, in its order.
    #[serde(default)]
    pub contracts: Vec<SlotRun>,
    /// The current step is a flight that has left and not yet arrived.
    pub issued: bool,
    /// The current step is a wait that ends on this date.
    pub wait_until: Option<crate::calendar::GameDate>,
    pub state: RunState,
    pub started: crate::calendar::GameDate,
}

impl MissionRun {
    pub fn is_running(&self) -> bool {
        self.state == RunState::Running
    }
}

// ── The dry run ──────────────────────────────────────────────────────

/// The vehicle that plays a role, as the script starts.
#[derive(Debug, Clone)]
pub struct RoleVehicle {
    pub design: RocketDesign,
    pub rocket: Rocket,
    /// Where a `Parked` role is. Ignored for the other starts.
    pub parked_at: Option<LocationId>,
}

impl RoleVehicle {
    /// A unit fresh from the factory.
    pub fn fresh(design: &RocketDesign) -> Self {
        RoleVehicle {
            rocket: design.instantiate(crate::rocket::RocketId(0), 0.0),
            design: design.clone(),
            parked_at: None,
        }
    }
}

/// The cargo in a contract slot, for the dry run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotCargo {
    pub kg: f64,
    /// Where the contract wants it; `None` while no contract is picked.
    pub destination: Option<LocationId>,
}

/// Where a role is at some point in the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whereabouts {
    /// Not yet launched.
    OnPad,
    /// A vehicle of its own, here.
    At(LocationId),
    /// Aboard another role.
    Aboard(RoleId),
    /// Left behind here.
    Abandoned(LocationId),
}

/// Why a step does not close.
#[derive(Debug, Clone, PartialEq)]
pub enum StepProblem {
    /// The script itself is malformed (`MissionScript::validate`).
    Malformed(String),
    /// No vehicle was given for the role, or a parked one has no place.
    NoVehicle { role: RoleId },
    /// The role has been abandoned.
    Gone { role: RoleId },
    /// The role is aboard another and cannot act for itself.
    Aboard { role: RoleId, carrier: RoleId },
    /// The role is still on the ground.
    NotLaunched { role: RoleId },
    /// `Release` of a role that is not aboard that carrier.
    NotAboard { role: RoleId, carrier: RoleId },
    /// `Dock` of two roles that are in different places.
    Apart { role: RoleId, at: LocationId, other: RoleId, other_at: LocationId },
    /// `Dock` of a role whose vehicle has no docking port.
    NoPort { role: RoleId },
    /// `Fly` to where the role already is.
    AlreadyThere { role: RoleId, at: LocationId },
    /// The planner finds no way there with what the vehicle has left.
    Unreachable { role: RoleId, from: LocationId, to: LocationId, dv_left: f64 },
    /// The stack is left without the delta-v for the route on this day
    /// of the step.
    Stranded { role: RoleId, day: u32 },
    /// The role's batteries run out on this day of the step, flying or
    /// waiting.
    Dark { role: RoleId, day: u32 },
    /// The vehicle cannot be set down there.
    CannotLand { role: RoleId, to: LocationId, verdict: LandingVerdict },
    /// The vehicle meets air it has no shield for.
    NoShield { role: RoleId, to: LocationId },
    /// `Load` somewhere other than where the cargo is found.
    NotFoundHere { slot: ContractSlotId, at: LocationId, from: LocationId },
    /// Collected cargo that is on nothing: not loaded yet, or delivered.
    NotLoaded { slot: ContractSlotId },
    /// `Transfer` between two roles that are not docked together.
    NotDocked { role: RoleId, other: RoleId },
    /// `Transfer` to the role that has it.
    AlreadyOn { slot: ContractSlotId, role: RoleId },
    /// `Deliver` of cargo that has been delivered already.
    Delivered { slot: ContractSlotId },
    /// `Deliver` somewhere other than where the contract wants it.
    WrongPlace { slot: ContractSlotId, at: LocationId, wanted: LocationId },
}

/// How a dock is refused for want of a port, by script or by hand.
pub fn no_port_words(name: &str) -> String {
    format!("{name} has no docking port")
}

impl StepProblem {
    pub fn describe(&self, script: &MissionScript) -> String {
        let name = |r: &RoleId| script.role_name(*r);
        let place = |l: &LocationId| l.location().display_name;
        match self {
            StepProblem::Malformed(why) => why.clone(),
            StepProblem::NoVehicle { role } => format!("no vehicle for {}", name(role)),
            StepProblem::Gone { role } => format!("{} has been abandoned", name(role)),
            StepProblem::Aboard { role, carrier } => format!("{} is aboard {}", name(role), name(carrier)),
            StepProblem::NotLaunched { role } => format!("{} has not launched", name(role)),
            StepProblem::NotAboard { role, carrier } => format!("{} is not aboard {}", name(role), name(carrier)),
            StepProblem::Apart { role, at, other, other_at } =>
                format!("{} is at {}, {} at {}", name(role), place(at), name(other), place(other_at)),
            StepProblem::NoPort { role } => no_port_words(name(role)),
            StepProblem::AlreadyThere { role, at } => format!("{} is already at {}", name(role), place(at)),
            StepProblem::Unreachable { role, from, to, dv_left } =>
                format!("{} cannot reach {} from {} on {:.0} m/s", name(role), place(to), place(from), dv_left),
            StepProblem::Stranded { role, day } => format!("{} is stranded on day {day}", name(role)),
            StepProblem::Dark { role, day } => format!("{} goes dark on day {day}", name(role)),
            StepProblem::CannotLand { role, to, verdict } =>
                format!("{} cannot land on {}: {}", name(role), place(to), verdict.summary()),
            StepProblem::NoShield { role, to } => format!("{} has no heat shield for {}", name(role), place(to)),
            StepProblem::NotFoundHere { slot, at, from } =>
                format!("{} is collected at {}, not {}", script.slot_name(*slot), place(from), place(at)),
            StepProblem::NotLoaded { slot } => format!("{} is not aboard anything at this point", script.slot_name(*slot)),
            StepProblem::NotDocked { role, other } => format!("{} is not docked with {}", name(role), name(other)),
            StepProblem::AlreadyOn { slot, role } => format!("{} is on {} already", script.slot_name(*slot), name(role)),
            StepProblem::Delivered { slot } => format!("{} has been delivered already", script.slot_name(*slot)),
            StepProblem::WrongPlace { slot, at, wanted } =>
                format!("{} is at {}, and is wanted at {}", script.slot_name(*slot), place(at), place(wanted)),
        }
    }
}

/// What the dry run found for one step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StepReport {
    /// Calendar days the step takes.
    pub days: u32,
    /// For a `Fly`: the delta-v the route costs the stack, ascent
    /// gravity loss included.
    pub dv_needed: Option<f64>,
    /// For a `Fly`: the delta-v the vehicle has left on arrival, still
    /// carrying what it carried.
    pub dv_left: Option<f64>,
    /// For a `Fly`: the mass aboard, kg.
    pub load_kg: Option<f64>,
    /// For a `Fly` onto a surface: how it comes down.
    pub landing: Option<LandingVerdict>,
    /// For a `Fly` through air onto a surface: how the entry goes.
    pub entry: Option<EntryVerdict>,
    pub problem: Option<StepProblem>,
}

/// The script flown on paper, with no dice.
#[derive(Debug, Clone, PartialEq)]
pub struct DryRun {
    /// One report per step, up to and including the first that does
    /// not close; the steps after it are not judged.
    pub steps: Vec<StepReport>,
    /// Where every role ends up (as of the failing step, if one fails).
    pub whereabouts: Vec<Whereabouts>,
}

impl DryRun {
    /// The first step that does not close, and why.
    pub fn first_problem(&self) -> Option<(usize, &StepProblem)> {
        self.steps.iter().enumerate().find_map(|(i, s)| s.problem.as_ref().map(|p| (i, p)))
    }

    /// Whether the whole script closes.
    pub fn closes(&self) -> bool {
        self.first_problem().is_none()
    }

    pub fn total_days(&self) -> u32 {
        self.steps.iter().map(|s| s.days).sum()
    }
}

/// A role in the middle of a dry run.
#[derive(Clone)]
struct RoleState {
    design: RocketDesign,
    rocket: Rocket,
    at: Whereabouts,
    /// Cargo it carries itself, by slot.
    cargo: Vec<(ContractSlotId, SlotCargo)>,
}

/// Fly `script` on paper: `vehicles[i]` plays `script.roles[i]`,
/// `cargo[i]` fills `script.contracts[i]` (`None` for a slot flown
/// empty), and roles that start on the ground launch from `pad`. Masses, delta-v,
/// power and the way down are carried from each step into the next
/// with the code the flights themselves run; nothing is rolled, so a
/// script that closes here closes in flight unless a flaw bites.
pub fn dry_run(
    script: &MissionScript, vehicles: &[Option<RoleVehicle>], cargo: &[Option<SlotCargo>],
    pad: LocationId, bal: &BalanceConfig,
) -> DryRun {
    let mut roles = match set_up(script, vehicles, cargo) {
        Ok(roles) => roles,
        Err(problem) => return DryRun {
            steps: vec![StepReport { problem: Some(problem), ..StepReport::default() }],
            whereabouts: Vec::new(),
        },
    };

    let mut steps = Vec::with_capacity(script.steps.len());
    for step in &script.steps {
        let report = run_step(script, step, &mut roles, cargo, pad, bal);
        let failed = report.problem.is_some();
        steps.push(report);
        if failed {
            break;
        }
    }
    DryRun { steps, whereabouts: roles.iter().map(|r| r.at).collect() }
}

/// `dry_run` for a script still being written: it goes on past a flight
/// that falls short, so that one weak booster does not hide what the
/// rest of the mission has left. The vehicle is taken to be where it was
/// sent, and its own later flights carry no figures, for they would be
/// guesses. A step that makes no sense still ends it: those after would
/// only repeat the complaint.
pub fn planning_run(
    script: &MissionScript, vehicles: &[Option<RoleVehicle>], cargo: &[Option<SlotCargo>],
    pad: LocationId, bal: &BalanceConfig,
) -> DryRun {
    let mut roles = match set_up(script, vehicles, cargo) {
        Ok(roles) => roles,
        Err(problem) => return DryRun {
            steps: vec![StepReport { problem: Some(problem), ..StepReport::default() }],
            whereabouts: Vec::new(),
        },
    };
    let mut short = vec![false; roles.len()];
    let mut steps = Vec::with_capacity(script.steps.len());
    for step in &script.steps {
        let (report, sense) = plan_step(script, step, &mut roles, &mut short, cargo, pad, bal);
        steps.push(report);
        if !sense {
            break;
        }
    }
    DryRun { steps, whereabouts: roles.iter().map(|r| r.at).collect() }
}

/// One step of a planning run, and whether the script makes sense past
/// it. `short` marks the roles that have fallen short.
fn plan_step(
    script: &MissionScript, step: &Step, roles: &mut [RoleState], short: &mut [bool], cargo: &[Option<SlotCargo>],
    pad: LocationId, bal: &BalanceConfig,
) -> (StepReport, bool) {
    let free = |r: &RoleState| matches!(r.at, Whereabouts::OnPad | Whereabouts::At(_));
    if let Step::Fly { who, to } = *step {
        if short[who.0] && free(&roles[who.0]) {
            roles[who.0].at = Whereabouts::At(to);
            return (StepReport::default(), true);
        }
    }
    let mut report = run_step(script, step, roles, cargo, pad, bal);
    match (step, &report.problem) {
        // Weighed down by who knows what.
        (Step::Dock { who, onto }, None) if short[who.0] => short[onto.0] = true,
        // A fitting to add, not a hole in the script.
        (Step::Dock { who, onto }, Some(StepProblem::NoPort { .. })) => {
            roles[who.0].at = Whereabouts::Aboard(*onto);
            short[onto.0] |= short[who.0];
        }
        (_, None) => {}
        (_, Some(StepProblem::AlreadyThere { .. })) => {}
        (Step::Fly { who, to }, Some(_)) if free(&roles[who.0]) => {
            roles[who.0].at = Whereabouts::At(*to);
            short[who.0] = true;
        }
        (Step::Wait { .. }, Some(StepProblem::Dark { role, .. })) => {
            let role = *role;
            if short[role.0] {
                report.problem = None;
            }
            short[role.0] = true;
        }
        _ => return (report, false),
    }
    (report, true)
}

/// Every role where the script has it before the first step.
fn set_up(script: &MissionScript, vehicles: &[Option<RoleVehicle>], cargo: &[Option<SlotCargo>]) -> Result<Vec<RoleState>, StepProblem> {
    if let Some(why) = script.validate().into_iter().next() {
        return Err(StepProblem::Malformed(why));
    }
    let mut roles: Vec<RoleState> = Vec::with_capacity(script.roles.len());
    for (i, role) in script.roles.iter().enumerate() {
        let Some(vehicle) = vehicles.get(i).and_then(|v| v.as_ref()) else {
            return Err(StepProblem::NoVehicle { role: RoleId(i) });
        };
        let at = match role.start {
            RoleStart::OnPad => Whereabouts::OnPad,
            RoleStart::CarriedBy(carrier) => Whereabouts::Aboard(carrier),
            RoleStart::Parked => match vehicle.parked_at {
                Some(at) => Whereabouts::At(at),
                None => return Err(StepProblem::NoVehicle { role: RoleId(i) }),
            },
        };
        let cargo = script.contracts.iter().zip(cargo).enumerate()
            .filter(|(_, (slot, _))| slot.packed_on() == Some(RoleId(i)))
            .filter_map(|(s, (_, cargo))| cargo.map(|c| (ContractSlotId(s), c)))
            .collect();
        roles.push(RoleState { design: vehicle.design.clone(), rocket: vehicle.rocket.clone(), at, cargo });
    }
    Ok(roles)
}

/// How things stand part of the way through a script: what the editor
/// offers for the next step is read off this.
pub struct Stand {
    roles: Vec<RoleState>,
}

/// `script` flown on paper through its first `steps` steps, as
/// `planning_run` flies it, so that a script can be written on past one
/// that does not close.
/// `None` when the script cannot be set up at all.
pub fn stand_after(
    script: &MissionScript, vehicles: &[Option<RoleVehicle>], cargo: &[Option<SlotCargo>],
    pad: LocationId, bal: &BalanceConfig, steps: usize,
) -> Option<Stand> {
    let mut roles = set_up(script, vehicles, cargo).ok()?;
    let mut short = vec![false; roles.len()];
    for step in script.steps.iter().take(steps) {
        plan_step(script, step, &mut roles, &mut short, cargo, pad, bal);
    }
    Some(Stand { roles })
}

impl Stand {
    pub fn roles(&self) -> impl Iterator<Item = RoleId> {
        (0..self.roles.len()).map(RoleId)
    }

    pub fn whereabouts(&self, role: RoleId) -> Whereabouts {
        self.roles[role.0].at
    }

    /// Which of the two has no port, if they were to dock.
    pub fn portless(&self, who: RoleId, onto: RoleId) -> Option<RoleId> {
        portless(&self.roles, who, onto)
    }

    /// What `role` is carrying, at any depth.
    pub fn load_kg(&self, role: RoleId) -> f64 {
        load_kg(&self.roles, role)
    }

    /// Where the slot's cargo could be delivered now: where the free
    /// vehicle it is on is. `None` when it is on no such vehicle.
    pub fn deliverable_at(&self, slot: ContractSlotId) -> Option<LocationId> {
        holder(&self.roles, slot).and_then(|r| free_at(&self.roles, r).ok())
    }

    /// The roles the slot's cargo could be moved to now.
    pub fn transferable_to(&self, slot: ContractSlotId) -> Vec<RoleId> {
        let Some(from) = holder(&self.roles, slot) else { return Vec::new() };
        self.roles().filter(|to| docked_pair(&self.roles, from, *to).is_ok()).collect()
    }

    /// The flight `who` would make from here to every other place.
    pub fn destinations(&self, who: RoleId, pad: LocationId, bal: &BalanceConfig) -> Vec<(LocationId, StepReport)> {
        let here = match self.whereabouts(who) {
            Whereabouts::At(at) => at,
            _ => pad,
        };
        DELTA_V_MAP.locations().iter().map(|l| LocationId::of(l.id)).filter(|to| *to != here)
            .map(|to| (to, fly(&mut self.roles.clone(), who, to, pad, bal)))
            .collect()
    }
}

/// Everything aboard `carrier`, at any depth, contract cargo included,
/// in kg.
fn load_kg(roles: &[RoleState], carrier: RoleId) -> f64 {
    let own: f64 = roles[carrier.0].cargo.iter().map(|(_, c)| c.kg).sum();
    own + roles.iter().enumerate()
        .filter(|(_, r)| r.at == Whereabouts::Aboard(carrier))
        .map(|(i, r)| r.rocket.attached_mass_kg(&r.design) + load_kg(roles, RoleId(i)))
        .fold(0.0, |sum, kg| sum + kg)
}

/// The role that has the slot's cargo in its own hold.
fn holder(roles: &[RoleState], slot: ContractSlotId) -> Option<RoleId> {
    roles.iter().position(|r| r.cargo.iter().any(|(s, _)| *s == slot)).map(RoleId)
}

/// Whether two roles are docked, one aboard the other and that one free
/// to act.
fn docked_pair(roles: &[RoleState], a: RoleId, b: RoleId) -> Result<(), StepProblem> {
    let carrier = if roles[a.0].at == Whereabouts::Aboard(b) {
        b
    } else if roles[b.0].at == Whereabouts::Aboard(a) {
        a
    } else {
        return Err(StepProblem::NotDocked { role: a, other: b });
    };
    free_at(roles, carrier).map(|_| ())
}

/// The first of a docking pair with no port to dock with.
fn portless(roles: &[RoleState], who: RoleId, onto: RoleId) -> Option<RoleId> {
    [who, onto].into_iter().find(|r| !roles[r.0].design.has_docking_port())
}

/// Where a role that acts for itself is, or why it cannot act.
fn free_at(roles: &[RoleState], role: RoleId) -> Result<LocationId, StepProblem> {
    match roles[role.0].at {
        Whereabouts::At(at) => Ok(at),
        Whereabouts::OnPad => Err(StepProblem::NotLaunched { role }),
        Whereabouts::Aboard(carrier) => Err(StepProblem::Aboard { role, carrier }),
        Whereabouts::Abandoned(_) => Err(StepProblem::Gone { role }),
    }
}

/// `days` of waiting for every vehicle that is out there on its own,
/// bar `except` (the one flying, which pays its own way). The parked
/// tick, shedding included.
fn wait(roles: &mut [RoleState], days: u32, except: Option<RoleId>) -> Option<StepProblem> {
    for (i, role) in roles.iter_mut().enumerate() {
        let Whereabouts::At(at) = role.at else { continue };
        if except == Some(RoleId(i)) {
            continue;
        }
        let sun_au = at.location().sun_distance_au();
        for day in 1..=days {
            if role.rocket.run_daily_power_tick_shedding(&role.design, sun_au).dark {
                return Some(StepProblem::Dark { role: RoleId(i), day });
            }
        }
    }
    None
}

fn run_step(
    script: &MissionScript, step: &Step, roles: &mut [RoleState], cargo: &[Option<SlotCargo>],
    pad: LocationId, bal: &BalanceConfig,
) -> StepReport {
    let problem = |problem| StepReport { problem: Some(problem), ..StepReport::default() };
    match *step {
        Step::Fly { who, to } => fly(roles, who, to, pad, bal),
        Step::Release { carrier, who } => {
            if roles[who.0].at != Whereabouts::Aboard(carrier) {
                return problem(StepProblem::NotAboard { role: who, carrier });
            }
            match free_at(roles, carrier) {
                Ok(at) => {
                    roles[who.0].at = Whereabouts::At(at);
                    StepReport::default()
                }
                Err(p) => problem(p),
            }
        }
        Step::Dock { who, onto } => {
            let (at, other_at) = match (free_at(roles, who), free_at(roles, onto)) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(p), _) | (_, Err(p)) => return problem(p),
            };
            if at != other_at {
                return problem(StepProblem::Apart { role: who, at, other: onto, other_at });
            }
            if let Some(role) = portless(roles, who, onto) {
                return problem(StepProblem::NoPort { role });
            }
            roles[who.0].at = Whereabouts::Aboard(onto);
            StepReport::default()
        }
        Step::Wait { days } => StepReport { days, problem: wait(roles, days, None), ..StepReport::default() },
        Step::Abandon { who } => match free_at(roles, who) {
            Ok(at) => {
                roles[who.0].at = Whereabouts::Abandoned(at);
                StepReport::default()
            }
            Err(p) => problem(p),
        },
        Step::Deliver { slot } => {
            if cargo.get(slot.0).copied().flatten().is_none() {
                return StepReport::default();
            }
            let Some(who) = holder(roles, slot) else {
                return problem(match script.contracts[slot.0].start {
                    SlotStart::Aboard(_) => StepProblem::Delivered { slot },
                    SlotStart::Collected(_) => StepProblem::NotLoaded { slot },
                });
            };
            let at = match free_at(roles, who) {
                Ok(at) => at,
                Err(p) => return problem(p),
            };
            let aboard = &mut roles[who.0].cargo;
            let i = aboard.iter().position(|(s, _)| *s == slot).expect("it holds it");
            if let Some(wanted) = aboard[i].1.destination.filter(|d| *d != at) {
                return problem(StepProblem::WrongPlace { slot, at, wanted });
            }
            aboard.remove(i);
            StepReport::default()
        }
        Step::Load { slot, who } => {
            let (Some(collect), Some(load)) = (script.contracts[slot.0].collected(), cargo.get(slot.0).copied().flatten()) else {
                return StepReport::default();
            };
            match free_at(roles, who) {
                Ok(at) if at == collect.from => {
                    roles[who.0].cargo.push((slot, load));
                    StepReport::default()
                }
                Ok(at) => problem(StepProblem::NotFoundHere { slot, at, from: collect.from }),
                Err(p) => problem(p),
            }
        }
        Step::Transfer { slot, to } => {
            if cargo.get(slot.0).copied().flatten().is_none() {
                return StepReport::default();
            }
            let Some(from) = holder(roles, slot) else {
                return problem(StepProblem::NotLoaded { slot });
            };
            if from == to {
                return problem(StepProblem::AlreadyOn { slot, role: to });
            }
            if let Err(p) = docked_pair(roles, from, to) {
                return problem(p);
            }
            let i = roles[from.0].cargo.iter().position(|(s, _)| *s == slot).expect("it holds it");
            let moved = roles[from.0].cargo.remove(i);
            roles[to.0].cargo.push(moved);
            StepReport::default()
        }
    }
}

fn fly(roles: &mut [RoleState], who: RoleId, to: LocationId, pad: LocationId, bal: &BalanceConfig) -> StepReport {
    let problem = |problem| StepReport { problem: Some(problem), ..StepReport::default() };
    let launching = roles[who.0].at == Whereabouts::OnPad;
    let from = if launching {
        pad
    } else {
        match free_at(roles, who) {
            Ok(at) => at,
            Err(p) => return problem(p),
        }
    };
    if from == to {
        return problem(StepProblem::AlreadyThere { role: who, at: from });
    }
    let load = load_kg(roles, who);
    let role = &mut roles[who.0];
    role.rocket.payload_mass_kg = load;
    let path = if launching {
        // A launch flies the copy of the design that holds this
        // manifest's flyback reserve (25_4_FLIGHT_RESERVE.md §2.1).
        if let Some(flown) = crate::edl::flown_for(&role.design, load, from.name(), bal) {
            role.rocket = flown.instantiate(role.rocket.id, load);
            role.design = flown;
        }
        DELTA_V_MAP.shortest_path_for_rocket(from.name(), to.name(), &role.design, load)
    } else {
        DELTA_V_MAP.shortest_path_for_rocket_state(from.name(), to.name(), &role.design, &role.rocket)
    };
    let Some((path, _)) = path else {
        let dv_left = role.rocket.remaining_delta_v(&role.design);
        return problem(StepProblem::Unreachable { role: who, from, to, dv_left });
    };
    let route = crate::flight::build_route_for_rocket(&path, &role.design, &role.rocket, load);
    let dv_needed: f64 = route.iter().map(|l| l.delta_v_cost).sum();
    let days: u32 = route.iter().map(|l| l.total_days()).sum();
    let power = crate::rocket_perf::fly_route_powered(&role.design, &mut role.rocket, &route, bal);
    let mut report = StepReport {
        days,
        dv_needed: Some(dv_needed),
        dv_left: Some(role.rocket.remaining_delta_v(&role.design)),
        load_kg: Some(load),
        ..StepReport::default()
    };
    role.at = Whereabouts::At(to);
    if let Some(day) = power.stranded_on_day {
        report.problem = Some(StepProblem::Stranded { role: who, day });
        return report;
    }
    if let Some(day) = power.dark_on_day {
        report.problem = Some(StepProblem::Dark { role: who, day });
        return report;
    }

    // Coming down, judged as the flight judges it: at the mass that
    // touches down, at the speed the route meets the air.
    if let Some(surface) = DELTA_V_MAP.surface_properties(to.name()) {
        let touchdown_kg = role.rocket.attached_mass_kg(&role.design) + load;
        if surface.has_atmosphere {
            let entry_speed = crate::edl::route_entry_speed(&route)
                .or_else(|| route.last().and_then(|l| l.from.location().entry_speed_m_s))
                .unwrap_or(0.0);
            let entry = crate::edl::entry_verdict(&role.design, touchdown_kg, entry_speed, &bal.edl, &bal.bodies);
            let shielded = entry.survives();
            report.entry = Some(entry);
            if !shielded {
                report.problem = Some(StepProblem::NoShield { role: who, to });
                return report;
            }
        }
        report.landing = crate::edl::landing_verdict_at_mass(&role.design, touchdown_kg, to.name(), &bal.edl, &bal.bodies);
        if let Some(verdict) = report.landing.as_ref().filter(|v| !v.can_land()) {
            report.problem = Some(StepProblem::CannotLand { role: who, to, verdict: verdict.clone() });
            return report;
        }
    }

    report.problem = wait(roles, days, Some(who));
    report
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::EngineCycle;
    use crate::power::PowerSource;
    use crate::rocket::RocketDesignId;
    use crate::stage::{DockingPort, EntryRating, HeatShield, LandingBurn, Legs, Recovery, RecoveryKind, Stage, StageId};
    use crate::test_util::{bal, kerolox_engine};

    fn loc(id: &str) -> LocationId {
        LocationId::of(id)
    }

    /// A stage that keeps its own lights on.
    fn stage(id: u64, name: &str, thrust_n: f64, isp: f64, engines: u32, prop: f64, structure: f64) -> Stage {
        Stage {
            id: StageId(id), name: name.into(),
            engine: kerolox_engine(id, thrust_n, thrust_n / 1_000.0, isp), engine_count: engines,
            propellant_mass_kg: prop, structural_mass_kg: structure, fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: vec![PowerSource::new_solar_panel(5_000.0), PowerSource::new_battery(10.4)],
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        }
    }

    fn design(id: u64, name: &str, groups: Vec<Stage>) -> RocketDesign {
        RocketDesign { id: RocketDesignId(id), name: name.into(), stage_groups: groups.into_iter().map(|s| vec![s]).collect() }
    }

    /// Two stages that put `payload_kg` in LEO with a little to spare.
    pub(crate) fn launcher(payload_kg: f64) -> RocketDesign {
        let scale = payload_kg / 50_000.0;
        design(1, "Saturn", vec![
            stage(1, "S-I", 9_000_000.0 * scale, 300.0, 5, 2_300_000.0 * scale, 110_000.0 * scale),
            stage(2, "S-II", 4_000_000.0 * scale, 345.0, 1, 260_000.0 * scale, 16_000.0 * scale),
        ])
    }

    /// The mother ship: carries the lander to lunar orbit, and comes
    /// home through the air under a canopy.
    pub(crate) fn csm() -> RocketDesign {
        let b = bal();
        let mut s = stage(3, "CSM", 100_000.0, 320.0, 1, 62_000.0, 3_500.0);
        s.heat_shield = Some(HeatShield { rating: EntryRating::LunarReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        s.recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
        s.docking_port = Some(DockingPort { mass_kg: b.docking.port_mass_kg });
        s.propellant_mass_kg = 0.0;
        s.fit_edl(200.0, &b.edl, &b.bodies);
        s.propellant_mass_kg = 62_000.0;
        design(2, "CSM", vec![s])
    }

    /// Down to the lunar surface and back up on one stage.
    pub(crate) fn lem() -> RocketDesign {
        let b = bal();
        let mut s = stage(4, "LEM", 45_000.0, 311.0, 1, 9_500.0, 1_800.0);
        s.engine.cycle = EngineCycle::PressureFed;
        s.landing = Some(LandingBurn { engines: 1, on: loc("lunar_surface"), flyback: None });
        s.legs = Some(Legs { mass_kg: 0.0 });
        s.docking_port = Some(DockingPort { mass_kg: b.docking.port_mass_kg });
        s.fit_edl(0.0, &b.edl, &b.bodies);
        design(3, "LEM", vec![s])
    }

    /// LEO to an asteroid and home through the air, under a canopy.
    pub(crate) fn returner() -> RocketDesign {
        let b = bal();
        let mut s = stage(5, "Returner", 200_000.0, 345.0, 1, 60_000.0, 3_500.0);
        s.heat_shield = Some(HeatShield { rating: EntryRating::AsteroidReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        s.recovery = Some(Recovery { kind: RecoveryKind::Parachutes, rated_mass_kg: 0.0, mass_kg: 0.0, drag_area_m2: 0.0 });
        s.docking_port = Some(DockingPort { mass_kg: b.docking.port_mass_kg });
        s.propellant_mass_kg = 0.0;
        s.fit_edl(200.0, &b.edl, &b.bodies);
        s.propellant_mass_kg = 60_000.0;
        design(5, "Returner", vec![s])
    }

    /// Down to an asteroid and back up, where little is needed.
    pub(crate) fn hopper() -> RocketDesign {
        let b = bal();
        let mut s = stage(6, "Hopper", 2_000.0, 300.0, 1, 200.0, 300.0);
        s.engine.cycle = EngineCycle::PressureFed;
        s.landing = Some(LandingBurn { engines: 1, on: loc("bennu_surface"), flyback: None });
        s.legs = Some(Legs { mass_kg: 0.0 });
        s.docking_port = Some(DockingPort { mass_kg: b.docking.port_mass_kg });
        s.fit_edl(100.0, &b.edl, &b.bodies);
        design(6, "Hopper", vec![s])
    }

    fn role(name: &str, id: u64, start: RoleStart) -> Role {
        Role { name: name.into(), project: RocketProjectId(id), start }
    }

    fn apollo() -> (MissionScript, Vec<Option<RoleVehicle>>) {
        let (csm, lem) = (csm(), lem());
        let stack = csm.total_mass_kg() + lem.total_mass_kg();
        let (saturn, ship, lander) = (RoleId(0), RoleId(1), RoleId(2));
        let script = MissionScript {
            name: "Lunar landing".into(),
            roles: vec![
                role("Saturn", 1, RoleStart::OnPad),
                role("CSM", 2, RoleStart::CarriedBy(saturn)),
                role("LEM", 3, RoleStart::CarriedBy(ship)),
            ],
            steps: vec![
                Step::Fly { who: saturn, to: loc("leo") },
                Step::Release { carrier: saturn, who: ship },
                Step::Abandon { who: saturn },
                Step::Fly { who: ship, to: loc("lunar_orbit") },
                Step::Release { carrier: ship, who: lander },
                Step::Fly { who: lander, to: loc("lunar_surface") },
                Step::Wait { days: 3 },
                Step::Fly { who: lander, to: loc("lunar_orbit") },
                Step::Dock { who: lander, onto: ship },
                Step::Release { carrier: ship, who: lander },
                Step::Abandon { who: lander },
                Step::Fly { who: ship, to: loc("earth_surface") },
            ],
            contracts: Vec::new(),
        };
        let vehicles = vec![
            Some(RoleVehicle::fresh(&launcher(stack))),
            Some(RoleVehicle::fresh(&csm)),
            Some(RoleVehicle::fresh(&lem)),
        ];
        (script, vehicles)
    }

    fn show(script: &MissionScript, run: &DryRun) -> String {
        script.steps.iter().zip(&run.steps).enumerate().map(|(i, (step, r))| format!(
            "{:>2} {:<34} {:>3}d need {:>6.0} left {:>6.0} load {:>7.0} {}\n", i + 1, script.describe_step(step), r.days,
            r.dv_needed.unwrap_or(0.0), r.dv_left.unwrap_or(0.0), r.load_kg.unwrap_or(0.0),
            r.problem.as_ref().map_or(String::new(), |p| p.describe(script)),
        )).collect()
    }

    /// The whole of §7.1's first listing, on paper: every step closes,
    /// each vehicle pays for what is aboard it at the time, and the
    /// margins are the ones the next step starts from.
    #[test]
    fn the_apollo_shape_closes_step_by_step() {
        let (script, vehicles) = apollo();
        assert!(script.validate().is_empty(), "{:?}", script.validate());
        let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert!(run.closes(), "{}", show(&script, &run));
        assert_eq!(run.steps.len(), script.steps.len());
        assert_eq!(run.whereabouts, vec![
            Whereabouts::Abandoned(loc("leo")),
            Whereabouts::At(loc("earth_surface")),
            Whereabouts::Abandoned(loc("lunar_orbit")),
        ]);

        // The launcher lifts both; the mother ship carries the lander
        // out and comes home alone.
        let (csm, lem) = (csm(), lem());
        let launch = &run.steps[0];
        assert!((launch.load_kg.unwrap() - (csm.total_mass_kg() + lem.total_mass_kg())).abs() < 1e-6);
        let out = &run.steps[3];
        assert!((out.load_kg.unwrap() - lem.total_mass_kg()).abs() < 1e-6);
        assert_eq!(out.days, 4);
        let home = &run.steps[11];
        assert_eq!(home.load_kg, Some(0.0));
        assert!(matches!(home.entry, Some(EntryVerdict::Ok { .. })), "{:?}", home.entry);
        assert!(home.landing.as_ref().is_some_and(|v| v.can_land()), "{:?}", home.landing);

        // The lander's ascent starts from what its descent left: the
        // state is carried, not re-made.
        let (down, up) = (&run.steps[5], &run.steps[7]);
        assert!(down.landing.as_ref().is_some_and(|v| v.can_land()), "{:?}", down.landing);
        assert!(down.dv_needed.unwrap() > 1_700.0, "the braking burn's gravity loss is charged");
        assert!(up.dv_left.unwrap() < down.dv_left.unwrap() - 1_700.0);
        assert!(up.dv_left.unwrap() >= 0.0);
        assert_eq!(run.total_days(), 4 + 3 + 4);
    }

    /// A lander too heavy to get back up: the script names the ascent,
    /// not the landing before it, and judges nothing after.
    #[test]
    fn the_first_step_that_does_not_close_is_named() {
        let (script, mut vehicles) = apollo();
        let mut heavy = lem();
        heavy.stage_groups[0][0].propellant_mass_kg = 6_500.0;
        vehicles[2] = Some(RoleVehicle::fresh(&heavy));
        let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        let (at, problem) = run.first_problem().expect("the ascent does not close");
        assert_eq!(at, 7, "{}", show(&script, &run));
        assert!(matches!(problem, StepProblem::Unreachable { role: RoleId(2), .. }), "{problem:?}");
        assert_eq!(run.steps.len(), 8);
        assert_eq!(run.whereabouts[2], Whereabouts::At(loc("lunar_surface")));
        assert!(problem.describe(&script).starts_with("LEM cannot reach Lunar Orbit from Lunar Surface"));
    }

    /// While planning, a flight that falls short does not hide the rest:
    /// others keep their figures, and the vehicle itself has none until
    /// it is fixed. A step that makes no sense still ends it.
    #[test]
    fn planning_goes_on_past_a_flight_that_falls_short() {
        let (mut script, mut vehicles) = apollo();
        let good = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        let same = planning_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert_eq!(show(&script, &same), show(&script, &good), "one that closes is the same either way");

        let mut heavy = lem();
        heavy.stage_groups[0][0].propellant_mass_kg = 6_500.0;
        vehicles[2] = Some(RoleVehicle::fresh(&heavy));
        // A tug that cannot leave LEO hides neither the lander's ascent
        // nor that its own way home is unknown.
        vehicles[1].as_mut().unwrap().rocket.stage_states[0][0].propellant_remaining_kg = 100.0;
        let run = planning_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert_eq!(run.steps.len(), script.steps.len());
        let failing: Vec<usize> = (0..run.steps.len()).filter(|i| run.steps[*i].problem.is_some()).collect();
        assert_eq!(failing, [3, 7], "{}", show(&script, &run));
        assert!(run.steps[5].dv_left.is_some(), "the descent is flown on what the lander has");
        assert!(run.steps[11].dv_left.is_none(), "the way home would be a guess");
        assert!(!run.closes());

        script.steps[4] = Step::Release { carrier: RoleId(0), who: RoleId(2) };
        let run = planning_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert_eq!(run.steps.len(), 5);
    }

    /// Docking takes a port on each side (28_2_DOCKING_AND_CARGO.md §1);
    /// riding up stacked and being let go take none. While planning, a
    /// missing one hides nothing after it.
    #[test]
    fn a_dock_wants_a_port_on_both_sides() {
        for portless in [1, 2] {
            let (script, mut vehicles) = apollo();
            vehicles[portless].as_mut().unwrap().design.stage_groups[0][0].docking_port = None;
            let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
            let (step, problem) = run.first_problem().expect("no port, no dock");
            assert_eq!((step, problem), (8, &StepProblem::NoPort { role: RoleId(portless) }));
            assert_eq!(problem.describe(&script), format!("{} has no docking port", script.roles[portless].name));

            let run = planning_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
            assert_eq!(run.steps.len(), script.steps.len());
            assert_eq!(run.steps.iter().filter(|s| s.problem.is_some()).count(), 1, "{}", show(&script, &run));
            assert!(run.steps[11].dv_left.is_some(), "the way home still has its figures");
        }
    }

    /// Two launches (§7.1's second listing): the tug goes up first and
    /// waits, the ship follows and docks, the tug takes it on. The
    /// same script with the tug already parked needs one launch.
    #[test]
    fn two_launches_meet_in_orbit_and_a_parked_tug_saves_one() {
        let (tug_design, ship_design) = (csm(), lem());
        let (lift_a, tug, lift_b, ship) = (RoleId(0), RoleId(1), RoleId(2), RoleId(3));
        let mut script = MissionScript {
            name: "Tug and ship".into(),
            roles: vec![
                role("Lifter A", 1, RoleStart::OnPad),
                role("Tug", 2, RoleStart::CarriedBy(lift_a)),
                role("Lifter B", 1, RoleStart::OnPad),
                role("Ship", 3, RoleStart::CarriedBy(lift_b)),
            ],
            steps: vec![
                Step::Fly { who: lift_a, to: loc("leo") },
                Step::Release { carrier: lift_a, who: tug },
                Step::Abandon { who: lift_a },
                Step::Fly { who: lift_b, to: loc("leo") },
                Step::Release { carrier: lift_b, who: ship },
                Step::Abandon { who: lift_b },
                Step::Dock { who: ship, onto: tug },
                Step::Fly { who: tug, to: loc("lunar_orbit") },
                Step::Release { carrier: tug, who: ship },
                Step::Fly { who: ship, to: loc("lunar_surface") },
            ],
            contracts: Vec::new(),
        };
        let mut vehicles = vec![
            Some(RoleVehicle::fresh(&launcher(tug_design.total_mass_kg()))),
            Some(RoleVehicle::fresh(&tug_design)),
            Some(RoleVehicle::fresh(&launcher(ship_design.total_mass_kg()))),
            Some(RoleVehicle::fresh(&ship_design)),
        ];
        let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert!(run.closes(), "{}", show(&script, &run));
        assert!((run.steps[0].load_kg.unwrap() - tug_design.total_mass_kg()).abs() < 1e-6);
        assert!((run.steps[3].load_kg.unwrap() - ship_design.total_mass_kg()).abs() < 1e-6);
        assert!((run.steps[7].load_kg.unwrap() - ship_design.total_mass_kg()).abs() < 1e-6, "the tug carries the ship on");
        assert_eq!(run.whereabouts[3], Whereabouts::At(loc("lunar_surface")));

        // Docking before the ship is up: they are apart.
        let mut early = script.clone();
        early.steps.swap(3, 6);
        let run = dry_run(&early, &vehicles, &[], loc("earth_surface"), &bal());
        assert_eq!(run.first_problem(), Some((3, &StepProblem::Aboard { role: ship, carrier: lift_b })));

        // The tug already parked in LEO: its lifter's steps go, and so
        // does a launch.
        script.roles[1].start = RoleStart::Parked;
        script.steps.drain(0..3);
        vehicles[1].as_mut().unwrap().parked_at = Some(loc("leo"));
        let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert!(run.closes(), "{}", show(&script, &run));
        assert_eq!(run.whereabouts[0], Whereabouts::OnPad, "lifter A never flew");
        // A parked role with no spacecraft chosen cannot be checked.
        vehicles[1].as_mut().unwrap().parked_at = None;
        let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        assert_eq!(run.first_problem(), Some((0, &StepProblem::NoVehicle { role: tug })));
    }

    /// Whatever the current step does not name waits, and pays for the
    /// wait: a mother ship on batteries alone gets its lander down, and
    /// is dark before a long stay on the surface is over.
    #[test]
    fn a_waiting_vehicle_runs_its_power_down() {
        let (mut script, mut vehicles) = apollo();
        let mut dim = csm();
        dim.stage_groups[0][0].power_sources = vec![PowerSource::new_battery(10.4)];
        vehicles[1] = Some(RoleVehicle::fresh(&dim));
        assert!(dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal()).closes(), "three days is within the battery");
        script.steps[6] = Step::Wait { days: 400 };
        let run = dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal());
        let (at, problem) = run.first_problem().expect("the ship goes dark");
        assert_eq!(at, 6, "{}", show(&script, &run));
        let StepProblem::Dark { role: RoleId(1), day } = problem else { panic!("{problem:?}") };
        assert!((1..400).contains(day), "{day}");
        // With its panels it sits there as long as it likes.
        vehicles[1] = Some(RoleVehicle::fresh(&csm()));
        assert!(dry_run(&script, &vehicles, &[], loc("earth_surface"), &bal()).closes());
    }

    /// A vehicle aboard another is cargo: it cannot fly, be docked or
    /// be abandoned until it is let go; and one that was let go cannot
    /// be let go again.
    #[test]
    fn only_a_free_vehicle_acts() {
        let (mut script, vehicles) = apollo();
        let (saturn, ship, lander) = (RoleId(0), RoleId(1), RoleId(2));
        let pad = loc("earth_surface");
        let mut first = |steps: Vec<Step>| {
            script.steps = steps;
            dry_run(&script, &vehicles, &[], pad, &bal()).first_problem().map(|(i, p)| (i, p.clone()))
        };
        let up = Step::Fly { who: saturn, to: loc("leo") };
        assert_eq!(first(vec![Step::Fly { who: ship, to: loc("leo") }]),
            Some((0, StepProblem::Aboard { role: ship, carrier: saturn })));
        assert_eq!(first(vec![Step::Release { carrier: saturn, who: ship }]),
            Some((0, StepProblem::NotLaunched { role: saturn })), "nothing is let go on the pad");
        assert_eq!(first(vec![up, Step::Release { carrier: saturn, who: lander }]),
            Some((1, StepProblem::NotAboard { role: lander, carrier: saturn })), "the lander is aboard the ship, not the launcher");
        assert_eq!(first(vec![up, Step::Abandon { who: saturn }, Step::Release { carrier: saturn, who: ship }]),
            Some((2, StepProblem::Gone { role: saturn })), "what is aboard an abandoned vehicle went with it");
        assert_eq!(first(vec![up, Step::Fly { who: saturn, to: loc("leo") }]),
            Some((1, StepProblem::AlreadyThere { role: saturn, at: loc("leo") })));
        assert_eq!(first(vec![up, Step::Release { carrier: saturn, who: ship }, Step::Release { carrier: saturn, who: ship }]),
            Some((2, StepProblem::NotAboard { role: ship, carrier: saturn })));
    }

    #[test]
    fn a_malformed_script_is_refused_before_it_is_flown() {
        let (script, vehicles) = apollo();
        let mut ring = script.clone();
        ring.roles[0].start = RoleStart::CarriedBy(RoleId(2));
        assert!(ring.validate().iter().any(|p| p.contains("carried in a ring")), "{:?}", ring.validate());
        let run = dry_run(&ring, &vehicles, &[], loc("earth_surface"), &bal());
        assert!(matches!(run.first_problem(), Some((0, StepProblem::Malformed(_)))));

        let mut stray = script.clone();
        stray.steps.push(Step::Abandon { who: RoleId(7) });
        assert_eq!(stray.validate(), vec!["step 13 names a role that does not exist".to_string()]);

        let mut twins = script.clone();
        twins.roles[2].name = "CSM".into();
        assert_eq!(twins.validate(), vec!["two roles are named CSM".to_string()]);

        let mut selfish = script.clone();
        selfish.steps[8] = Step::Dock { who: RoleId(2), onto: RoleId(2) };
        assert_eq!(selfish.validate(), vec!["step 9 names LEM twice".to_string()]);

        // A script survives a save.
        let json = serde_json::to_string(&script).unwrap();
        assert_eq!(serde_json::from_str::<MissionScript>(&json).unwrap(), script);
    }
}
