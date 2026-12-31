use serde::{Serialize, Deserialize};

use crate::engine::EngineId;
use crate::engine_project::EngineSource;
use crate::resources;
use crate::rocket::RocketDesignId;
use crate::rocket_project::RocketProjectId;
use crate::team;

/// Unique identifier for a manufacturing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ManufacturingOrderId(pub u64);

/// Unique identifier for an inventory item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InventoryItemId(pub u64);

// ── Manufacturing orders ──

/// The engine flaws built into one stage of a vehicle: what the engines
/// consumed at stage build carried, kept with the stage, the integrated
/// rocket, the flight and the parked spacecraft (22_FLAWS.md §3.5). A
/// fix on the design reaches a built unit only through a retrofit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageEngineFlaws {
    pub group_index: usize,
    pub stage_index: usize,
    pub source: EngineSource,
    pub engine_id: EngineId,
    /// The engine project's revision the engines were built at.
    pub revision: u32,
    pub flaws: Vec<crate::flaw::Flaw>,
}

/// What type of item is being manufactured.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ManufacturingOrderType {
    /// Build a single engine instance.
    Engine {
        source: EngineSource,
        engine_id: EngineId,
        engine_name: String,
        engine_mass_kg: f64,
        complexity: u32,
        /// Revision at time of order placement.
        revision: u32,
        /// Flaw snapshot at time of order placement.
        flaws: Vec<crate::flaw::Flaw>,
        /// Actualized improvements at time of order placement.
        improvements: Vec<crate::engine_project::EngineImprovement>,
        /// The rocket build this engine was ordered for, if any, so the
        /// order inherits that rocket's priority. Without this a
        /// prioritised rocket gains nothing until its engines exist:
        /// its stage orders sit blocked, and blocked orders are skipped
        /// by the assigner. `None` for standalone builds from the
        /// Engines pane, which belong to no particular rocket.
        #[serde(default)]
        rocket_project_id: Option<RocketProjectId>,
    },
    /// Build a single stage (tank + structure).
    Stage {
        rocket_project_id: RocketProjectId,
        group_index: usize,
        stage_index: usize,
        stage_name: String,
        structural_mass_kg: f64,
        /// What the stage is made of (25_1_BODIES.md step 2).
        #[serde(default)]
        material: crate::structure::StructuralMaterial,
        /// The flaws of the engines consumed into this stage, set when
        /// they are taken from inventory.
        #[serde(default)]
        engine_snapshot: Option<StageEngineFlaws>,
    },
    /// Final integration of a rocket.
    RocketIntegration {
        rocket_project_id: RocketProjectId,
        design_id: RocketDesignId,
        rocket_name: String,
        total_stages: u32,
        /// Rocket project revision at integration time.
        revision: u32,
        /// Rocket project flaw snapshot at integration time.
        rocket_flaws: Vec<crate::flaw::Flaw>,
        /// The engine flaws of the stages consumed into this rocket.
        #[serde(default)]
        stage_engine_flaws: Vec<StageEngineFlaws>,
        /// What each consumed stage cost, and how often it had flown,
        /// in design order (25_3_REUSE.md §2.4).
        #[serde(default)]
        stage_costs: Vec<f64>,
        #[serde(default)]
        stage_flights: Vec<u32>,
    },
    /// Bring a built unit up to its designs' flaws as they were when
    /// the retrofit was ordered (22_FLAWS.md §3.5). The unit is off the
    /// shelf while the work runs and comes back with the new snapshots.
    Retrofit {
        rocket_project_id: Option<RocketProjectId>,
        name: String,
        item: RetrofitItem,
        /// Flaws the retrofit adds or removes.
        flaws_changed: u32,
    },
    /// Bring a flown stage back to `Ready` (25_3_REUSE.md §2.5). The
    /// unit is off the shelf while the work runs and comes back with
    /// its flights, its engines and its cost grown by the work.
    Refurbish {
        rocket_project_id: RocketProjectId,
        stage: InventoryStage,
    },
}

/// What a retrofit order holds while it works, with the snapshots it
/// will put on the unit when done.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RetrofitItem {
    Rocket {
        rocket: InventoryRocket,
        revision: u32,
        rocket_flaws: Vec<crate::flaw::Flaw>,
        stage_engine_flaws: Vec<StageEngineFlaws>,
    },
    Engine {
        engine: InventoryEngine,
        revision: u32,
        flaws: Vec<crate::flaw::Flaw>,
    },
}

impl ManufacturingOrderType {
    /// Human-readable name for this order.
    pub fn display_name(&self) -> String {
        match self {
            ManufacturingOrderType::Engine { engine_name, .. } => engine_name.clone(),
            ManufacturingOrderType::Stage { stage_name, .. } => stage_name.clone(),
            ManufacturingOrderType::RocketIntegration { rocket_name, .. } => rocket_name.clone(),
            ManufacturingOrderType::Retrofit { name, .. } => format!("Retrofit {name}"),
            ManufacturingOrderType::Refurbish { stage, .. } => format!("Refurbish {}", stage.stage_name),
        }
    }
}

/// A manufacturing order in progress.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManufacturingOrder {
    pub id: ManufacturingOrderId,
    pub order_type: ManufacturingOrderType,
    pub work_completed: f64,
    pub work_required: f64,
    pub material_cost: f64,
    /// Labor (manufacturing-team salary) accrued against this order while teams
    /// are assigned. Combined with material_cost to give the true per-unit
    /// build cost. The actual money was already paid via monthly salaries —
    /// this is purely an attribution figure for cost reporting.
    #[serde(default)]
    pub labor_cost: f64,
    pub teams_assigned: u32,
    /// If true, this order is waiting for prerequisite items in inventory.
    pub waiting_for_prerequisites: bool,
    /// How many of this design have been built before (for learning curve).
    pub prior_builds: u32,
}

/// Events emitted by manufacturing processing.
#[derive(Debug, Clone)]
pub enum ManufacturingEvent {
    EngineBuilt {
        order_id: ManufacturingOrderId,
        engine_id: EngineId,
        engine_name: String,
        source: EngineSource,
        build_cost: f64,
    },
    StageBuilt {
        order_id: ManufacturingOrderId,
        rocket_project_id: RocketProjectId,
        stage_name: String,
    },
    RocketIntegrated {
        order_id: ManufacturingOrderId,
        rocket_project_id: RocketProjectId,
        design_id: RocketDesignId,
        rocket_name: String,
        build_cost: f64,
    },
    RetrofitComplete {
        order_id: ManufacturingOrderId,
        name: String,
    },
    StageRefurbished {
        order_id: ManufacturingOrderId,
        rocket_project_id: RocketProjectId,
        stage_name: String,
        flights: u32,
    },
}

impl ManufacturingOrder {
    /// Create an engine build order. `complexity` is the engine's *build*
    /// complexity (`EngineProject::build_complexity`, 26_TODO_SWEEP.md
    /// §4b), what the work is priced on.
    #[allow(clippy::too_many_arguments)] // constructor-style, callers read positionally with names at the call site
    pub fn new_engine(
        id: ManufacturingOrderId,
        source: EngineSource,
        engine_id: EngineId,
        engine_name: String,
        engine_mass_kg: f64,
        complexity: u32,
        preset: crate::engine_project::PropellantPreset,
        build_time_multiplier: f64,
        material_cost_multiplier: f64,
        prior_builds: u32,
        revision: u32,
        flaws: Vec<crate::flaw::Flaw>,
        improvements: Vec<crate::engine_project::EngineImprovement>,
        balance_cfg: &crate::balance_config::BalanceConfig,
    ) -> Self {
        let base_work = balance_cfg.work.engine_build_work(
            complexity, engine_mass_kg, balance_cfg.propellant_handling.multiplier(preset),
        ) * build_time_multiplier;
        let learning = balance_cfg.work.learning_curve_multiplier(prior_builds);
        let material_cost = resources::engine_material_cost(
            preset, engine_mass_kg, &balance_cfg.costs.resource_prices,
        ) * learning * material_cost_multiplier;
        ManufacturingOrder {
            id,
            order_type: ManufacturingOrderType::Engine {
                source,
                engine_id,
                engine_name,
                engine_mass_kg,
                complexity,
                revision,
                flaws,
                improvements,
                rocket_project_id: None,
            },
            work_completed: 0.0,
            work_required: base_work * learning,
            material_cost,
            labor_cost: 0.0,
            teams_assigned: 0,
            waiting_for_prerequisites: false,
            prior_builds,
        }
    }

    /// Tag an engine order as part of a specific rocket's build, so it
    /// inherits that rocket's priority. Standalone builds leave it unset.
    pub fn for_rocket(mut self, rp_id: RocketProjectId) -> Self {
        if let ManufacturingOrderType::Engine { rocket_project_id, .. } = &mut self.order_type {
            *rocket_project_id = Some(rp_id);
        }
        self
    }

    /// The rocket project whose priority this order should inherit, if
    /// any. Read live rather than snapshotted, so changing a rocket's
    /// priority takes effect on work already queued.
    pub fn parent_rocket(&self) -> Option<RocketProjectId> {
        match &self.order_type {
            ManufacturingOrderType::Engine { rocket_project_id, .. } => *rocket_project_id,
            ManufacturingOrderType::Stage { rocket_project_id, .. }
            | ManufacturingOrderType::RocketIntegration { rocket_project_id, .. } =>
                Some(*rocket_project_id),
            ManufacturingOrderType::Retrofit { rocket_project_id, .. } => *rocket_project_id,
            ManufacturingOrderType::Refurbish { rocket_project_id, .. } => Some(*rocket_project_id),
        }
    }

    /// Create a stage build order.
    #[allow(clippy::too_many_arguments)] // constructor-style, callers read positionally with names at the call site
    pub fn new_stage(
        id: ManufacturingOrderId,
        rocket_project_id: RocketProjectId,
        group_index: usize,
        stage_index: usize,
        stage_name: String,
        structural_mass_kg: f64,
        material: crate::structure::StructuralMaterial,
        fitted_material_cost: f64,
        prior_builds: u32,
        build_multiplier: f64,
        balance_cfg: &crate::balance_config::BalanceConfig,
    ) -> Self {
        let stage_total_mass = structural_mass_kg; // structural mass drives build work
        // The stage's own build refinement times the project's tech
        // build-time multiplier (27_ROCKET_IMPROVEMENTS.md §2.2).
        let base_work = balance_cfg.work.stage_build_work(stage_total_mass, material) * build_multiplier;
        let learning = balance_cfg.work.learning_curve_multiplier(prior_builds);
        // Assembly hardware follows the geometry, like the fittings; the
        // shield, legs and docking port are priced as fitted (`fitted_hardware_cost`).
        let material_cost = (resources::tank_material_cost(structural_mass_kg, material, &balance_cfg.costs.resource_prices)
            + resources::stage_assembly_cost(material.geometry_mass_kg(structural_mass_kg), &balance_cfg.costs)
            + fitted_material_cost) * learning;

        ManufacturingOrder {
            id,
            order_type: ManufacturingOrderType::Stage {
                engine_snapshot: None,
                rocket_project_id,
                group_index,
                stage_index,
                stage_name,
                structural_mass_kg,
                material,
            },
            work_completed: 0.0,
            work_required: base_work * learning,
            material_cost,
            labor_cost: 0.0,
            teams_assigned: 0,
            waiting_for_prerequisites: true, // wait for engines
            prior_builds,
        }
    }

    /// Create a rocket integration order.
    #[allow(clippy::too_many_arguments)] // constructor-style, callers read positionally with names at the call site
    pub fn new_integration(
        id: ManufacturingOrderId,
        rocket_project_id: RocketProjectId,
        design_id: RocketDesignId,
        rocket_name: String,
        total_stages: u32,
        dry_mass_kg: f64,
        prior_builds: u32,
        revision: u32,
        rocket_flaws: Vec<crate::flaw::Flaw>,
        balance_cfg: &crate::balance_config::BalanceConfig,
    ) -> Self {
        let base_work = balance_cfg.work.rocket_integration_work(total_stages);
        let learning = balance_cfg.work.learning_curve_multiplier(prior_builds);
        let material_cost = resources::rocket_integration_cost(dry_mass_kg, &balance_cfg.costs) * learning;

        ManufacturingOrder {
            id,
            order_type: ManufacturingOrderType::RocketIntegration {
                rocket_project_id,
                design_id,
                rocket_name,
                total_stages,
                revision,
                rocket_flaws,
                stage_engine_flaws: Vec::new(),
                stage_costs: Vec::new(),
                stage_flights: Vec::new(),
            },
            work_completed: 0.0,
            work_required: base_work * learning,
            material_cost,
            labor_cost: 0.0,
            teams_assigned: 0,
            waiting_for_prerequisites: true, // wait for all stages
            prior_builds,
        }
    }

    /// Display name for this order.
    pub fn display_name(&self) -> &str {
        match &self.order_type {
            ManufacturingOrderType::Engine { engine_name, .. } => engine_name,
            ManufacturingOrderType::Stage { stage_name, .. } => stage_name,
            ManufacturingOrderType::RocketIntegration { rocket_name, .. } => rocket_name,
            ManufacturingOrderType::Retrofit { name, .. } => name,
            ManufacturingOrderType::Refurbish { stage, .. } => &stage.stage_name,
        }
    }

    /// Type label for display.
    pub fn type_label(&self) -> &'static str {
        match &self.order_type {
            ManufacturingOrderType::Engine { .. } => "Engine",
            ManufacturingOrderType::Stage { .. } => "Stage",
            ManufacturingOrderType::RocketIntegration { .. } => "Integration",
            ManufacturingOrderType::Retrofit { .. } => "Retrofit",
            ManufacturingOrderType::Refurbish { .. } => "Refurbish",
        }
    }

    /// A refurbishment order (25_3_REUSE.md §2.5): a fraction of the
    /// stage's build work, more for a complex rocket and twice as much
    /// for a damaged unit, on the design's learning curve like a build;
    /// a fraction of the stage's own material cost in parts.
    pub fn new_refurbish(
        id: ManufacturingOrderId,
        stage: InventoryStage,
        stage_build_work: f64,
        stage_material_cost: f64,
        rocket_complexity: u32,
        prior_builds: u32,
        balance_cfg: &crate::balance_config::BalanceConfig,
    ) -> Self {
        let fb = &balance_cfg.flyback;
        let learning = balance_cfg.work.learning_curve_multiplier(prior_builds);
        let damage = match stage.condition {
            StageCondition::Damaged => fb.damaged_work_multiplier,
            StageCondition::Ready | StageCondition::Flown => 1.0,
        };
        let work_required = fb.refurbish_work_fraction * stage_build_work
            * (1.0 + fb.refurbish_complexity_factor * rocket_complexity as f64)
            * damage * learning;
        ManufacturingOrder {
            id,
            order_type: ManufacturingOrderType::Refurbish { rocket_project_id: stage.rocket_project_id, stage },
            work_completed: 0.0,
            work_required,
            material_cost: fb.refurbish_material_fraction * stage_material_cost * learning,
            labor_cost: 0.0,
            teams_assigned: 0,
            waiting_for_prerequisites: false,
            prior_builds,
        }
    }

    /// A retrofit order: `work_required` team-days to change
    /// `flaws_changed` flaws, a slice of the unit's build cost in parts.
    #[allow(clippy::too_many_arguments)] // constructor-style, like new_engine
    pub fn new_retrofit(
        id: ManufacturingOrderId,
        rocket_project_id: Option<RocketProjectId>,
        name: String,
        item: RetrofitItem,
        flaws_changed: u32,
        work_required: f64,
        build_cost: f64,
        balance_cfg: &crate::balance_config::BalanceConfig,
    ) -> Self {
        ManufacturingOrder {
            id,
            order_type: ManufacturingOrderType::Retrofit { rocket_project_id, name, item, flaws_changed },
            work_completed: 0.0,
            work_required,
            material_cost: build_cost * balance_cfg.costs.retrofit_material_fraction,
            labor_cost: 0.0,
            teams_assigned: 0,
            waiting_for_prerequisites: false,
            prior_builds: 0,
        }
    }

    /// Apply one day of manufacturing work. Returns true if completed.
    pub fn apply_daily_work(&mut self, costs: &crate::balance_config::CostsConfig) -> bool {
        if self.waiting_for_prerequisites || self.teams_assigned == 0 {
            return false;
        }
        let work = team::manufacturing_work_rate(self.teams_assigned);
        self.work_completed += work;
        // Attribute one team-day of salary per assigned team.
        let daily_salary = costs.daily_manufacturing_salary();
        self.labor_cost += self.teams_assigned as f64 * daily_salary;
        self.work_completed >= self.work_required
    }

    /// Progress as a fraction 0.0-1.0.
    pub fn progress(&self) -> f64 {
        if self.work_required <= 0.0 {
            return 1.0;
        }
        (self.work_completed / self.work_required).min(1.0)
    }
}

// ── Inventory ──

/// A built engine in inventory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryEngine {
    pub item_id: InventoryItemId,
    pub source: EngineSource,
    pub engine_id: EngineId,
    pub engine_name: String,
    /// Manufacturing cost of this engine.
    #[serde(default)]
    pub build_cost: f64,
    /// Revision of the engine project when this was built.
    #[serde(default)]
    pub revision: u32,
    /// Snapshot of flaws at build time.
    #[serde(default)]
    pub flaws: Vec<crate::flaw::Flaw>,
    /// Snapshot of actualized improvements at build time.
    #[serde(default)]
    pub improvements: Vec<crate::engine_project::EngineImprovement>,
}

/// A built stage in inventory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryStage {
    pub item_id: InventoryItemId,
    pub rocket_project_id: RocketProjectId,
    pub group_index: usize,
    pub stage_index: usize,
    pub stage_name: String,
    /// Manufacturing cost of this stage (including consumed engine costs).
    #[serde(default)]
    pub build_cost: f64,
    /// The flaws of the engines built into this stage.
    #[serde(default)]
    pub engine_snapshot: Option<StageEngineFlaws>,
    /// Times this unit has flown (25_3_REUSE.md §2.4): 0 for a new build.
    #[serde(default)]
    pub flights: u32,
    /// Whether it can be integrated as it is, or came back needing work.
    #[serde(default)]
    pub condition: StageCondition,
}

/// The state of a stage on the shelf (25_3_REUSE.md §2.4–2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StageCondition {
    /// New, or refurbished: integration takes it.
    #[default]
    Ready,
    /// Flown back and landed: refurbishment before it flies again.
    Flown,
    /// Flown back and landed hard: refurbishment, and more of it.
    Damaged,
}

impl StageCondition {
    pub fn word(self) -> &'static str {
        match self {
            StageCondition::Ready => "ready",
            StageCondition::Flown => "flown, awaiting refurbishment",
            StageCondition::Damaged => "damaged, awaiting refurbishment",
        }
    }
}

/// An integrated rocket ready for launch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryRocket {
    pub item_id: InventoryItemId,
    pub rocket_project_id: RocketProjectId,
    pub design_id: RocketDesignId,
    pub rocket_name: String,
    /// Total build cost (sum of all stage costs + integration cost).
    #[serde(default)]
    pub build_cost: f64,
    /// Revision of the rocket project when this was integrated.
    #[serde(default)]
    pub revision: u32,
    /// Snapshot of rocket project flaws at build time.
    #[serde(default)]
    pub rocket_flaws: Vec<crate::flaw::Flaw>,
    /// After a pad abort: the vehicle cannot launch before this date.
    #[serde(default)]
    pub grounded_until: Option<crate::calendar::GameDate>,
    /// The engine flaws built into each stage, in design order.
    #[serde(default)]
    pub stage_engine_flaws: Vec<StageEngineFlaws>,
    /// What each stage cost, in design order (group by group, stage by
    /// stage): what a flyback booster brings back with it
    /// (25_3_REUSE.md §2.4). Empty for rockets from before.
    #[serde(default)]
    pub stage_costs: Vec<f64>,
    /// How many times each stage had flown before this integration, in
    /// the same order; empty means none had.
    #[serde(default)]
    pub stage_flights: Vec<u32>,
}

impl InventoryRocket {
    /// What the stage at (`gi`, `si`) of `design` cost: recorded at
    /// integration, else the rocket's cost by the stage's share of the
    /// dry mass.
    pub fn stage_cost(&self, design: &crate::rocket::RocketDesign, gi: usize, si: usize) -> f64 {
        let flat: Vec<(usize, usize)> = design.stage_groups.iter().enumerate()
            .flat_map(|(g, group)| (0..group.len()).map(move |s| (g, s)))
            .collect();
        let k = flat.iter().position(|&p| p == (gi, si));
        if let Some(c) = k.and_then(|k| self.stage_costs.get(k)) {
            return *c;
        }
        self.build_cost * design.stage_dry_share(gi, si)
    }

    /// This unit as it leaves the ground, flying `design`, with what is
    /// known of each stage going along.
    pub fn instantiate(&self, design: &crate::rocket::RocketDesign, id: crate::rocket::RocketId, payload_kg: f64) -> crate::rocket::Rocket {
        let mut rocket = design.instantiate(id, payload_kg);
        for (gi, group) in rocket.stage_states.iter_mut().enumerate() {
            for (si, state) in group.iter_mut().enumerate() {
                state.build_cost = Some(self.stage_cost(design, gi, si));
                state.flights = self.stage_flights(design, gi, si);
            }
        }
        rocket
    }

    /// How many times the stage at `gi`, `si` had flown before this
    /// integration.
    pub fn stage_flights(&self, design: &crate::rocket::RocketDesign, gi: usize, si: usize) -> u32 {
        let k = design.stage_groups.iter().take(gi).map(|g| g.len()).sum::<usize>() + si;
        self.stage_flights.get(k).copied().unwrap_or(0)
    }
}

impl Manufacturing {
    /// Give what is built or being built of a rocket design its new
    /// name. A stage is called after its rocket: `Explorer S1`.
    pub(crate) fn rename_rocket(&mut self, id: RocketProjectId, old: &str, new: &str) {
        let stage = |name: &mut String| {
            if let Some(rest) = name.strip_prefix(old).filter(|rest| rest.starts_with(" S")) {
                *name = format!("{new}{rest}");
            }
        };
        for r in self.inventory.rockets.iter_mut().filter(|r| r.rocket_project_id == id) {
            r.rocket_name = new.into();
        }
        for s in self.inventory.stages.iter_mut().filter(|s| s.rocket_project_id == id) {
            stage(&mut s.stage_name);
        }
        for order in &mut self.orders {
            match &mut order.order_type {
                ManufacturingOrderType::Stage { rocket_project_id, stage_name, .. } if *rocket_project_id == id => stage(stage_name),
                ManufacturingOrderType::RocketIntegration { rocket_project_id, rocket_name, .. } if *rocket_project_id == id =>
                    *rocket_name = new.into(),
                ManufacturingOrderType::Retrofit { name, item: RetrofitItem::Rocket { rocket, .. }, .. } if rocket.rocket_project_id == id => {
                    *name = new.into();
                    rocket.rocket_name = new.into();
                }
                ManufacturingOrderType::Refurbish { rocket_project_id, stage: unit } if *rocket_project_id == id =>
                    stage(&mut unit.stage_name),
                _ => {}
            }
        }
    }
}

/// Inventory of manufactured items.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inventory {
    pub engines: Vec<InventoryEngine>,
    pub stages: Vec<InventoryStage>,
    pub rockets: Vec<InventoryRocket>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    pub fn new() -> Self {
        Inventory {
            engines: Vec::new(),
            stages: Vec::new(),
            rockets: Vec::new(),
        }
    }

    /// Count engines matching a given engine source.
    pub fn engine_count(&self, source: EngineSource) -> usize {
        self.engines.iter()
            .filter(|e| e.source == source)
            .count()
    }

    /// Count stages matching a rocket project, group, and stage index.
    pub fn stage_count(&self, rocket_project_id: RocketProjectId, group_index: usize, stage_index: usize) -> usize {
        self.stages.iter()
            .filter(|s| s.rocket_project_id == rocket_project_id
                && s.group_index == group_index
                && s.stage_index == stage_index
                && s.condition == StageCondition::Ready)
            .count()
    }

    /// Ready stages of a slot that have flown before: a build takes one
    /// of these rather than ordering a new stage (25_3_REUSE.md §2.5).
    pub fn ready_flown_stage_count(&self, rocket_project_id: RocketProjectId, group_index: usize, stage_index: usize) -> usize {
        self.stages.iter()
            .filter(|s| s.rocket_project_id == rocket_project_id
                && s.group_index == group_index
                && s.stage_index == stage_index
                && s.condition == StageCondition::Ready
                && s.flights > 0)
            .count()
    }

    /// Count integrated rockets for a given rocket project.
    pub fn rocket_count(&self, rocket_project_id: RocketProjectId) -> usize {
        self.rockets.iter()
            .filter(|r| r.rocket_project_id == rocket_project_id)
            .count()
    }

    /// Remove one engine matching the given source. Returns the removed item.
    pub fn take_engine(&mut self, source: EngineSource) -> Option<InventoryEngine> {
        let idx = self.engines.iter()
            .position(|e| e.source == source)?;
        Some(self.engines.remove(idx))
    }

    /// Remove one stage matching the given criteria. Returns the removed item.
    pub fn take_stage(&mut self, rocket_project_id: RocketProjectId, group_index: usize, stage_index: usize) -> Option<InventoryStage> {
        // A flown unit first: it is already paid for.
        let idx = self.stages.iter()
            .position(|s| s.rocket_project_id == rocket_project_id
                && s.group_index == group_index
                && s.stage_index == stage_index
                && s.condition == StageCondition::Ready)?;
        Some(self.stages.remove(idx))
    }

    /// Remove one rocket by item_id. Returns the removed item.
    pub fn take_rocket(&mut self, item_id: InventoryItemId) -> Option<InventoryRocket> {
        let idx = self.rockets.iter().position(|r| r.item_id == item_id)?;
        Some(self.rockets.remove(idx))
    }
}

// ── Manufacturing state ──

/// Top-level manufacturing state for a company.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manufacturing {
    pub orders: Vec<ManufacturingOrder>,
    pub inventory: Inventory,
    pub next_order_id: crate::id::IdAllocator<ManufacturingOrderId>,
    pub next_inventory_id: crate::id::IdAllocator<InventoryItemId>,
}

impl Default for Manufacturing {
    fn default() -> Self {
        Self::new()
    }
}

impl Manufacturing {
    pub fn new() -> Self {
        Manufacturing {
            orders: Vec::new(),
            inventory: Inventory::new(),
            next_order_id: crate::id::IdAllocator::starting_at(1),
            next_inventory_id: crate::id::IdAllocator::starting_at(1),
        }
    }

    /// Total manufacturing teams assigned across all orders.
    pub fn total_teams_assigned(&self) -> u32 {
        self.orders.iter().map(|o| o.teams_assigned).sum()
    }

    /// Add a team to an order. Returns true if successful.
    pub fn add_team_to_order(&mut self, order_index: usize, available_teams: u32) -> bool {
        if available_teams == 0 || order_index >= self.orders.len() {
            return false;
        }
        let order = &mut self.orders[order_index];
        if order.waiting_for_prerequisites {
            return false;
        }
        order.teams_assigned += 1;
        true
    }

    /// Remove a team from an order. Returns true if successful.
    pub fn remove_team_from_order(&mut self, order_index: usize) -> bool {
        if order_index >= self.orders.len() {
            return false;
        }
        let order = &mut self.orders[order_index];
        if order.teams_assigned == 0 {
            return false;
        }
        order.teams_assigned -= 1;
        true
    }

    /// Process one day of manufacturing work. Returns events.
    pub fn advance_day(&mut self, costs: &crate::balance_config::CostsConfig) -> Vec<ManufacturingEvent> {
        let mut events = Vec::new();

        // Process manufacturing orders
        let mut completed_indices = Vec::new();
        for (i, order) in self.orders.iter_mut().enumerate() {
            if order.apply_daily_work(costs) {
                completed_indices.push(i);
            }
        }

        // Handle completed orders (in reverse to preserve indices)
        for &i in completed_indices.iter().rev() {
            let order = self.orders.remove(i);
            let item_id = self.next_inventory_id.mint();

            // Inventory build_cost is the full attributed cost: this order's
            // accumulated material_cost (which already absorbed any consumed
            // children's full build_cost via try_unblock) plus this order's
            // own labor.
            let total_build_cost = order.material_cost + order.labor_cost;
            match &order.order_type {
                ManufacturingOrderType::Engine { source, engine_id, engine_name, revision, flaws, improvements, .. } => {
                    self.inventory.engines.push(InventoryEngine {
                        item_id,
                        source: *source,
                        engine_id: *engine_id,
                        engine_name: engine_name.clone(),
                        build_cost: total_build_cost,
                        revision: *revision,
                        flaws: flaws.clone(),
                        improvements: improvements.clone(),
                    });
                    events.push(ManufacturingEvent::EngineBuilt {
                        order_id: order.id,
                        engine_id: *engine_id,
                        engine_name: engine_name.clone(),
                        source: *source,
                        build_cost: total_build_cost,
                    });
                }
                ManufacturingOrderType::Stage { rocket_project_id, group_index, stage_index, stage_name, engine_snapshot, .. } => {
                    self.inventory.stages.push(InventoryStage {
                        item_id,
                        rocket_project_id: *rocket_project_id,
                        group_index: *group_index,
                        stage_index: *stage_index,
                        stage_name: stage_name.clone(),
                        build_cost: total_build_cost,
                        engine_snapshot: engine_snapshot.clone(),
                        flights: 0,
                        condition: StageCondition::Ready,
                    });
                    events.push(ManufacturingEvent::StageBuilt {
                        order_id: order.id,
                        rocket_project_id: *rocket_project_id,
                        stage_name: stage_name.clone(),
                    });
                }
                ManufacturingOrderType::RocketIntegration { rocket_project_id, design_id, rocket_name, revision, rocket_flaws, stage_engine_flaws, stage_costs, stage_flights, .. } => {
                    self.inventory.rockets.push(InventoryRocket {
                        item_id,
                        rocket_project_id: *rocket_project_id,
                        design_id: *design_id,
                        rocket_name: rocket_name.clone(),
                        build_cost: total_build_cost,
                        revision: *revision,
                        rocket_flaws: rocket_flaws.clone(),
                        grounded_until: None,
                        stage_engine_flaws: stage_engine_flaws.clone(),
                        stage_costs: stage_costs.clone(),
                        stage_flights: stage_flights.clone(),
                    });
                    events.push(ManufacturingEvent::RocketIntegrated {
                        order_id: order.id,
                        rocket_project_id: *rocket_project_id,
                        design_id: *design_id,
                        rocket_name: rocket_name.clone(),
                        build_cost: total_build_cost,
                    });
                }
                ManufacturingOrderType::Retrofit { name, item, .. } => {
                    // The unit keeps its item id and adds the retrofit's
                    // cost to what it cost to build.
                    match item.clone() {
                        RetrofitItem::Rocket { mut rocket, revision, rocket_flaws, stage_engine_flaws } => {
                            rocket.revision = revision;
                            rocket.rocket_flaws = rocket_flaws;
                            rocket.stage_engine_flaws = stage_engine_flaws;
                            rocket.build_cost += total_build_cost;
                            self.inventory.rockets.push(rocket);
                        }
                        RetrofitItem::Engine { mut engine, revision, flaws } => {
                            engine.revision = revision;
                            engine.flaws = flaws;
                            engine.build_cost += total_build_cost;
                            self.inventory.engines.push(engine);
                        }
                    }
                    events.push(ManufacturingEvent::RetrofitComplete { order_id: order.id, name: name.clone() });
                }
                ManufacturingOrderType::Refurbish { rocket_project_id, stage } => {
                    // Back on the shelf ready, its flights and engines its
                    // own. What it cost is what it cost to make it ready
                    // this time (25_3_REUSE.md §2.4): the next rocket
                    // integrated from it is priced at the other stages
                    // plus integration plus this refurbishment, not the
                    // booster's original build over again.
                    let mut stage = stage.clone();
                    stage.condition = StageCondition::Ready;
                    stage.build_cost = total_build_cost;
                    let (stage_name, flights) = (stage.stage_name.clone(), stage.flights);
                    self.inventory.stages.push(stage);
                    events.push(ManufacturingEvent::StageRefurbished {
                        order_id: order.id, rocket_project_id: *rocket_project_id, stage_name, flights,
                    });
                }
            }
        }

        // Try to unblock waiting orders
        self.try_unblock_orders();

        events
    }

    /// Check if waiting orders can now proceed (prerequisites in inventory).
    fn try_unblock_orders(&mut self) {
        for order in &mut self.orders {
            if !order.waiting_for_prerequisites {
                continue;
            }

            let can_unblock = match &order.order_type {
                ManufacturingOrderType::Engine { .. }
                | ManufacturingOrderType::Retrofit { .. }
                | ManufacturingOrderType::Refurbish { .. } => {
                    // Engines, retrofits and refurbishments have no prerequisites
                    true
                }
                ManufacturingOrderType::Stage { .. } => {
                    // Stages need engines — but we check this at the Company level
                    // since we need to know which engine project each stage uses.
                    // For now, stages are unblocked by the Company layer.
                    false // leave blocked, Company will unblock
                }
                ManufacturingOrderType::RocketIntegration { .. } => {
                    // Integration needs all stages — checked by Company layer
                    false // leave blocked, Company will unblock
                }
            };

            if can_unblock {
                order.waiting_for_prerequisites = false;
            }
        }
    }

    /// Count pending integration orders for a given rocket project.
    pub fn pending_integration_orders(&self, rocket_project_id: RocketProjectId) -> u32 {
        self.orders.iter()
            .filter(|o| matches!(&o.order_type, ManufacturingOrderType::RocketIntegration { rocket_project_id: id, .. } if *id == rocket_project_id))
            .count() as u32
    }

    /// Flown stages of one slot off the shelf for refurbishment: they
    /// come back ready, so a build need not order that stage.
    pub fn stages_in_refurbishment(&self, rocket_project_id: RocketProjectId, group_index: usize, stage_index: usize) -> usize {
        self.orders.iter()
            .filter(|o| matches!(&o.order_type,
                ManufacturingOrderType::Refurbish { stage, .. }
                if stage.rocket_project_id == rocket_project_id
                    && stage.group_index == group_index
                    && stage.stage_index == stage_index))
            .count()
    }

    /// Rockets of a project off the shelf for a retrofit: still stock,
    /// for the auto-build count.
    pub fn rockets_in_retrofit(&self, rocket_project_id: RocketProjectId) -> u32 {
        self.orders.iter()
            .filter(|o| matches!(&o.order_type,
                ManufacturingOrderType::Retrofit { item: RetrofitItem::Rocket { .. }, rocket_project_id: Some(id), .. }
                if *id == rocket_project_id))
            .count() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{bal};
    use crate::balance_config::CostsConfig;
    use crate::engine_project::EngineProjectId;

    fn test_source() -> EngineSource {
        EngineSource::PlayerDesign(EngineProjectId(1))
    }


    fn costs() -> CostsConfig {
        CostsConfig::default()
    }

    #[test]
    fn test_manufacturing_order_engine() {
        let order = ManufacturingOrder::new_engine(
            ManufacturingOrderId(1),
            test_source(),
            EngineId(1),
            "Merlin".into(),
            500.0,
            6,
            crate::engine_project::PropellantPreset::Kerolox, 1.0, 1.0,
            0,
            0, Vec::new(), Vec::new(),
            &bal(),
        );
        assert!(order.work_required > 0.0);
        assert!(order.material_cost > 0.0);
        assert!(!order.waiting_for_prerequisites);
    }

    #[test]
    fn test_manufacturing_order_stage() {
        let order = ManufacturingOrder::new_stage(
            ManufacturingOrderId(2),
            RocketProjectId(1),
            0, 0,
            "S1".into(),
            3000.0,
            crate::structure::StructuralMaterial::Aluminium, 0.0,
            0, 1.0,
            &bal(),
        );
        assert!(order.work_required > 0.0);
        assert!(order.material_cost > 0.0);
        assert!(order.waiting_for_prerequisites);
    }

    #[test]
    fn test_manufacturing_order_integration() {
        let order = ManufacturingOrder::new_integration(
            ManufacturingOrderId(3),
            RocketProjectId(1),
            RocketDesignId(1),
            "Falcon".into(),
            2,
            10_000.0,
            0,
            0, Vec::new(),
            &bal(),
        );
        assert!(order.work_required > 0.0);
        assert!(order.material_cost > 0.0);
        assert!(order.waiting_for_prerequisites);
    }

    #[test]
    fn test_learning_curve_reduces_cost() {
        let first = ManufacturingOrder::new_engine(
            ManufacturingOrderId(1), test_source(), EngineId(1),
            "Merlin".into(), 500.0, 6,
            crate::engine_project::PropellantPreset::Kerolox, 1.0, 1.0, 0,
            0, Vec::new(), Vec::new(),
            &bal(),
        );
        let tenth = ManufacturingOrder::new_engine(
            ManufacturingOrderId(2), test_source(), EngineId(2),
            "Merlin".into(), 500.0, 6,
            crate::engine_project::PropellantPreset::Kerolox, 1.0, 1.0, 10,
            0, Vec::new(), Vec::new(),
            &bal(),
        );
        assert!(tenth.work_required < first.work_required,
            "10th build work {} should be less than first {}", tenth.work_required, first.work_required);
        assert!(tenth.material_cost < first.material_cost,
            "10th build cost {} should be less than first {}", tenth.material_cost, first.material_cost);
    }

    #[test]
    fn test_engine_build_completes() {
        let mut mfg = Manufacturing::new();
        let id = mfg.next_order_id.mint();
        let mut order = ManufacturingOrder::new_engine(
            id, test_source(), EngineId(1),
            "Merlin".into(), 500.0, 6,
            crate::engine_project::PropellantPreset::Kerolox, 1.0, 1.0, 0,
            0, Vec::new(), Vec::new(),
            &bal(),
        );
        order.teams_assigned = 2;
        mfg.orders.push(order);

        let mut engine_built = false;
        for _ in 0..500 {
            let events = mfg.advance_day(&costs());
            for evt in &events {
                if matches!(evt, ManufacturingEvent::EngineBuilt { .. }) {
                    engine_built = true;
                }
            }
            if engine_built { break; }
        }

        assert!(engine_built, "Engine should have been built within 500 days");
        assert_eq!(mfg.inventory.engines.len(), 1);
        assert_eq!(mfg.inventory.engine_count(test_source()), 1);
    }

    #[test]
    fn test_inventory_take_engine() {
        let mut inv = Inventory::new();
        inv.engines.push(InventoryEngine {
            item_id: InventoryItemId(1),
            source: test_source(),
            engine_id: EngineId(1),
            engine_name: "Merlin".into(),
            build_cost: 0.0, revision: 0, flaws: Vec::new(), improvements: Vec::new(),
        });
        inv.engines.push(InventoryEngine {
            item_id: InventoryItemId(2),
            source: test_source(),
            engine_id: EngineId(2),
            engine_name: "Merlin".into(),
            build_cost: 0.0, revision: 0, flaws: Vec::new(), improvements: Vec::new(),
        });

        assert_eq!(inv.engine_count(test_source()), 2);
        let taken = inv.take_engine(test_source());
        assert!(taken.is_some());
        assert_eq!(inv.engine_count(test_source()), 1);
    }

    #[test]
    fn test_waiting_orders_dont_progress() {
        let mut mfg = Manufacturing::new();
        let id = mfg.next_order_id.mint();
        let mut order = ManufacturingOrder::new_stage(
            id, RocketProjectId(1), 0, 0, "S1".into(), 3000.0, crate::structure::StructuralMaterial::Aluminium, 0.0, 0, 1.0, &bal(),
        );
        order.teams_assigned = 2;
        mfg.orders.push(order);

        // Advance some days
        for _ in 0..10 {
            mfg.advance_day(&costs());
        }

        // Should have made no progress (waiting for prerequisites)
        assert_eq!(mfg.orders[0].work_completed, 0.0);
    }

    #[test]
    fn test_unblocked_orders_progress() {
        let mut mfg = Manufacturing::new();
        let id = mfg.next_order_id.mint();
        let mut order = ManufacturingOrder::new_stage(
            id, RocketProjectId(1), 0, 0, "S1".into(), 3000.0, crate::structure::StructuralMaterial::Aluminium, 0.0, 0, 1.0, &bal(),
        );
        order.teams_assigned = 2;
        order.waiting_for_prerequisites = false; // manually unblock
        mfg.orders.push(order);

        for _ in 0..10 {
            mfg.advance_day(&costs());
        }

        assert!(mfg.orders[0].work_completed > 0.0, "Should have made progress");
    }

    #[test]
    fn test_order_progress() {
        let mut order = ManufacturingOrder::new_engine(
            ManufacturingOrderId(1), test_source(), EngineId(1),
            "Merlin".into(), 500.0, 6,
            crate::engine_project::PropellantPreset::Kerolox, 1.0, 1.0, 0,
            0, Vec::new(), Vec::new(),
            &bal(),
        );
        assert!((order.progress() - 0.0).abs() < 0.001);

        order.work_completed = order.work_required / 2.0;
        assert!((order.progress() - 0.5).abs() < 0.001);

        order.work_completed = order.work_required;
        assert!((order.progress() - 1.0).abs() < 0.001);
    }
}
