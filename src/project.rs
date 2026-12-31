//! The R&D project: one workflow shared by engine, rocket and reactor
//! designs.
//!
//! A project takes a design through `Proposed → InDesign → Testing →
//! Revising` (and back to Testing), accruing team-days of work, growing
//! flaws when the design completes, discovering them and the odd
//! improvement in testing, and burning them down in revisions. All of
//! that is the same for every kind of design; what differs — which flaw
//! pool a design draws from, whether it can be improved and how an
//! improvement lands on it, how a technology deficiency hits its stats —
//! is expressed once per design type through [`Designable`].
//!
//! `DesignProject<D>` is the workflow; `EngineDesign`, `RocketDesign`
//! and `ReactorDesign` are the `D`s. The kind-specific constructors and
//! editors live next to their design (`engine_project.rs` etc.) as
//! inherent impls on the alias.

use std::fmt;
use std::hash::Hash;

use rand::Rng;
use rand::rngs::StdRng;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::balance_config::{BalanceConfig, FlawsConfig};
use crate::engine_project::EngineProjectId;
use crate::flaw::{self, Flaw, FlawDomain, FlawId};
use crate::reactor_project::ReactorProjectId;
use crate::rocket_project::RocketProjectId;
use crate::technology::{TechDeficiencyId, TechDeficiencyKind, TechnologyId};

/// Identity of an improvement within its project. Allocated from the
/// project's own `next_improvement_id`: an improvement never leaves the
/// project that discovered it, so the id only has to be unique there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ImprovementId(pub u64);

/// Whether a technology deficiency's stat effect is being put onto a
/// design (at design completion) or taken back off it (when a revision
/// solves the deficiency). The two are exact inverses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Apply,
    Revert,
}

/// The three kinds of design a project can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectKind {
    Engine,
    Rocket,
    Reactor,
}

impl ProjectKind {
    /// Capitalised noun for event text and pane headings.
    pub fn label(&self) -> &'static str {
        match self {
            ProjectKind::Engine => "Engine",
            ProjectKind::Rocket => "Rocket",
            ProjectKind::Reactor => "Reactor",
        }
    }

    /// Lower-case noun for mid-sentence use.
    pub fn noun(&self) -> &'static str {
        match self {
            ProjectKind::Engine => "engine",
            ProjectKind::Rocket => "rocket",
            ProjectKind::Reactor => "reactor",
        }
    }
}

/// Which project, across a company's three lists, by id.
///
/// Ids rather than list positions, so a reference held across a day
/// tick — a confirmation prompt left open, a queued action — can't act
/// on whatever row slid into that slot underneath it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjectRef {
    Engine(EngineProjectId),
    Rocket(RocketProjectId),
    Reactor(ReactorProjectId),
}

impl ProjectRef {
    pub fn kind(&self) -> ProjectKind {
        match self {
            ProjectRef::Engine(_) => ProjectKind::Engine,
            ProjectRef::Rocket(_) => ProjectKind::Rocket,
            ProjectRef::Reactor(_) => ProjectKind::Reactor,
        }
    }
}

/// What a revision has queued up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RevisionPlan {
    pub flaws: usize,
    pub improvements: usize,
    pub deficiencies: usize,
}

impl RevisionPlan {
    /// "Revising 2 flaw(s), 1 improvement(s)": flaws always, the other
    /// queues only when they hold something.
    pub fn describe(&self) -> String {
        let mut parts = vec![format!("{} flaw(s)", self.flaws)];
        if self.improvements > 0 {
            parts.push(format!("{} improvement(s)", self.improvements));
        }
        if self.deficiencies > 0 {
            parts.push(format!("{} deficiency(ies)", self.deficiencies));
        }
        format!("Revising {}", parts.join(", "))
    }
}

/// Where a project is in its workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DesignStatus {
    /// Tentative — sketched inside an in-progress designer session but
    /// not yet committed. Accrues no work and is hidden from the panes.
    /// Promoted to `InDesign` when the session is finalised; deleted if
    /// it is cancelled. Rockets never construct this today; it is the
    /// hook if rocket drafts ever work like engine drafts.
    Proposed { work_required: f64 },
    InDesign { work_completed: f64, work_required: f64 },
    Testing { work_completed: f64 },
    /// Working through discovered flaws, then pending improvements, then
    /// unsolved tech deficiencies, at a fixed cost each. Queues hold ids,
    /// not vec positions, so removing a flaw mid-revision can't shift
    /// what the rest of the queue points at.
    Revising {
        remaining_flaw_ids: Vec<FlawId>,
        #[serde(default)]
        remaining_improvement_ids: Vec<ImprovementId>,
        #[serde(default)]
        remaining_tech_deficiency_ids: Vec<TechDeficiencyId>,
        work_completed: f64,
    },
}

impl DesignStatus {
    /// Short phase name for status lines, editors and reports.
    pub fn label(&self) -> &'static str {
        match self {
            DesignStatus::Proposed { .. } => "Proposed",
            DesignStatus::InDesign { .. } => "In Design",
            DesignStatus::Testing { .. } => "Testing",
            DesignStatus::Revising { .. } => "Revising",
        }
    }
}

/// A potential improvement found in testing, actualised by a revision.
/// `K` says what it improves — Isp/mass/thrust on an engine, power/mass
/// on a reactor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Improvement<K> {
    pub id: ImprovementId,
    pub description: String,
    pub kind: K,
    /// Whether this improvement has been actualized via revision.
    pub actualized: bool,
    /// Whether a revision may actualise it. Improvements are accepted as
    /// found; an uprate (21_ENGINES.md step 7) waits for the player,
    /// since it risks new flaws.
    #[serde(default = "accepted_default")]
    pub accepted: bool,
}

fn accepted_default() -> bool {
    true
}

/// Spec for designs whose project carries no parameters beyond the
/// design itself. Flattens to nothing in a save.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoSpec {}

/// What one day of work on a project produced. The company's research
/// tick turns these into `GameEvent`s.
#[derive(Debug, Clone)]
pub enum WorkEvent {
    DesignComplete,
    TestingCycleComplete,
    FlawDiscovered { flaw_description: String, found_by: flaw::FoundBy },
    ImprovementDiscovered { description: String },
    ImprovementActualized { description: String },
    RevisionComplete,
    /// A tech deficiency revision was attempted — the game state
    /// resolves it against the technology table.
    TechDeficiencyAttempted { deficiency_id: TechDeficiencyId },
}

/// What a design has to say about itself for the shared workflow to run
/// on it. Where the per-kind character lives: flaw pool and prevalence,
/// improvements, technology.
pub trait Designable: Clone + fmt::Debug {
    /// The project id type for this kind.
    type Id: Copy + Eq + Hash + fmt::Debug + Serialize + DeserializeOwned;
    /// Player choices the project keeps beside the design so the design
    /// can be re-derived (engine: preset and scale). [`NoSpec`] if none.
    type Spec: Clone + fmt::Debug + Serialize + DeserializeOwned;
    /// What an improvement changes on this design.
    type ImprovementKind: Clone + fmt::Debug + fmt::Display + Serialize + DeserializeOwned;

    const KIND: ProjectKind;

    /// Wrap this kind's id as a `ProjectRef`.
    fn project_ref(id: Self::Id) -> ProjectRef;

    fn name(&self) -> &str;

    /// Which description pools flaws are worded from, and whether the
    /// design can have endurance flaws.
    fn flaw_domain(&self) -> FlawDomain;

    /// How many stage groups a rocket flaw can live on; zero for
    /// designs whose flaws are not pinned to a stage.
    fn flaw_stage_groups(&self) -> usize {
        0
    }

    /// What the design has for its flaws to be worded about
    /// (`flaw::Feature`); entries that need more are never drawn.
    fn flaw_features(&self) -> Vec<flaw::Feature> {
        Vec::new()
    }

    /// The complexity the flaw count is drawn from when the design
    /// completes. Engines fold in the propellants' problem factors;
    /// rockets and reactors use the project's stored complexity.
    fn flaw_complexity(&self, spec: &Self::Spec, project_complexity: u32, balance_cfg: &BalanceConfig) -> u32;

    /// The complexity a second count of flaws — on the way down — is
    /// drawn from (25_2_EDL_CORE.md §2.2): a rocket's EDL items; nothing
    /// for the rest.
    fn edl_flaw_complexity(&self, _balance_cfg: &BalanceConfig) -> u32 {
        0
    }

    /// The complexity a flyback booster's flaws are drawn from
    /// (25_3_REUSE.md §2.7); nothing for a design without one.
    fn booster_flaw_complexity(&self, _balance_cfg: &BalanceConfig) -> u32 {
        0
    }

    /// The complexity a docking port's flaws are drawn from
    /// (28_2_DOCKING_AND_CARGO.md §2); nothing for a design without one.
    fn rendezvous_flaw_complexity(&self, _balance_cfg: &BalanceConfig) -> u32 {
        0
    }

    /// Per-testing-cycle chance of finding an improvement, before the
    /// decay for improvements already found. `None` = this kind has no
    /// improvements and draws no roll.
    fn improvement_chance(cfg: &FlawsConfig) -> Option<f64>;

    /// Roll one improvement. Only called when `improvement_chance` is
    /// `Some`.
    fn roll_improvement(
        &self, rng: &mut StdRng, id: ImprovementId, balance_cfg: &BalanceConfig,
    ) -> Improvement<Self::ImprovementKind>;

    /// Land an actualised improvement on the design's stats.
    fn apply_improvement(&mut self, kind: &Self::ImprovementKind);

    /// Roll a tier-2 uprate (21_ENGINES.md step 7). Only engines have
    /// them; the project decides when one is due.
    fn roll_uprate(
        &self, _rng: &mut StdRng, _id: ImprovementId, _balance_cfg: &BalanceConfig,
    ) -> Option<Improvement<Self::ImprovementKind>> {
        None
    }

    /// What actualising `kind` risks and changes beyond the design's
    /// stats: `(flaw_rolls, flaw_chance, build_time_divisor)`. Plain
    /// improvements risk nothing.
    fn improvement_side_effects(_kind: &Self::ImprovementKind) -> (u32, f64, f64) {
        (0, 0.0, 1.0)
    }

    /// Whether `kind` is a tier-2 uprate rather than an improvement.
    fn is_uprate(_kind: &Self::ImprovementKind) -> bool {
        false
    }

    /// Apply or revert one technology deficiency's stat effect.
    /// Complexity penalties are handled by the project, not here.
    fn apply_deficiency(&mut self, kind: &TechDeficiencyKind, dir: Direction);
}

/// Accept both shapes of a project's technologies: the old single
/// `technology_id` (an id or null) and the current list.
fn de_technology_ids<'de, D>(d: D) -> Result<Vec<TechnologyId>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Many(Vec<TechnologyId>),
        One(Option<TechnologyId>),
    }
    Ok(match Either::deserialize(d)? {
        Either::Many(ids) => ids,
        Either::One(id) => id.into_iter().collect(),
    })
}

/// Every flaw of a newly completed design: its own count, then one for
/// each thing it has that brings flaws of its own.
pub fn draw_flaws<D: Designable>(
    design: &D, spec: &D::Spec, project_complexity: u32,
    rng: &mut StdRng, next_flaw_id: &mut crate::id::IdAllocator<flaw::FlawId>, balance_cfg: &BalanceConfig,
) -> Vec<Flaw> {
    let (domain, groups, features) = (design.flaw_domain(), design.flaw_stage_groups(), design.flaw_features());
    let cfg = &balance_cfg.flaws;
    let mut flaws = flaw::generate_flaws(
        domain, design.flaw_complexity(spec, project_complexity, balance_cfg), design.edl_flaw_complexity(balance_cfg),
        groups, &features, rng, next_flaw_id, cfg,
    );
    flaws.extend(flaw::generate_booster_flaws(
        domain, design.booster_flaw_complexity(balance_cfg), groups, &features, rng, next_flaw_id, cfg,
    ));
    flaws.extend(flaw::generate_rendezvous_flaws(
        domain, design.rendezvous_flaw_complexity(balance_cfg), groups, &features, rng, next_flaw_id, cfg,
    ));
    flaws
}

/// A design and its workflow state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(bound = "D: Designable + Serialize + DeserializeOwned")]
pub struct DesignProject<D: Designable> {
    pub project_id: D::Id,
    pub design: D,
    /// Kind-specific parameters, flattened so the save layout is the
    /// same as when they were plain fields.
    #[serde(flatten)]
    pub spec: D::Spec,
    pub status: DesignStatus,
    pub flaws: Vec<Flaw>,
    /// Revisions completed. Stamped onto build orders and inventory
    /// units, which read as behind once it passes theirs.
    pub revision: u32,
    pub teams_assigned: u32,
    pub complexity: u32,
    /// Cumulative engineering salary spent on this project (NRE).
    #[serde(default)]
    pub nre_cost: f64,
    /// Whether the design has drawn its flaws: set when its design work
    /// first completes. A rework after a modification keeps what it has
    /// (the modification rolled its own, per change) rather than drawing
    /// afresh — which used to forget every flaw found so far.
    #[serde(default)]
    pub flaws_drawn: bool,
    /// The project this one was made from as a variant
    /// (26_1_VARIANTS.md): a rocket's family link, for the shared pool
    /// of hidden flaws. `None` on every other project.
    #[serde(default)]
    pub variant_of: Option<D::Id>,
    /// Improvements discovered during testing. Pending ones need a
    /// revision to actualize.
    #[serde(default)]
    pub improvements: Vec<Improvement<D::ImprovementKind>>,
    /// Allocator for `ImprovementId` on this project.
    #[serde(default)]
    pub next_improvement_id: crate::id::IdAllocator<ImprovementId>,
    /// Cumulative work spent in testing (persists across revisions).
    #[serde(default)]
    pub cumulative_testing_work: f64,
    /// IDs of unsolved tech deficiencies on this design (references
    /// `Technology.deficiencies`).
    #[serde(default)]
    pub tech_deficiency_ids: Vec<TechDeficiencyId>,
    /// The experimental technologies this design is on — a methalox
    /// staged-combustion engine is on two — whose unsolved deficiencies
    /// it inherits when its design completes (23_DEFICIENCIES.md §4.3).
    /// Saves before the list held one `technology_id` or none.
    #[serde(default, alias = "technology_id", deserialize_with = "de_technology_ids")]
    pub technology_ids: Vec<TechnologyId>,
    /// Multiplier on the work to build one unit of this design: 1 unless
    /// an unsolved `TechDeficiencyKind::BuildTimePenalty` stretches it
    /// (hand-finished parts, a low-yield process). Build orders and the
    /// build-cost estimate both read it, so labour cost follows.
    #[serde(default = "crate::project::unit_multiplier")]
    pub build_time_multiplier: f64,
    /// Multiplier on the bill of materials of one unit: 1 unless an
    /// unsolved `TechDeficiencyKind::MaterialCostPenalty` raises it.
    /// Build orders and the build-cost estimate both read it.
    #[serde(default = "crate::project::unit_multiplier")]
    pub material_cost_multiplier: f64,
    /// Added to every discovery exponent this project rolls at, flight
    /// reviews included: 0 unless an unsolved
    /// `TechDeficiencyKind::HardToTest` says its flaws hide longer.
    #[serde(default)]
    pub test_difficulty: u32,
    /// An open flight review: what the last flight exercised, and how
    /// many testing cycles still roll those flaws at the review
    /// exponent (22_FLAWS.md §3.2).
    #[serde(default)]
    pub flight_review: Option<flaw::FlightReview>,
    /// Testing cycles completed in a row without finding a flaw, reset
    /// by a discovery or a revision: the measure a prudent programme
    /// launches on ("three quiet cycles on everything").
    #[serde(default)]
    pub quiet_cycles: u32,
    /// Launches this design has flown on the company's rockets: the
    /// flight heritage an uprate needs (21_ENGINES.md step 7). On a
    /// rocket, the units launched, which number them
    /// (29_SPACECRAFT_UI.md §2).
    #[serde(default)]
    pub flights: u32,
    /// What a rocket design has done without a fault: how long its next
    /// launch or landing plays for (30_ANIMATIONS.md §6.2).
    #[serde(default)]
    pub clean_runs: crate::scene::CleanRuns,
    /// Automatically start a revision as soon as testing discovers a
    /// flaw. Default on: for a project you aren't yet mass-producing,
    /// revising promptly is what you'd do anyway. Turn it off on a
    /// design with a production run going — a revision bumps
    /// `revision`, which flows onto build orders and inventory and so
    /// partially resets the learning curve.
    #[serde(default = "crate::flaw::auto_revise_default")]
    pub auto_revise: bool,
    /// Order a retrofit for any built unit of this design that falls
    /// behind its flaws (22_FLAWS.md §3.5). On by default, like
    /// `auto_revise`; off lets a player fly a stale unit or save the
    /// manufacturing time.
    #[serde(default = "crate::flaw::auto_revise_default")]
    pub auto_retrofit: bool,
    /// Retired by the player — hidden from its pane and from pickers,
    /// but still present so every id that refers to it keeps resolving
    /// (stages of rocket designs, inventory, cost history, flights).
    /// Deleting the project outright would dangle all of those.
    #[serde(default)]
    pub retired: bool,
}

impl<D: Designable> DesignProject<D> {
    /// A fresh project entering `InDesign` with nothing done yet.
    pub fn new_in_design(
        project_id: D::Id,
        design: D,
        spec: D::Spec,
        complexity: u32,
        work_required: f64,
        technology_ids: Vec<TechnologyId>,
    ) -> Self {
        DesignProject {
            project_id,
            design,
            spec,
            status: DesignStatus::InDesign { work_completed: 0.0, work_required },
            flaws: Vec::new(),
            flight_review: None,
            quiet_cycles: 0,
            revision: 0,
            teams_assigned: 0,
            complexity,
            nre_cost: 0.0,
            flaws_drawn: false,
            variant_of: None,
            improvements: Vec::new(),
            next_improvement_id: crate::id::IdAllocator::default(),
            cumulative_testing_work: 0.0,
            tech_deficiency_ids: Vec::new(),
            technology_ids,
            build_time_multiplier: 1.0,
            material_cost_multiplier: 1.0,
            test_difficulty: 0,
            flights: 0,
            clean_runs: Default::default(),
            auto_revise: crate::flaw::auto_revise_default(),
            auto_retrofit: crate::flaw::auto_revise_default(),
            retired: false,
        }
    }

    pub fn kind(&self) -> ProjectKind {
        D::KIND
    }

    pub fn is_proposed(&self) -> bool {
        matches!(self.status, DesignStatus::Proposed { .. })
    }

    /// Promote a `Proposed` project to `InDesign` with no work completed.
    /// No-op otherwise. Called when the parent designer session commits.
    pub fn promote_to_in_design(&mut self) {
        if let DesignStatus::Proposed { work_required } = self.status {
            self.status = DesignStatus::InDesign { work_completed: 0.0, work_required };
        }
    }

    /// After an edit changed `work_required`: store it, and clamp any
    /// progress so a now-cheaper design can't read as over-complete.
    /// Editors don't open on Testing, and Revising carries a fixed
    /// per-item cost rather than a total, so both keep their progress.
    pub fn clamp_work_after_edit(&mut self, work_required: f64) {
        match &mut self.status {
            DesignStatus::Proposed { work_required: wr } => *wr = work_required,
            DesignStatus::InDesign { work_completed, work_required: wr } => {
                *wr = work_required;
                if *work_completed > *wr {
                    *work_completed = *wr;
                }
            }
            DesignStatus::Testing { .. } | DesignStatus::Revising { .. } => {}
        }
    }

    /// Apply one day of work. Returns what it produced.
    ///
    /// Design completion generates the design's flaws. Each completed
    /// testing cycle rolls flaw discoveries and, for kinds that have
    /// them, one improvement roll (decaying with improvements already
    /// found — the low-hanging fruit runs out). Revision removes queued
    /// flaws, actualises queued improvements, and reports each queued
    /// tech-deficiency attempt for the game state to resolve, in that
    /// order and at `flaw_revision_work` each; when the queues are
    /// empty the project returns to Testing with its leftover progress.
    pub fn apply_daily_work(
        &mut self,
        rng: &mut StdRng,
        next_flaw_id: &mut crate::id::IdAllocator<crate::flaw::FlawId>,
        balance_cfg: &BalanceConfig,
        world_seed: u64,
    ) -> Vec<WorkEvent> {
        if self.teams_assigned == 0 {
            return Vec::new();
        }
        let work = crate::team::effective_work_rate(self.teams_assigned);
        let mut events = Vec::new();

        match &mut self.status {
            DesignStatus::Proposed { .. } => {
                // Tentative until the parent designer commits.
            }
            DesignStatus::InDesign { work_completed, work_required } => {
                *work_completed += work;
                if *work_completed >= *work_required {
                    // A rework after a modification keeps what it has: the
                    // modification rolled its own flaws, per change.
                    if !self.flaws_drawn {
                        self.flaws = draw_flaws(&self.design, &self.spec, self.complexity, rng, next_flaw_id, balance_cfg);
                        self.flaws_drawn = true;
                    }
                    self.status = DesignStatus::Testing { work_completed: 0.0 };
                    events.push(WorkEvent::DesignComplete);
                }
            }
            DesignStatus::Testing { work_completed } => {
                *work_completed += work;
                self.cumulative_testing_work += work;
                while *work_completed >= balance_cfg.work.testing_cycle_work {
                    *work_completed -= balance_cfg.work.testing_cycle_work;
                    let review = self.flight_review.clone();
                    let groups = self.design.flaw_stage_groups();
                    let test_difficulty = self.test_difficulty;
                    let discovered = flaw::roll_discoveries_with_rng(&mut self.flaws, rng, |f| {
                        Self::discovery_exponent_for(f, review.as_ref(), groups, test_difficulty, &balance_cfg.flaws)
                    });
                    // The review is spent cycle by cycle, whether or not
                    // a cycle finds anything.
                    if let Some(r) = &mut self.flight_review {
                        r.cycles_left = r.cycles_left.saturating_sub(1);
                        if r.cycles_left == 0 {
                            self.flight_review = None;
                        }
                    }
                    if discovered.is_empty() {
                        self.quiet_cycles += 1;
                    } else {
                        self.quiet_cycles = 0;
                    }
                    for idx in discovered {
                        let reviewed = review.as_ref().is_some_and(|r| r.covers(&self.flaws[idx], groups));
                        events.push(WorkEvent::FlawDiscovered {
                            flaw_description: self.flaws[idx].description.clone(),
                            found_by: if reviewed { flaw::FoundBy::FlightReview } else { flaw::FoundBy::GroundTest },
                        });
                    }
                    if let Some(base_chance) = D::improvement_chance(&balance_cfg.flaws) {
                        // Decays with improvements found; uprates are a
                        // different vein and don't count.
                        let found = self.improvements.iter().filter(|i| !D::is_uprate(&i.kind)).count();
                        let chance = base_chance
                            * balance_cfg.flaws.improvement_decay.powi(found as i32);
                        if rng.gen::<f64>() < chance {
                            let id = self.next_improvement_id.mint();
                            let improvement = self.design.roll_improvement(rng, id, balance_cfg);
                            events.push(WorkEvent::ImprovementDiscovered {
                                description: format!("{}: {}", improvement.description, improvement.kind),
                            });
                            self.improvements.push(improvement);
                        }
                    }
                    // A tier-2 uprate once the engine has a testing record and
                    // flight heritage, one on offer at a time. Drawn from its
                    // own world stream, keyed by project and cycle, so an
                    // engine qualifying leaves the contingent stream alone.
                    let cycles = (self.cumulative_testing_work / balance_cfg.work.testing_cycle_work) as u32;
                    let up = &balance_cfg.uprates;
                    let offered = self.improvements.iter().any(|i| !i.accepted && !i.actualized);
                    // Each uprate already rolled makes the next rarer
                    // (26_TODO_SWEEP.md §3).
                    let rolled = self.improvements.iter().filter(|i| D::is_uprate(&i.kind)).count();
                    let project_key = format!("{:?}", self.project_id);
                    let mut uprng = crate::seed::world_query_for(
                        world_seed, crate::seed::WorldQuery::Uprate { project: &project_key, cycle: cycles },
                    );
                    if cycles >= up.min_testing_cycles && self.flights >= up.min_flights && !offered
                        && uprng.gen::<f64>() < up.chance_after(rolled)
                    {
                        let id = self.next_improvement_id.mint();
                        if let Some(uprate) = self.design.roll_uprate(&mut uprng, id, balance_cfg) {
                            events.push(WorkEvent::ImprovementDiscovered {
                                description: format!("{}: {}", uprate.description, uprate.kind),
                            });
                            self.improvements.push(uprate);
                        }
                    }
                    events.push(WorkEvent::TestingCycleComplete);
                }
            }
            DesignStatus::Revising {
                remaining_flaw_ids,
                remaining_improvement_ids,
                remaining_tech_deficiency_ids,
                work_completed,
            } => {
                *work_completed += work;
                let cost = balance_cfg.work.flaw_revision_work;
                // Flaws first.
                while *work_completed >= cost && !remaining_flaw_ids.is_empty() {
                    *work_completed -= cost;
                    let fid = remaining_flaw_ids.remove(0);
                    self.flaws.retain(|f| f.id != fid);
                    events.push(WorkEvent::RevisionComplete);
                }
                // Then actualise improvements.
                while *work_completed >= cost && !remaining_improvement_ids.is_empty() {
                    *work_completed -= cost;
                    let iid = remaining_improvement_ids.remove(0);
                    if let Some(imp) = self.improvements.iter_mut().find(|imp| imp.id == iid) {
                        imp.actualized = true;
                        self.design.apply_improvement(&imp.kind);
                        events.push(WorkEvent::ImprovementActualized {
                            description: format!("{}: {}", imp.description, imp.kind),
                        });
                        // An uprate's risk: each roll may leave a new hidden
                        // flaw for testing to find; a production uprate also
                        // shortens every later build.
                        let (rolls, chance, divisor) = D::improvement_side_effects(&imp.kind);
                        self.build_time_multiplier /= divisor;
                        let project_key = format!("{:?}", self.project_id);
                        let mut frng = crate::seed::world_query_for(
                            world_seed,
                            crate::seed::WorldQuery::UprateFlaws { project: &project_key, improvement: imp.id.0 },
                        );
                        for _ in 0..rolls {
                            if frng.gen::<f64>() < chance {
                                let domain = self.design.flaw_domain();
                                let trigger = match domain.endurance_fraction(&balance_cfg.flaws) {
                                    Some(fraction) if frng.gen::<f64>() < fraction => crate::flaw::FlawTrigger::PerDay,
                                    _ => crate::flaw::FlawTrigger::PerFlight,
                                };
                                self.flaws.push(crate::flaw::generate_single_flaw(
                                    domain, next_flaw_id.mint(), trigger, self.design.flaw_stage_groups(),
                                    &self.design.flaw_features(), &mut frng, &balance_cfg.flaws,
                                ));
                            }
                        }
                    }
                }
                // Then attempt tech deficiency fixes (resolved by the game state).
                while *work_completed >= cost && !remaining_tech_deficiency_ids.is_empty() {
                    *work_completed -= cost;
                    let def_id = remaining_tech_deficiency_ids.remove(0);
                    events.push(WorkEvent::TechDeficiencyAttempted { deficiency_id: def_id });
                }
                if remaining_flaw_ids.is_empty()
                    && remaining_improvement_ids.is_empty()
                    && remaining_tech_deficiency_ids.is_empty()
                {
                    // The revision counts once it is all in: a unit
                    // built or retrofitted while it was in work is
                    // stamped with the revision before, so it reads as
                    // behind once this one lands and gets the fixes.
                    // Counting at the start stamped the new number on
                    // snapshots that still carried the flaw.
                    self.revision += 1;
                    let leftover = *work_completed;
                    self.status = DesignStatus::Testing { work_completed: leftover };
                }
            }
        }

        events
    }

    /// Improvements taken in that risked new flaws: the uprates.
    pub fn risky_improvements(&self) -> usize {
        self.improvements.iter()
            .filter(|i| i.actualized && D::improvement_side_effects(&i.kind).0 > 0)
            .count()
    }

    /// Start revising every discovered flaw, pending improvement and
    /// unsolved tech deficiency. Testing-only; false if not in Testing
    /// or there is nothing to revise. `revision` counts up when the
    /// work completes, not here.
    pub fn start_revision(&mut self) -> bool {
        if !matches!(self.status, DesignStatus::Testing { .. }) {
            return false;
        }
        let flaw_ids: Vec<FlawId> = self.flaws.iter()
            .filter(|f| f.discovered)
            .map(|f| f.id)
            .collect();
        let improvement_ids: Vec<ImprovementId> = self.improvements.iter()
            .filter(|imp| !imp.actualized && imp.accepted)
            .map(|imp| imp.id)
            .collect();
        let tech_def_ids = self.tech_deficiency_ids.clone();
        if flaw_ids.is_empty() && improvement_ids.is_empty() && tech_def_ids.is_empty() {
            return false;
        }
        self.quiet_cycles = 0;
        self.status = DesignStatus::Revising {
            remaining_flaw_ids: flaw_ids,
            remaining_improvement_ids: improvement_ids,
            remaining_tech_deficiency_ids: tech_def_ids,
            work_completed: 0.0,
        };
        true
    }

    /// What the current revision still has queued, if revising.
    pub fn revision_plan(&self) -> Option<RevisionPlan> {
        match &self.status {
            DesignStatus::Revising {
                remaining_flaw_ids, remaining_improvement_ids, remaining_tech_deficiency_ids, ..
            } => Some(RevisionPlan {
                flaws: remaining_flaw_ids.len(),
                improvements: remaining_improvement_ids.len(),
                deficiencies: remaining_tech_deficiency_ids.len(),
            }),
            _ => None,
        }
    }

    /// The discovery exponent a testing cycle rolls `flaw` at: the
    /// flight-review exponent while an open review covers it, else its
    /// exposure class's (plus `edl_discovery_penalty` for a flaw on the
    /// way down and `booster_discovery_penalty` for one on a booster's
    /// way back, which the ground sees dimly) — plus the project's
    /// `test_difficulty`, a hard-to-test technology's flaws hiding
    /// longer either way.
    pub fn discovery_exponent_for(
        flaw: &Flaw, review: Option<&flaw::FlightReview>, stage_groups: usize, test_difficulty: u32, cfg: &FlawsConfig,
    ) -> f64 {
        let base = match review {
            Some(r) if r.covers(flaw, stage_groups) => cfg.discovery_exponent_flight_review,
            _ => cfg.discovery_exponent(flaw.exposure)
                + if flaw.phase.is_edl() { cfg.edl_discovery_penalty } else { 0.0 }
                + if flaw.is_booster_return(stage_groups) { cfg.booster_discovery_penalty } else { 0.0 },
        };
        base + test_difficulty as f64
    }

    /// A flight just ended: for the next `cfg.flight_review_cycles`
    /// testing cycles, the flaws it exercised roll at the review
    /// exponent. A newer flight replaces an older review.
    pub fn open_flight_review(&mut self, exercised: Vec<(flaw::FlawPhase, usize)>, endurance: bool, cfg: &FlawsConfig) {
        if cfg.flight_review_cycles == 0 || (exercised.is_empty() && !endurance) {
            return;
        }
        self.flight_review = Some(flaw::FlightReview {
            cycles_left: cfg.flight_review_cycles, exercised, endurance,
        });
    }

    /// One more thing a craft already out there showed: added to the
    /// review its flight opened, or a review of its own.
    pub fn add_to_flight_review(&mut self, exercised: (flaw::FlawPhase, usize), cfg: &FlawsConfig) {
        match &mut self.flight_review {
            Some(review) => review.exercised.push(exercised),
            None => self.open_flight_review(vec![exercised], false, cfg),
        }
    }

    /// Number of discovered flaws.
    pub fn discovered_flaw_count(&self) -> usize {
        self.flaws.iter().filter(|f| f.discovered).count()
    }

    /// Total number of flaws, hidden ones included (for tests and reports).
    pub fn total_flaw_count(&self) -> usize {
        self.flaws.len()
    }

    /// Improvements found but not yet actualised (offered uprates
    /// included).
    pub fn pending_improvement_count(&self) -> usize {
        self.improvements.iter().filter(|imp| !imp.actualized).count()
    }

    /// Uprates on offer: found, not yet accepted.
    pub fn offered_uprates(&self) -> impl Iterator<Item = &Improvement<D::ImprovementKind>> {
        self.improvements.iter().filter(|imp| !imp.accepted && !imp.actualized)
    }

    /// Accept every uprate on offer, so the next revision actualises
    /// them (and rolls their flaws). Returns how many.
    pub fn accept_uprates(&mut self) -> usize {
        let mut n = 0;
        for imp in self.improvements.iter_mut().filter(|imp| !imp.accepted && !imp.actualized) {
            imp.accepted = true;
            n += 1;
        }
        n
    }

    /// Testing cycles run so far.
    pub fn testing_cycles(&self, balance_cfg: &BalanceConfig) -> u32 {
        (self.cumulative_testing_work / balance_cfg.work.testing_cycle_work) as u32
    }

    /// What the stand is expected to have found of a design like this
    /// after the cycles run, as a share of flight risk
    /// (`FlawsConfig::expected_coverage`).
    pub fn testing_coverage(&self, balance_cfg: &BalanceConfig) -> f64 {
        balance_cfg.flaws.expected_coverage(self.design.flaw_domain(), self.testing_cycles(balance_cfg))
    }

    /// Testing level, cut on expected coverage rather than cycles, so
    /// the words mean the same for every design: ten cycles find half
    /// an engine's flight risk ("Well Tested") but a third of a
    /// rocket's ("Moderately") — a rocket's problems are integration,
    /// and the stand never reaches "Thoroughly" on one; flight does.
    pub fn testing_level(&self, balance_cfg: &BalanceConfig) -> &'static str {
        if self.testing_cycles(balance_cfg) == 0 {
            return "Untested";
        }
        let coverage = self.testing_coverage(balance_cfg);
        if coverage < 0.35 {
            "Lightly Tested"
        } else if coverage < 0.50 {
            "Moderately Tested"
        } else if coverage < 0.62 {
            "Well Tested"
        } else {
            "Thoroughly Tested"
        }
    }

    /// The label with its number: "Well Tested (stand finds ~58%)".
    pub fn testing_summary(&self, balance_cfg: &BalanceConfig) -> String {
        let level = self.testing_level(balance_cfg);
        if self.testing_cycles(balance_cfg) == 0 {
            return level.to_string();
        }
        format!("{level} (stand finds ~{:.0}%)", self.testing_coverage(balance_cfg) * 100.0)
    }
}

/// The part of a project every kind shares, as a trait object, so a
/// company can hand out "the project this ref points at" without the
/// caller knowing which list it came from. Kind-specific state (the
/// design itself, the spec, improvements) stays behind the typed
/// aliases.
pub trait ProjectCore {
    fn project_ref(&self) -> ProjectRef;
    fn kind(&self) -> ProjectKind;
    fn name(&self) -> &str;
    fn status(&self) -> &DesignStatus;
    fn flaws(&self) -> &[Flaw];
    fn revision(&self) -> u32;
    fn complexity(&self) -> u32;
    fn teams_assigned(&self) -> u32;
    fn teams_assigned_mut(&mut self) -> &mut u32;
    fn nre_cost(&self) -> f64;
    fn nre_cost_mut(&mut self) -> &mut f64;
    fn auto_revise(&self) -> bool;
    fn auto_revise_mut(&mut self) -> &mut bool;
    fn auto_retrofit(&self) -> bool;
    fn auto_retrofit_mut(&mut self) -> &mut bool;
    fn retired(&self) -> bool;
    fn is_proposed(&self) -> bool;
    fn discovered_flaw_count(&self) -> usize;
    fn promote_to_in_design(&mut self);
    /// Start a revision. What got queued, or `None` when not in Testing
    /// or there was nothing to revise.
    fn begin_revision(&mut self) -> Option<RevisionPlan>;
    /// Accept every uprate on offer; how many.
    fn accept_uprates(&mut self) -> usize;
}

impl<D: Designable> ProjectCore for DesignProject<D> {
    fn project_ref(&self) -> ProjectRef { D::project_ref(self.project_id) }
    fn kind(&self) -> ProjectKind { D::KIND }
    fn name(&self) -> &str { self.design.name() }
    fn status(&self) -> &DesignStatus { &self.status }
    fn flaws(&self) -> &[Flaw] { &self.flaws }
    fn revision(&self) -> u32 { self.revision }
    fn complexity(&self) -> u32 { self.complexity }
    fn teams_assigned(&self) -> u32 { self.teams_assigned }
    fn teams_assigned_mut(&mut self) -> &mut u32 { &mut self.teams_assigned }
    fn nre_cost(&self) -> f64 { self.nre_cost }
    fn nre_cost_mut(&mut self) -> &mut f64 { &mut self.nre_cost }
    fn auto_revise(&self) -> bool { self.auto_revise }
    fn auto_revise_mut(&mut self) -> &mut bool { &mut self.auto_revise }
    fn auto_retrofit(&self) -> bool { self.auto_retrofit }
    fn auto_retrofit_mut(&mut self) -> &mut bool { &mut self.auto_retrofit }
    fn retired(&self) -> bool { self.retired }
    fn is_proposed(&self) -> bool { DesignProject::is_proposed(self) }
    fn discovered_flaw_count(&self) -> usize { DesignProject::discovered_flaw_count(self) }
    fn promote_to_in_design(&mut self) { DesignProject::promote_to_in_design(self) }
    fn begin_revision(&mut self) -> Option<RevisionPlan> {
        if self.start_revision() { self.revision_plan() } else { None }
    }
    fn accept_uprates(&mut self) -> usize { DesignProject::accept_uprates(self) }
}

/// Serde default for multipliers that are 1 unless something changed them.
pub fn unit_multiplier() -> f64 {
    1.0
}
