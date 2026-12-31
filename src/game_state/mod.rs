use std::cell::RefCell;
use std::collections::HashMap;

use serde::{Serialize, Deserialize};

use crate::calendar::GameDate;
use crate::contract::{self, Contract};
use crate::flight::Flight;
use crate::event::{EventLog, GameEvent};
use crate::rocket::RocketDesign;
use crate::rocket_project::RocketProjectId;
use crate::id::IdAllocator;
use crate::seed::GameSeed;
use crate::balance_config::BalanceConfig;

pub use crate::company::{Company, BidRule, MonthlyFinancials};

mod advance;
mod flight_ops;
mod market_ops;
mod cargo_ops;
mod mission_ops;
pub use market_ops::{BidBasis, CostBasis};
mod tech_ops;

/// Game simulation speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameSpeed {
    Paused,
    Normal,
    Fast,
    VeryFast,
}

impl GameSpeed {
    /// Tick interval in milliseconds for the UI loop.
    pub fn tick_ms(&self) -> u64 {
        match self {
            GameSpeed::Paused => u64::MAX,
            GameSpeed::Normal => 250,
            GameSpeed::Fast => 67,
            GameSpeed::VeryFast => 17,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            GameSpeed::Paused => "Paused",
            GameSpeed::Normal => "Normal",
            GameSpeed::Fast => "Fast",
            GameSpeed::VeryFast => "Very Fast",
        }
    }

    pub fn display_symbol(&self) -> &'static str {
        match self {
            GameSpeed::Paused => "⏸",
            GameSpeed::Normal => "▶",
            GameSpeed::Fast => "▶▶",
            GameSpeed::VeryFast => "▶▶▶",
        }
    }
}


/// Unique identifier for a spacecraft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpacecraftId(pub u64);

/// A persisted rocket at a location (arrived after a flight).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spacecraft {
    pub id: SpacecraftId,
    pub name: String,
    pub rocket: crate::rocket::Rocket,
    pub design: RocketDesign,
    pub location: crate::location::LocationId,
    #[serde(default)]
    pub rocket_project_id: RocketProjectId,
    /// Payloads still aboard (e.g. CSM in lunar orbit still carrying LEM).
    /// Detached when the player flies the spacecraft and the payload's
    /// `deploy_at` matches a stop on the new mission.
    #[serde(default)]
    pub payloads: Vec<crate::flight::Payload>,
    /// The flaws this vehicle was built with, for the groups it fires
    /// on later flights.
    #[serde(default)]
    pub rocket_flaws: Vec<crate::flaw::Flaw>,
    #[serde(default)]
    pub stage_engine_flaws: Vec<crate::manufacturing::StageEngineFlaws>,
}

impl Spacecraft {
    /// Remaining delta-v with no payload.
    pub fn remaining_delta_v(&self) -> f64 {
        self.rocket.remaining_delta_v(&self.design)
    }
}



const EVENT_LOG_SIZE: usize = 1000;


/// Entries to hold in each route-planning memo before dropping the lot.
/// Sized for a busy board (designs x destinations x contracts) with room
/// to spare; the bound exists because designer keystrokes mint a new
/// fingerprint every time.
const CAPABILITY_CACHE_LIMIT: usize = 4096;

/// What a design can put at one destination — see
/// [`GameState::payload_table`].
#[derive(Debug, Clone, PartialEq)]
pub struct PayloadReach {
    pub destination: &'static str,
    pub max_payload_kg: f64,
    /// False when the design can lift the mass but goes dark on the way:
    /// a power problem wearing a delta-v problem's clothes.
    pub survives: bool,
    /// False when the planner finds no route at this payload for the
    /// rocket as the flight would fly it. The figure itself was solved
    /// on that rocket, so this is false only when the two disagree —
    /// a defect, not a design verdict — and the table says which.
    pub reachable: bool,
    /// How the top stage sets down, for a surface
    /// (`edl::landing_verdict`); `None` anywhere else.
    pub landing: Option<crate::edl::LandingVerdict>,
    /// How the top stage gets through the air, for a surface with an
    /// atmosphere, at the entry speed of the route the planner picks;
    /// `None` anywhere else.
    pub entry: Option<crate::edl::EntryVerdict>,
}

/// Look `key` up in a route-planning memo, computing and storing the
/// answer on a miss. Every keystroke in the designer is a new
/// fingerprint, so the memo grows without a bound of its own; dropping
/// the lot at `CAPABILITY_CACHE_LIMIT` costs one cold frame and is
/// simpler than tracking recency.
fn memo<K: std::hash::Hash + Eq, V: Copy>(
    cache: &RefCell<HashMap<K, V>>, key: K, compute: impl FnOnce() -> V,
) -> V {
    if let Some(v) = cache.borrow().get(&key) {
        return *v;
    }
    let v = compute();
    let mut cache = cache.borrow_mut();
    if cache.len() >= CAPABILITY_CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(key, v);
    v
}

/// Why a launch manifest couldn't be assembled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// Two picked contracts want different destinations.
    ConflictingDestinations { first: String, second: String },
    /// A picked spacecraft is no longer in inventory.
    SpacecraftMissing,
    /// A picked spacecraft's rocket project no longer exists.
    PayloadProjectMissing,
    /// A picked contract's cargo is already on its way, or promised to
    /// a mission.
    ContractSpokenFor { contract: String },
    /// A picked contract's cargo is collected out there; there is
    /// nothing to put aboard.
    NothingToLaunch { contract: String },
}

/// Top-level game state.
#[derive(Debug, Serialize, Deserialize)]
pub struct GameState {
    /// Save format version this state was last loaded/written at. 0
    /// means a save written before the field existed; `save::load_game`
    /// migrates and re-stamps it. See `save::SAVE_VERSION`.
    #[serde(default)]
    pub save_version: u32,
    /// The guided start's place, if this game is guided.
    #[serde(default)]
    pub guide: Option<crate::guide::GuideState>,
    pub date: GameDate,
    pub start_date: GameDate,
    pub player_company: Company,
    pub event_log: EventLog,
    pub seed: GameSeed,
    pub speed: GameSpeed,
    /// Last non-paused speed, for restoring on unpause.
    pub previous_speed: GameSpeed,
    /// Available contracts on the market (not player-owned).
    #[serde(default)]
    pub available_contracts: Vec<Contract>,
    /// Next contract ID counter.
    #[serde(default = "default_next_contract_id")]
    pub next_contract_id: IdAllocator<contract::ContractId>,
    /// Flights currently in transit.
    #[serde(default)]
    pub active_flights: Vec<Flight>,
    /// Next flight ID counter.
    #[serde(default = "default_next_flight_id")]
    pub next_flight_id: IdAllocator<crate::flight::FlightId>,
    /// Next rocket instance ID counter.
    #[serde(default = "default_next_rocket_id")]
    pub next_rocket_id: IdAllocator<crate::rocket::RocketId>,
    /// Spacecraft ids; before this allocator they were minted from
    /// `next_rocket_id`, so a save without it loads at zero and
    /// `save::sanitize` moves it past every spacecraft it holds.
    #[serde(default)]
    pub next_spacecraft_id: IdAllocator<SpacecraftId>,
    /// Spacecraft persisted after arrival.
    #[serde(default)]
    pub spacecraft: Vec<Spacecraft>,
    /// Current economic conditions affecting the launch market.
    #[serde(default)]
    pub economy: crate::economy::EconomicState,
    /// Great-power conflict, which inverts the market rather than
    /// shrinking it. Kept separate from `economy` because it is an
    /// annual hazard process, not a duration-driven Markov chain — see
    /// the module docs.
    #[serde(default)]
    pub geopolitics: crate::geopolitics::Geopolitics,
    /// Active launch markets that generate contracts.
    /// Empty only in a save from before markets existed; the loader's
    /// `sanitize` realizes them from the seed (`realize_world_markets`).
    #[serde(default)]
    pub markets: Vec<contract::Market>,
    /// Experimental technologies with seed-driven deficiencies.
    #[serde(default)]
    pub technologies: Vec<crate::technology::Technology>,
    /// Tracks which market events have already fired (by event key).
    #[serde(default)]
    pub fired_market_events: Vec<String>,
    /// Scripted competitor companies (M3: DinoSoar). Real `Company`
    /// state driven by a margin script instead of a player.
    #[serde(default)]
    pub competitors: Vec<crate::competitor::Competitor>,
    /// Observed award outcomes, newest last — the player's
    /// price-discovery record (M3 Task 4). Only public information
    /// and the player's own bids; capped so saves stay bounded.
    #[serde(default)]
    pub award_history: Vec<contract::AwardRecord>,
    /// Live anchor-customer campaigns issuing mission contracts.
    #[serde(default)]
    pub active_campaigns: Vec<contract::Campaign>,
    #[serde(default = "default_next_campaign_id")]
    pub next_campaign_id: IdAllocator<contract::CampaignId>,
    /// Mission scripts launched and not yet cleared away: running,
    /// done or stopped (28_NONLINEAR_STAGING.md §7.3).
    #[serde(default)]
    pub mission_runs: Vec<crate::mission::MissionRun>,
    #[serde(default = "default_next_mission_run_id")]
    pub next_mission_run_id: IdAllocator<crate::mission::MissionRunId>,
    /// Tunable balance parameters this game was created with. Saves
    /// remember their balance; old saves load with defaults.
    #[serde(default)]
    pub balance: crate::balance_config::BalanceConfig,
    /// Max-payload lookups, keyed by (design fingerprint, from, to). A
    /// single one costs around 8 ms — the planner bisects payload over
    /// forty-odd route searches — and it is asked per contract per day by
    /// the bid engine, and per project per destination per *frame* by the
    /// draw path. Not serialized; rebuilt on demand.
    ///
    /// Keyed on the design rather than a project id so the rocket designer
    /// shares it while editing a design that belongs to no project, and so
    /// a modification that changes the stage groups without bumping the
    /// revision can't return a stale figure. Interior-mutable so the
    /// read-only draw path can fill it too.
    #[serde(skip)]
    pub payload_capability_cache: RefCell<HashMap<(u64, String, String), f64>>,
    /// Trip-survival lookups (`trip_survival`: `None` no route, `Some`
    /// lit or dark). Payload matters here in a way it doesn't for
    /// max-payload, and a given contract asks the same question every day
    /// until its deadline. Same lifecycle as `payload_capability_cache`.
    #[serde(skip)]
    pub trip_survival_cache: RefCell<HashMap<TripKey, Option<bool>>>,
    /// What happened today that the screen plays back
    /// (30_ANIMATIONS.md §6.1). The UI takes them; a day starts empty,
    /// so a game with no screen does not pile them up.
    #[serde(skip)]
    pub scenes: Vec<crate::scene::Scene>,
}

/// `trip_survival_cache` key: design fingerprint, from, to, payload bits.
pub type TripKey = (u64, String, String, u64);

fn default_next_contract_id() -> IdAllocator<contract::ContractId> { IdAllocator::starting_at(1) }
fn default_next_mission_run_id() -> IdAllocator<crate::mission::MissionRunId> { IdAllocator::starting_at(1) }
fn default_next_campaign_id() -> IdAllocator<contract::CampaignId> { IdAllocator::starting_at(1) }
fn default_next_flight_id() -> IdAllocator<crate::flight::FlightId> { IdAllocator::starting_at(1) }
fn default_next_rocket_id() -> IdAllocator<crate::rocket::RocketId> { IdAllocator::starting_at(1) }
/// Realize the archetype table for this world: presence rolls,
/// volume/rate multipliers, growth rates, and weight tilts baked in.
/// Absent and not-yet-emerged markets ride along inactive.
/// Start-active markets begin their growth clock at `start`. Called
/// by `GameState::new` and by the loader for a save that predates
/// markets, so both get the markets this seed would always have had.
pub(crate) fn realize_world_markets(
    seed: &GameSeed,
    balance: &BalanceConfig,
    start: GameDate,
) -> Vec<contract::Market> {
    contract::realize_markets(seed, &balance.markets.archetypes)
        .into_iter()
        .map(|r| {
            let mut m = r.market;
            if m.active {
                m.activation_date = Some(start);
            }
            m
        })
        .collect()
}


/// One change a modification made: the group it is in, its weight (1
/// for a stage added, removed, re-engined or given a different engine
/// count; 0.5 for a stage only resized — tankage, structure, fairing,
/// power) and the words its flaw, if it rolls one, is drawn from.
type Change = (usize, f64, crate::flaw::Words);

/// Whether the docking port on `new` is the one `old` had. One fitted,
/// or moved up with a new top stage, is new hardware and draws its own
/// flaws in full, however little else changed.
fn port_kept(old: &[Vec<crate::stage::Stage>], new: &[Vec<crate::stage::Stage>]) -> bool {
    let has = |groups: &[Vec<crate::stage::Stage>]| groups.last().is_some_and(|g| g.iter().any(|s| s.docking_port.is_some()));
    old.len() == new.len() && has(old) && has(new)
}

/// Whether the first stage's way back on `new` is one `old` had. A
/// flyback fitted to a rocket that had none is new hardware and draws
/// its own flaws in full, as a docking port does: the flip, the entry
/// burn and the deck are no easier for the rocket having flown before.
fn return_kept(old: &[Vec<crate::stage::Stage>], new: &[Vec<crate::stage::Stage>]) -> bool {
    let flies_back = |groups: &[Vec<crate::stage::Stage>]| groups.first().is_some_and(|g| g.iter().any(|s| s.flyback().is_some()));
    flies_back(old) && flies_back(new)
}

/// The EDL hardware `new` has that `old` had not, and what became of
/// the rest: `(fitted, kept)`. Fitted hardware draws its own flaws in
/// full, as a docking port does, and what comes off takes its flaws
/// along. On a new top stage all of it is new.
fn edl_hardware_changes(
    old: &[Vec<crate::stage::Stage>], new: &[Vec<crate::stage::Stage>],
) -> (Vec<crate::flaw::Feature>, Vec<crate::flaw::Feature>) {
    let had = if old.len() == new.len() { crate::edl::edl_items(old) } else { Vec::new() };
    crate::edl::edl_items(new).into_iter().partition(|item| !had.contains(item))
}

/// What a modification changed, one entry per change.
fn modification_changes(
    old: &[Vec<crate::stage::Stage>], new: &[Vec<crate::stage::Stage>],
) -> Vec<Change> {
    use crate::flaw::Words;
    let mut changes: Vec<Change> = Vec::new();
    let groups = old.len().max(new.len());
    for gi in 0..groups {
        let (og, ng) = (old.get(gi), new.get(gi));
        let stages = og.map_or(0, |g| g.len()).max(ng.map_or(0, |g| g.len()));
        for si in 0..stages {
            match (og.and_then(|g| g.get(si)), ng.and_then(|g| g.get(si))) {
                (Some(a), Some(b)) => {
                    // EDL hardware and the material are each their own
                    // change: fitting a landing burn, a shield, a canopy
                    // or legs, or switching the structure's material, is
                    // as much a change as a new engine (25_2_EDL_CORE.md
                    // §5.1).
                    // A first stage that flies back (or stops): a change to
                    // the way back, worded from it (25_3_REUSE.md §2.7).
                    let flyback_changed = gi == 0
                        && a.landing.as_ref().and_then(|l| l.flyback.as_ref().map(|f| f.mode))
                            != b.landing.as_ref().and_then(|l| l.flyback.as_ref().map(|f| f.mode));
                    let landing_changed = a.landing.as_ref().map(|l| l.engines) != b.landing.as_ref().map(|l| l.engines)
                        || a.landing.as_ref().map(|l| l.on) != b.landing.as_ref().map(|l| l.on);
                    let edl_changes = [
                        landing_changed,
                        a.heat_shield.as_ref().map(|h| h.rating) != b.heat_shield.as_ref().map(|h| h.rating),
                        a.recovery.as_ref().map(|r| r.kind) != b.recovery.as_ref().map(|r| r.kind),
                        a.legs.is_some() != b.legs.is_some(),
                    ].iter().filter(|c| **c).count();
                    // A change to the way down rolls a flaw on the way down.
                    changes.extend(std::iter::repeat_n((gi, 1.0, Words::Edl), edl_changes));
                    if flyback_changed {
                        changes.push((gi, 1.0, Words::Booster));
                    }
                    let edl_changes = edl_changes + usize::from(flyback_changed);
                    let material_changed = a.material != b.material;
                    if material_changed {
                        changes.push((gi, 1.0, Words::Any));
                    }
                    let edl_changes = edl_changes + usize::from(material_changed);
                    if a.engine.id != b.engine.id || a.engine_count != b.engine_count {
                        changes.push((gi, 1.0, Words::Any));
                    } else if edl_changes > 0 {
                        // Counted above; the refit's mass moves with it.
                    } else if (a.propellant_mass_kg - b.propellant_mass_kg).abs() > 1e-9
                        || (a.structural_mass_kg - b.structural_mass_kg).abs() > 1e-9
                        || a.fairing.is_some() != b.fairing.is_some()
                        || a.power_sources.len() != b.power_sources.len()
                    {
                        changes.push((gi, 0.5, Words::Any));
                    }
                }
                (None, None) => {}
                _ => changes.push((gi, 1.0, Words::Any)),
            }
        }
    }
    changes
}

impl GameState {
    /// Whether a technology has been unlocked in this world.
    pub fn tech_unlocked(&self, id: crate::technology::TechnologyId) -> bool {
        self.technologies.iter().any(|t| t.id == id && t.unlocked)
    }

    /// A new game under the default balance, starting money included.
    pub fn new(company_name: String, seed_value: u64) -> Self {
        Self::with_balance(company_name, seed_value, BalanceConfig::default())
    }

    /// Tests only: a game under the default balance with a chosen
    /// bankroll, for the cases where money is the thing under test
    /// (a $1 company that cannot launch, a $5B one that never waits).
    pub fn with_money(company_name: String, starting_money: f64, seed_value: u64) -> Self {
        Self::with_balance_and_money(
            company_name, starting_money, seed_value, BalanceConfig::default(),
        )
    }

    /// Create a game with a custom balance config; starting money comes
    /// from the config. Used by the game binary and the sim harness.
    pub fn with_balance(company_name: String, seed_value: u64, balance: BalanceConfig) -> Self {
        let starting_money = balance.costs.starting_money;
        Self::with_balance_and_money(company_name, starting_money, seed_value, balance)
    }

    fn with_balance_and_money(
        company_name: String,
        starting_money: f64,
        seed_value: u64,
        balance: BalanceConfig,
    ) -> Self {
        let start = GameDate::default_start();
        let mut event_log = EventLog::new(EVENT_LOG_SIZE);
        event_log.push(start, GameEvent::GameStarted);
        let seed = GameSeed::new(seed_value);

        let economy = crate::economy::initial_state(&seed, start, &balance.economy);
        // Peace on day one in every world; the arc is rolled each New Year.
        let geopolitics = crate::geopolitics::Geopolitics::default();
        let technologies = crate::technology::generate_technologies(&seed, &balance.technology);

        let markets = realize_world_markets(&seed, &balance, start);

        let competitors = if balance.competitor.enabled {
            vec![crate::competitor::realize_dinosoar(&seed, &balance)]
        } else {
            Vec::new()
        };

        let mut state = GameState {
            save_version: crate::save::SAVE_VERSION,
            guide: None,
            date: start,
            start_date: start,
            player_company: Company::new(company_name, starting_money, &seed, &balance),
            event_log,
            seed,
            speed: GameSpeed::Paused,
            previous_speed: GameSpeed::Normal,
            available_contracts: Vec::new(),
            next_contract_id: IdAllocator::starting_at(1),
            active_flights: Vec::new(),
            next_flight_id: IdAllocator::starting_at(1),
            next_rocket_id: IdAllocator::starting_at(1),
            next_spacecraft_id: IdAllocator::starting_at(1),
            spacecraft: Vec::new(),
            economy,
            geopolitics,
            markets,
            fired_market_events: Vec::new(),
            competitors,
            award_history: Vec::new(),
            active_campaigns: Vec::new(),
            next_campaign_id: IdAllocator::starting_at(1),
            mission_runs: Vec::new(),
            next_mission_run_id: IdAllocator::starting_at(1),
            technologies,
            balance,
            payload_capability_cache: RefCell::new(HashMap::new()),
            trip_survival_cache: RefCell::new(HashMap::new()),
            scenes: Vec::new(),
        };
        state.open_ledger_month();
        state
    }

    /// Open the ledger row for the current month on every company, so
    /// spending from here on is booked to it. Idempotent.
    pub(crate) fn open_ledger_month(&mut self) {
        let date = self.date;
        self.player_company.open_month(date);
        for comp in &mut self.competitors {
            comp.company.open_month(date);
        }
    }

    /// Resolve a flight's owning company to the real `Company`. Today
    /// every flight is player-owned (competitor launches are
    /// abstract); this is the seam the flight loop resolves through so
    /// competitor flights can become real without touching the loop's
    /// company accesses again.
    pub fn company_mut(&mut self, company: crate::flight::CompanyRef) -> &mut Company {
        match company {
            crate::flight::CompanyRef::Player => &mut self.player_company,
            crate::flight::CompanyRef::Competitor(ci) => &mut self.competitors[ci].company,
        }
    }

    /// Record an event in the log under today's date. The one place an
    /// event gets stamped; UI and policy actions call this directly with
    /// the events `Company` methods hand back.
    pub fn log(&mut self, evt: GameEvent) {
        self.event_log.push(self.date, evt);
    }

    /// Log an event *and* report it to the caller's per-tick list. The
    /// daily tick uses this everywhere so the log and the returned
    /// events never disagree about what happened today.
    pub(crate) fn emit(&mut self, events: &mut Vec<GameEvent>, evt: GameEvent) {
        self.event_log.push(self.date, evt.clone());
        events.push(evt);
    }

    /// `emit` for a batch produced by a helper that returns its events.
    pub(crate) fn emit_all(&mut self, events: &mut Vec<GameEvent>, batch: Vec<GameEvent>) {
        for evt in batch {
            self.emit(events, evt);
        }
    }

    /// Apply a modification (tankage / power tweak) to an existing
    /// rocket project. Replaces the design's stage_groups, transitions
    /// status back to `InDesign` with `MODIFICATION_WORK_FRACTION` of
    /// the project's original work_required, and rolls
    /// `modification_flaw_prob_per_change` for each change it makes — a
    /// stage added, removed, re-engined or given a different engine
    /// count, half a chance for a stage merely resized — to introduce
    /// a new undiscovered flaw (22_FLAWS.md §3.8). A docking port, a
    /// flyback or EDL hardware fitted here draws its own flaws in full.
    /// Caller is responsible
    /// for only invoking this when the project's status is `InDesign` or
    /// `Testing`; Revising is rejected. Returns Some(event) on success.
    pub fn apply_rocket_modification(
        &mut self,
        project_id: crate::rocket_project::RocketProjectId,
        new_stage_groups: Vec<Vec<crate::stage::Stage>>,
    ) -> Option<GameEvent> {
        use crate::rocket_project::RocketDesignStatus;

        let project = self.player_company.rocket_projects.iter_mut()
            .find(|p| p.project_id == project_id)?;
        if matches!(project.status, RocketDesignStatus::Revising { .. }) {
            return None;
        }
        let work_required = self.balance.work.rocket_design_work_required(project.complexity)
            * self.balance.work.rocket_modification_work_fraction;
        let changes = modification_changes(&project.design.stage_groups, &new_stage_groups);
        let port_kept = port_kept(&project.design.stage_groups, &new_stage_groups);
        let return_kept = return_kept(&project.design.stage_groups, &new_stage_groups);
        let (edl_fitted, edl_kept) = edl_hardware_changes(&project.design.stage_groups, &new_stage_groups);
        project.design.stage_groups = new_stage_groups;
        let port_complexity = crate::project::Designable::rendezvous_flaw_complexity(&project.design, &self.balance);
        let booster_complexity = crate::project::Designable::booster_flaw_complexity(&project.design, &self.balance);
        // One still on the drawing board draws every flaw when it is done.
        let draw_port = project.flaws_drawn && !port_kept;
        let draw_return = project.flaws_drawn && !return_kept;
        let stage_groups = project.design.stage_groups.len();
        let features = crate::flaw::rocket_features(&project.design);
        project.status = RocketDesignStatus::InDesign {
            work_completed: 0.0,
            work_required,
        };
        // The design's performance changed under the same revision —
        // drop every cached capability figure.
        self.clear_capability_caches();

        let new = self.roll_modification_flaws(&changes, stage_groups, &features);
        let new_flaw = !new.is_empty();
        let project = self.player_company.rocket_projects.iter_mut()
            .find(|p| p.project_id == project_id)?;
        project.flaws.extend(new);
        // A change can bring new flaws, so it is not all routine yet; and
        // hardware new to it starts its own count over.
        if !changes.is_empty() {
            project.clean_runs.risky_change();
        }
        if !port_kept {
            project.clean_runs.dockings = 0;
        }
        if !return_kept {
            project.clean_runs.booster_returns = 0;
        }
        if !edl_fitted.is_empty() {
            project.clean_runs.landings = 0;
        }
        if draw_port {
            project.flaws.retain(|f| f.phase != crate::flaw::FlawPhase::Rendezvous);
            project.flaws.extend(crate::flaw::generate_rendezvous_flaws(
                crate::flaw::FlawDomain::Rocket, port_complexity, stage_groups, &features,
                &mut self.seed.contingent_rng, &mut self.player_company.next_flaw_id, &self.balance.flaws,
            ));
        }
        if project.flaws_drawn {
            project.flaws.retain(|f| f.edl_item().is_none_or(|item| edl_kept.contains(&item)));
            project.flaws.extend(crate::flaw::generate_edl_flaws(
                crate::flaw::FlawDomain::Rocket, crate::edl::edl_items_complexity(&edl_fitted, &self.balance.edl), stage_groups, &edl_fitted,
                &mut self.seed.contingent_rng, &mut self.player_company.next_flaw_id, &self.balance.flaws,
            ));
        }
        if draw_return {
            project.flaws.retain(|f| !f.is_booster_return(stage_groups));
            project.flaws.extend(crate::flaw::generate_booster_flaws(
                crate::flaw::FlawDomain::Rocket, booster_complexity, stage_groups, &features,
                &mut self.seed.contingent_rng, &mut self.player_company.next_flaw_id, &self.balance.flaws,
            ));
        }
        Some(GameEvent::project(
            crate::project::ProjectKind::Rocket, project.design.name.clone(),
            crate::event::ProjectEvent::DesignModified { new_flaw },
        ))
    }

    /// Roll each change for a new undiscovered flaw, the same way a
    /// rocket project rolls its own: shared probability core,
    /// vehicle-flavoured description. The ascent's new flaws roll their
    /// trigger; a flaw on the way down (or back) is always per flight.
    fn roll_modification_flaws(
        &mut self, changes: &[Change], stage_groups: usize, features: &[crate::flaw::Feature],
    ) -> Vec<crate::flaw::Flaw> {
        use rand::Rng;
        let per_change = self.balance.flaws.modification_flaw_prob_per_change;
        let rolled: Vec<crate::flaw::Words> = changes.iter()
            .filter(|(_, weight, _)| self.seed.contingent_rng.gen::<f64>() < per_change * weight)
            .map(|(_, _, words)| *words)
            .collect();
        rolled.into_iter().map(|words| {
            let id = self.player_company.next_flaw_id.mint();
            let trigger = if words == crate::flaw::Words::Any
                && self.seed.contingent_rng.gen::<f64>() < self.balance.flaws.rocket_endurance_fraction
            {
                crate::flaw::FlawTrigger::PerDay
            } else {
                crate::flaw::FlawTrigger::PerFlight
            };
            crate::flaw::generate_single_flaw_from(
                crate::flaw::FlawDomain::Rocket, id, trigger, stage_groups, features, words,
                &mut self.seed.contingent_rng, &self.balance.flaws,
            )
        }).collect()
    }

    /// Start a variant of `parent` (26_1_VARIANTS.md §2): a new project
    /// on the parent's drawings — design work at the modification
    /// fraction — inheriting the parent's flaws by hardware. A group
    /// whose engines or engine count changed, or that is new, draws its
    /// flaws as a new design would (the new design's own draw, kept for
    /// those groups); every other group carries the parent's, found or
    /// hidden, with their ids, and a group only resized rolls the
    /// modification's chance of one more. A docking port, a flyback or
    /// EDL hardware the parent had not draws its own flaws in full, and
    /// one taken off leaves its behind. Endurance flaws carry. `None`
    /// when the parent's design is not complete: nothing to inherit.
    pub fn start_rocket_variant(
        &mut self,
        parent_id: crate::rocket_project::RocketProjectId,
        name: String,
        stage_groups: Vec<Vec<crate::stage::Stage>>,
    ) -> Option<GameEvent> {
        use crate::project::{DesignStatus, Designable};
        let parent = self.player_company.rocket_projects.iter().find(|p| p.project_id == parent_id)?;
        if !parent.flaws_drawn {
            return None;
        }
        let parent_name = parent.design.name.clone();
        let parent_groups = parent.design.stage_groups.clone();
        let parent_flaws = parent.flaws.clone();
        // What the parent's testing already took off its stages travels
        // with the stages' refinements; the record travels with it so
        // the pane says where a factor came from and the decay counts
        // it (27_ROCKET_IMPROVEMENTS.md §2.4). Pending ones stay behind.
        let parent_improvements: Vec<_> = parent.improvements.iter().filter(|i| i.actualized).cloned().collect();

        let changes = modification_changes(&parent_groups, &stage_groups);
        let port_kept = port_kept(&parent_groups, &stage_groups);
        let return_kept = return_kept(&parent_groups, &stage_groups);
        let (edl_fitted, edl_kept) = edl_hardware_changes(&parent_groups, &stage_groups);
        // A group is new hardware when a stage in it changed engine or
        // count, or it was added; one past the parent's groups is new.
        let fresh: Vec<bool> = (0..stage_groups.len()).map(|gi| {
            let Some(old) = parent_groups.get(gi) else { return true };
            let new = &stage_groups[gi];
            old.len() != new.len() || old.iter().zip(new).any(|(a, b)| a.engine.id != b.engine.id || a.engine_count != b.engine_count)
        }).collect();
        let is_fresh = |group: Option<usize>| group.is_some_and(|gi| fresh.get(gi).copied().unwrap_or(true));

        self.player_company.start_rocket_project(name.clone(), stage_groups, &self.balance)?;
        let project = self.player_company.rocket_projects.last_mut()?;
        let project_id = project.project_id;
        project.variant_of = Some(parent_id);
        project.flaws_drawn = true;
        if let DesignStatus::InDesign { work_required, .. } = &mut project.status {
            *work_required *= self.balance.work.rocket_modification_work_fraction;
        }
        let next_improvement = parent_improvements.iter().map(|i| i.id.0 + 1).max().unwrap_or(0);
        project.improvements = parent_improvements;
        project.next_improvement_id = crate::id::IdAllocator::starting_at(next_improvement);
        let (groups, features, design) = (
            project.design.flaw_stage_groups(), project.design.flaw_features(), project.design.clone(),
        );
        let complexity = project.complexity;

        // The new design's own draw, kept for the groups that are new.
        let drawn = crate::project::draw_flaws(
            &design, &crate::project::NoSpec {}, complexity,
            &mut self.seed.contingent_rng, &mut self.player_company.next_flaw_id, &self.balance,
        );
        let is_port = |f: &crate::flaw::Flaw| f.phase == crate::flaw::FlawPhase::Rendezvous;
        let mut flaws: Vec<crate::flaw::Flaw> = drawn.into_iter()
            .filter(|f| match f {
                f if is_port(f) => !port_kept,
                f if f.is_booster_return(groups) => !return_kept || is_fresh(f.stage_group),
                f => is_fresh(f.stage_group),
            })
            .collect();
        // The parent's, for the hardware that is the same.
        flaws.extend(parent_flaws.into_iter().filter(|f| match f.stage_group {
            _ if is_port(f) => port_kept,
            _ if f.is_booster_return(parent_groups.len()) && !return_kept => false,
            _ if f.edl_item().is_some_and(|item| !edl_kept.contains(&item)) => false,
            None => true,
            Some(gi) => gi < groups && !fresh[gi],
        }));
        // EDL hardware fitted to a top stage that is otherwise the
        // parent's; a new top stage drew its own above.
        if !is_fresh(groups.checked_sub(1)) {
            flaws.extend(crate::flaw::generate_edl_flaws(
                crate::flaw::FlawDomain::Rocket, crate::edl::edl_items_complexity(&edl_fitted, &self.balance.edl), groups, &edl_fitted,
                &mut self.seed.contingent_rng, &mut self.player_company.next_flaw_id, &self.balance.flaws,
            ));
        }
        // A group only resized: the modification's chance of one more.
        let resized: Vec<Change> = changes.into_iter().filter(|(gi, ..)| !fresh.get(*gi).copied().unwrap_or(true)).collect();
        flaws.extend(self.roll_modification_flaws(&resized, groups, &features));

        let project = self.player_company.rocket_projects.iter_mut().find(|p| p.project_id == project_id)?;
        project.flaws = flaws;
        Some(GameEvent::project(
            crate::project::ProjectKind::Rocket, name,
            crate::event::ProjectEvent::VariantStarted { parent: parent_name },
        ))
    }

    /// Days elapsed since the game started.
    pub fn elapsed_days(&self) -> u32 {
        self.start_date.days_until(&self.date)
    }

    /// Drop every memoized capability figure. Call whenever a design
    /// changes under the same revision.
    pub fn clear_capability_caches(&self) {
        self.payload_capability_cache.borrow_mut().clear();
        self.trip_survival_cache.borrow_mut().clear();
    }

    /// Memoized `max_payload_to`.
    pub fn payload_capability(
        &self, design: &RocketDesign, from: &str, to: &str,
    ) -> f64 {
        let key = (design.fingerprint(), from.to_string(), to.to_string());
        memo(&self.payload_capability_cache, key, || {
            crate::rocket_perf::max_payload_to(design, from, to, &self.balance)
        })
    }

    /// `payload_capability` for a whole mission: a return is searched on
    /// the trip out, the hold and the trip home (25_2_EDL_CORE.md §2.4).
    pub fn mission_capability(&self, design: &RocketDesign, from: &str, mission: &crate::contract::Mission) -> f64 {
        if mission.itinerary.is_none() {
            return self.payload_capability(design, from, &mission.destination);
        }
        let key = (design.fingerprint(), from.to_string(), mission.key());
        memo(&self.payload_capability_cache, key, || {
            crate::rocket_perf::max_payload_for_mission(design, from, mission, &self.balance)
        })
    }

    /// `survives_trip` for a whole mission: each segment on its own (the
    /// dwell's own drain is left to the flight).
    pub fn mission_survives(&self, design: &RocketDesign, from: &str, mission: &crate::contract::Mission, payload_kg: f64) -> bool {
        match &mission.itinerary {
            None => self.survives_trip(design, from, &mission.destination, payload_kg),
            Some(it) => self.survives_trip(design, from, it.via.name(), payload_kg)
                && self.survives_trip(design, it.via.name(), &mission.destination, payload_kg),
        }
    }

    /// Memoized `trip_power`, reduced to its verdict: `None` when the
    /// design cannot fly the route at all, else whether it arrives with
    /// the lights on.
    ///
    /// Planned on the copy the flight would fly (`edl::flown_for`), the
    /// booster's reserve solved for this manifest — the same rocket the
    /// capability figure was solved on. Judged on the design as drawn, a
    /// flyback design's reserve at its design payload is more than a
    /// heavier manifest needs, and the row the table quotes came back
    /// "no route" at its own payload.
    pub fn trip_survival(
        &self, design: &RocketDesign, from: &str, to: &str, payload_kg: f64,
    ) -> Option<bool> {
        let key = (
            design.fingerprint(), from.to_string(), to.to_string(), payload_kg.to_bits(),
        );
        memo(&self.trip_survival_cache, key, || {
            let flown = crate::edl::flown_for(design, payload_kg, from, &self.balance);
            let d = flown.as_ref().unwrap_or(design);
            crate::rocket_perf::trip_power(d, from, to, payload_kg, &self.balance).map(|p| p.survives())
        })
    }

    /// `trip_survival` as the bid gate reads it: a route it can fly and
    /// stay lit on. False when it cannot fly the route at all.
    pub fn survives_trip(
        &self, design: &RocketDesign, from: &str, to: &str, payload_kg: f64,
    ) -> bool {
        self.trip_survival(design, from, to, payload_kg) == Some(true)
    }

    /// `payload_table_for`, memoized per destination.
    /// One row of the designer's payload-feasibility table: how much this
    /// design can put somewhere, and whether it stays alive long enough to
    /// deliver it.
    ///
    /// The two are independent failures. Lifting the mass is a delta-v
    /// question; arriving with the lights on is a power one, and a design
    /// can pass the first and fail the second — which is exactly the case
    /// worth flagging, since the payload figure on its own reads as
    /// success.
    pub fn payload_table(
        &self, design: &RocketDesign, from: &str, destinations: &[&str],
    ) -> Vec<PayloadReach> {
        let mut results = Vec::new();
        for &dest in destinations {
            if dest == from {
                continue;
            }
            let Some(location) = crate::location::DELTA_V_MAP.location(dest) else {
                continue;
            };
            let payload = self.payload_capability(design, from, dest);
            if payload > 0.0 {
                // Asked at the payload being quoted, since that is the
                // trip the row describes — a heavier load can take a
                // different route and so a different number of days.
                let power = self.trip_survival(design, from, dest, payload);
                results.push(PayloadReach {
                    destination: location.display_name,
                    max_payload_kg: payload,
                    survives: power == Some(true),
                    reachable: power.is_some(),
                    landing: crate::edl::landing_verdict(design, payload, dest, &self.balance.edl, &self.balance.bodies),
                    entry: self.entry_verdict_for(design, from, dest, payload),
                });
            }
        }
        results.sort_by(|a, b| b.max_payload_kg
            .partial_cmp(&a.max_payload_kg)
            .unwrap_or(std::cmp::Ordering::Equal));
        results
    }

    /// The entry verdict of `design` on a delivery of `payload_kg` from
    /// `from` to `dest`, at the entry speed of the route the planner
    /// picks; `None` unless `dest` is a surface with air.
    pub fn entry_verdict_for(&self, design: &RocketDesign, from: &str, dest: &str, payload_kg: f64) -> Option<crate::edl::EntryVerdict> {
        crate::location::DELTA_V_MAP.surface_properties(dest).filter(|p| p.has_atmosphere)?;
        // The route, and so the entry speed, of the rocket as flown: a
        // flyback booster's reserve solved for this manifest.
        let flown = crate::edl::flown_for(design, payload_kg, from, &self.balance);
        let design = flown.as_ref().unwrap_or(design);
        let top = design.stage_groups.last()?;
        let mass = top.iter().map(|s| s.dry_mass_kg()).sum::<f64>() + payload_kg;
        let entry_speed = crate::location::DELTA_V_MAP
            .shortest_path_for_rocket(from, dest, design, payload_kg)
            .and_then(|(path, _)| {
                let probe = design.instantiate(crate::rocket::RocketId(0), payload_kg);
                crate::edl::route_entry_speed(&crate::flight::build_route_for_rocket(&path, design, &probe, payload_kg))
            })
            .or_else(|| crate::location::DELTA_V_MAP.location(dest).and_then(|l| l.entry_speed_m_s))
            .unwrap_or(0.0);
        Some(crate::edl::entry_verdict(design, mass, entry_speed, &self.balance.edl, &self.balance.bodies))
    }

    /// Whether this project can serve a delivery of `payload_kg` to
    /// `destination`.
    ///
    /// The single rule behind both the contract list's colours and the bid
    /// engine's choice of design. They used to answer this separately and
    /// disagreed three ways, so a contract could sit white — promising a
    /// bid — while every rule stayed silent on it:
    ///
    /// * The design has to be past `InDesign`. A revision changes what
    ///   gets *built next*; rockets already on the shelf are the old
    ///   revision and fly perfectly well. The bid engine used to require
    ///   `Testing` exactly, so with `auto_revise` on by default, the first
    ///   flaw testing turned up silenced bidding entirely.
    /// * It has to lift the payload with `markets.bid_payload_margin` to spare.
    ///   Readiness used to accept anything up to the physical maximum, so
    ///   contracts in the last 10% were permanently white and never bid.
    /// * It has to survive the trip. Readiness gained this check before
    ///   the bid engine did, so the rules could bid on a mission the list
    ///   painted red.
    pub fn project_can_serve(
        &self, project: &crate::rocket_project::RocketProject,
        destination: &str, payload_kg: f64,
    ) -> bool {
        self.mission_can_serve(project, &crate::contract::Mission::to(destination), payload_kg)
    }

    /// `project_can_serve` for a whole mission (25_2_EDL_CORE.md §2.4).
    pub fn mission_can_serve(
        &self, project: &crate::rocket_project::RocketProject,
        mission: &crate::contract::Mission, payload_kg: f64,
    ) -> bool {
        // Collecting something takes more than one vehicle: see
        // `script_for_mission`.
        if mission.collect.is_some() {
            return false;
        }
        let destination = mission.destination.as_str();
        // Retiring a design says you don't intend to fly it again, so it
        // stops winning new work. Rockets of it already in inventory
        // still launch, and contracts already held can still be flown on
        // them — this only gates what the company bids for.
        if !project.is_flyable() {
            return false;
        }
        let cap = self.mission_capability(&project.design, "earth_surface", mission);
        if payload_kg > cap * self.balance.markets.bid_payload_margin {
            return false;
        }
        // Landing on an airless body takes a landing burn the stage can
        // time (25_2_EDL_CORE.md §2.3); a hoverslam counts, a crash does not.
        if crate::edl::landing_verdict(&project.design, payload_kg, destination, &self.balance.edl, &self.balance.bodies)
            .is_some_and(|v| !v.can_land())
        {
            return false;
        }
        // And through air, a shield rated for the entry.
        if self.entry_verdict_for(&project.design, "earth_surface", destination, payload_kg)
            .is_some_and(|v| matches!(v, crate::edl::EntryVerdict::NoShield | crate::edl::EntryVerdict::BurnThrough { .. }))
        {
            return false;
        }
        self.mission_survives(&project.design, "earth_surface", mission, payload_kg)
    }

    /// Whether the company could fly this mission as it stands: on one
    /// design, or for a sample by a saved script.
    pub fn can_fly_mission(&self, mission: &crate::contract::Mission, payload_kg: f64) -> bool {
        match mission.collect {
            Some(_) => self.script_for_mission(mission, payload_kg).is_some(),
            None => self.player_company.rocket_projects.iter().any(|rp| self.mission_can_serve(rp, mission, payload_kg)),
        }
    }

    /// Every project that can serve this delivery.
    pub fn capable_projects_for(
        &self, destination: &str, payload_kg: f64,
    ) -> Vec<RocketProjectId> {
        self.capable_projects_for_mission(&crate::contract::Mission::to(destination), payload_kg)
    }

    /// `capable_projects_for` for a whole mission.
    pub fn capable_projects_for_mission(
        &self, mission: &crate::contract::Mission, payload_kg: f64,
    ) -> Vec<RocketProjectId> {
        self.player_company.rocket_projects.iter()
            .filter(|rp| self.mission_can_serve(rp, mission, payload_kg))
            .map(|rp| rp.project_id)
            .collect()
    }

    /// Built rockets from `capable` that aren't already spoken for.
    ///
    /// The bid engine refuses to commit stock it hasn't got, and the
    /// contract list colours by the same number, so a row is only white
    /// when a bid would actually follow it.
    pub fn free_capable_stock(&self, capable: &[RocketProjectId]) -> usize {
        let capable_stock = self.player_company.manufacturing.inventory.rockets.iter()
            .filter(|r| capable.contains(&r.rocket_project_id))
            .count();
        let committed = self.player_accepted_unflown()
            + self.available_contracts.iter().filter(|c| c.player_bid.is_some()).count();
        capable_stock.saturating_sub(committed)
    }

    /// Toggle between paused and the last non-paused speed.
    pub fn toggle_pause(&mut self) {
        if self.speed == GameSpeed::Paused {
            self.speed = self.previous_speed;
        } else {
            self.previous_speed = self.speed;
            self.speed = GameSpeed::Paused;
        }
    }

    /// Set speed (also updates previous_speed so pause toggle remembers it).
    pub fn set_speed(&mut self, speed: GameSpeed) {
        if speed != GameSpeed::Paused {
            self.previous_speed = speed;
        }
        self.speed = speed;
    }
}

#[cfg(test)]
pub(crate) mod tests;
