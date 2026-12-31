use rand::Rng;
use rand::rngs::StdRng;
use serde::{Serialize, Deserialize};

use crate::balance_config::FlawsConfig;

/// Unique identifier for a flaw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FlawId(pub u64);

/// When a flaw can trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[derive(Default)]
pub enum FlawTrigger {
    /// Rolls once when the stage fires (existing behavior).
    #[default]
    PerFlight,
    /// Rolls every day in flight (endurance flaw).
    PerDay,
}


impl FlawTrigger {
    /// Reference mission duration in days for converting activation_chance to daily rate.
    const REFERENCE_DAYS: f64 = 365.0;
}

/// The moment in a flight a flaw gets its roll (22_FLAWS.md §3.12).
/// `Endurance` is the daily roll of a `PerDay` flaw; the rest are
/// events of an ascent or of a later burn, walked in order by
/// `launch::ascent_events`. A rocket flaw also names the stage group
/// whose hardware it lives on (`Flaw::stage_group`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FlawPhase {
    /// Engines start: igniters, start transients, pressurisation.
    Ignition,
    /// Peak aerodynamic load on an atmospheric ascent. Never rolled
    /// leaving an airless body.
    MaxQ,
    /// The stage's engines running.
    #[default]
    Burn,
    /// This stage lets go of what is above it — interstage, pyros,
    /// residual thrust. The lower stage's hardware.
    Separation,
    /// The top stage releases the payload.
    PayloadDeploy,
    /// Atmospheric entry on a surface arrival: the heat shield's moment
    /// (25_2_EDL_CORE.md §2.1). Never rolled landing on an airless body.
    Entry,
    /// Coming down: the chutes in air, the braking burn without.
    Descent,
    /// Touchdown: legs, splashdown, the final burn.
    Landing,
    /// Docking with another craft: finding it, closing and latching on
    /// (28_2_DOCKING_AND_CARGO.md §2).
    Rendezvous,
    /// Wear: the daily `PerDay` roll.
    Endurance,
}

impl FlawPhase {
    /// A phase on the way down: entry, descent or landing.
    pub fn is_edl(self) -> bool {
        matches!(self, FlawPhase::Entry | FlawPhase::Descent | FlawPhase::Landing)
    }

    pub fn word(self) -> &'static str {
        match self {
            FlawPhase::Ignition => "ignition",
            FlawPhase::MaxQ => "max-Q",
            FlawPhase::Burn => "burn",
            FlawPhase::Separation => "separation",
            FlawPhase::PayloadDeploy => "payload deploy",
            FlawPhase::Entry => "entry",
            FlawPhase::Descent => "descent",
            FlawPhase::Landing => "landing",
            FlawPhase::Rendezvous => "rendezvous",
            FlawPhase::Endurance => "endurance",
        }
    }
}

/// What it takes to find a flaw on the ground (22_FLAWS.md §3.1). Each
/// class has its own discovery exponent in `FlawsConfig`; the words of
/// a flaw (its pool entry) decide its class, so "Separation
/// pyrotechnics fire out of sequence" is never a stand find.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FlawExposure {
    /// A component test stand finds it: injectors, pumps, chambers.
    #[default]
    Bench,
    /// A full-up stage test or wet dress finds it: feed lines,
    /// pressurisation, harnesses, pogo.
    Integrated,
    /// Review, simulation or flight finds it: staging, fairing
    /// jettison, upper-stage ignition, slosh, max-Q structure.
    Analysis,
}

impl FlawExposure {
    pub const ALL: [FlawExposure; 3] = [FlawExposure::Bench, FlawExposure::Integrated, FlawExposure::Analysis];

    pub fn word(self) -> &'static str {
        match self {
            FlawExposure::Bench => "bench",
            FlawExposure::Integrated => "integrated",
            FlawExposure::Analysis => "analysis",
        }
    }
}

/// When a flaw's roll is on the table at all (25_2_EDL_CORE.md §5.1):
/// always, or only on a hoverslam whose excess acceleration is over a
/// threshold — and then the harder the further past it. A lander draws
/// hover words and hoverslam words alike; which ones can bite is
/// decided by the landing actually flown.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum Arms {
    #[default]
    Always,
    /// Rolls only when the landing burn's excess over local gravity, in
    /// m/s², is over this; its chance then scales with the excess past
    /// it, up to the hoverslam ceiling.
    HoverslamOver { excess_m_s2: f64 },
}

impl Arms {
    /// For flaw lists: "arms over 5 m/s²", nothing for an always-on flaw.
    pub fn label(&self) -> Option<String> {
        match self {
            Arms::Always => None,
            Arms::HoverslamOver { excess_m_s2 } => Some(format!("arms over {excess_m_s2:.0} m/s²")),
        }
    }
}

/// What happens when a flaw activates during flight.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FlawConsequence {
    /// Fraction of thrust/isp lost (e.g. 0.05 = 5% loss).
    PerformanceDegradation(f64),
    /// The affected engine fails.
    EngineLoss,
    /// The entire stage fails.
    StageLoss,
    /// The launch is called off at first ignition: the flaw is found,
    /// the vehicle goes back to the shelf grounded for the stand-down,
    /// and the contract clock keeps running (22_FLAWS.md §3.3).
    PadAbort { delay_days: u32 },
    /// The vehicle flies nominally but the payload is lost at deploy.
    PayloadLoss,
    /// The part draws this much more bus power, in watts, for the rest
    /// of the flight.
    PowerDraw(f64),
    /// Docking takes this much more delta-v, m/s, from the craft doing
    /// it, or whatever it has left. The dock succeeds all the same.
    ExtraDeltaV(f64),
}

impl FlawConsequence {
    /// Compact wording for engine and rocket flaw lists.
    pub fn short_label(&self) -> String {
        match self {
            FlawConsequence::PerformanceDegradation(frac) =>
                format!("{:.0}% perf loss", frac * 100.0),
            FlawConsequence::EngineLoss => "engine loss".to_string(),
            FlawConsequence::StageLoss => "stage loss".to_string(),
            FlawConsequence::PadAbort { delay_days } => format!("pad abort, {delay_days}-day stand-down"),
            FlawConsequence::PayloadLoss => "payload lost".to_string(),
            FlawConsequence::PowerDraw(w) => format!("+{w:.0} W draw"),
            FlawConsequence::ExtraDeltaV(dv) => format!("+{dv:.0} m/s to dock"),
        }
    }

    /// Compact wording for reactor flaw lists, where "engine loss" means
    /// the reactor shuts down and degradation is lost power.
    pub fn reactor_short_label(&self) -> String {
        match self {
            FlawConsequence::PerformanceDegradation(frac) =>
                format!("{:.0}% power loss", frac * 100.0),
            FlawConsequence::EngineLoss => "reactor shutdown".to_string(),
            FlawConsequence::StageLoss => "stage loss".to_string(),
            other => other.short_label(),
        }
    }
}

impl std::fmt::Display for FlawConsequence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlawConsequence::PerformanceDegradation(frac) =>
                write!(f, "{:.0}% performance loss", frac * 100.0),
            FlawConsequence::EngineLoss => write!(f, "engine loss"),
            FlawConsequence::StageLoss => write!(f, "stage loss"),
            FlawConsequence::PadAbort { delay_days } => write!(f, "pad abort, {delay_days}-day stand-down"),
            FlawConsequence::PayloadLoss => write!(f, "payload lost"),
            FlawConsequence::PowerDraw(w) => write!(f, "+{w:.0} W power draw"),
            FlawConsequence::ExtraDeltaV(dv) => write!(f, "{dv:.0} m/s more to dock"),
        }
    }
}

/// Serde default for the per-project `auto_revise` flag. New projects
/// and projects loaded from pre-M5 saves both get it on.
pub fn auto_revise_default() -> bool {
    true
}

/// What turned a flaw up, for the events log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FoundBy {
    /// A log from before this was recorded.
    #[default]
    Unknown,
    /// A testing cycle on the ground.
    GroundTest,
    /// A testing cycle going through the last flight's data.
    FlightReview,
    /// It fired in flight.
    Flight,
}

impl FoundBy {
    /// As it follows a design's name.
    pub fn words(self) -> &'static str {
        match self {
            FoundBy::Unknown => "",
            FoundBy::GroundTest => ", found by ground testing",
            FoundBy::FlightReview => ", found in the flight review",
            FoundBy::Flight => ", found in flight",
        }
    }
}

/// A latent defect in a design that may activate in flight.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Flaw {
    pub id: FlawId,
    pub description: String,
    pub consequence: FlawConsequence,
    /// Chance per flight (PerFlight) or cumulative over reference duration (PerDay).
    pub activation_chance: f64,
    /// The uniform draw behind this flaw's ground discoverability. The
    /// chance per testing cycle is `discovery_roll^N * sqrt(activation)`
    /// with N the exposure's exponent (`discovery_probability`), kept as
    /// the raw draw so N can change — per class, or for a while after a
    /// flight. (Saves before v7 stored the finished probability.)
    pub discovery_roll: f64,
    pub discovered: bool,
    /// When this flaw can trigger.
    #[serde(default)]
    pub trigger: FlawTrigger,
    /// The flight event this flaw rolls at. Pre-v6 saves get it from
    /// `assign_legacy_phase`.
    #[serde(default)]
    pub phase: FlawPhase,
    /// Rocket flaws: the stage group whose hardware this is, clamped to
    /// the design's groups when rolled. `None` for engine, reactor and
    /// endurance flaws.
    #[serde(default)]
    pub stage_group: Option<usize>,
    /// What finds it on the ground. Pre-v7 saves get it from
    /// `assign_legacy_exposure`.
    #[serde(default)]
    pub exposure: FlawExposure,
    /// When it can roll at all: always, or on a hoverslam over a
    /// threshold (25_2_EDL_CORE.md §5.1).
    #[serde(default)]
    pub arms: Arms,
}

impl Flaw {
    /// Whether this is a flyback booster's flaw on its way back: a way
    /// down on the first group of several. A lander's are on its last.
    pub fn is_booster_return(&self, stage_groups: usize) -> bool {
        stage_groups > 1 && self.stage_group == Some(0) && self.phase.is_edl()
    }

    /// The piece of EDL hardware this flaw on the way down is about
    /// (`edl::edl_items`); `None` for any other flaw, a booster's own
    /// way back included.
    pub fn edl_item(&self) -> Option<Feature> {
        const ITEMS: [Feature; 4] = [Feature::LandingBurn, Feature::Legs, Feature::HeatShield, Feature::Parachute];
        let entry = entry_for_description(&self.description).filter(|_| self.phase.is_edl())?;
        entry.requires.iter().copied().find(|r| ITEMS.contains(r))
    }

    /// For PerDay flaws, convert activation_chance to a daily rate.
    /// For PerFlight flaws, returns activation_chance unchanged.
    pub fn daily_rate(&self) -> f64 {
        match self.trigger {
            FlawTrigger::PerFlight => self.activation_chance,
            FlawTrigger::PerDay => {
                // activation_chance = 1 - (1 - daily_rate)^365
                // daily_rate = 1 - (1 - activation_chance)^(1/365)
                1.0 - (1.0 - self.activation_chance).powf(1.0 / FlawTrigger::REFERENCE_DAYS)
            }
        }
    }

    /// Chance per testing cycle of finding this flaw, at discovery
    /// exponent `exponent` (its exposure's, or a flight review's).
    pub fn discovery_probability(&self, exponent: f64) -> f64 {
        self.discovery_roll.powf(exponent) * self.activation_chance.sqrt()
    }

    /// Give a flaw from before exposures existed the class its own words
    /// carry in the pools, else the domain's default: engines and
    /// reactors test on a stand, a rocket's problems are integration.
    pub fn assign_legacy_exposure(&mut self, is_rocket: bool) {
        self.exposure = exposure_for_description(&self.description)
            .unwrap_or(if is_rocket { FlawExposure::Integrated } else { FlawExposure::Bench });
    }

    /// Where and when it bites, for lists: "S2 separation" for a rocket
    /// flaw, the phase word alone for an engine's.
    pub fn phase_label(&self) -> String {
        let at = match self.stage_group {
            Some(g) => format!("S{} {}", g + 1, self.phase.word()),
            None => self.phase.word().to_string(),
        };
        match self.arms.label() {
            Some(arms) => format!("{at}, {arms}"),
            None => at,
        }
    }

    /// Give a flaw from before phases existed its phase and, for a rocket
    /// flaw, its stage group. The phase comes from the description's pool
    /// entry when the text is still one of ours (it always was until the
    /// pools were retagged), else `Burn`; the group is drawn from `rng`
    /// (the world seed keyed by flaw id, so a save migrates the same way
    /// every time).
    pub fn assign_legacy_phase(&mut self, is_rocket: bool, stage_groups: usize, rng: &mut StdRng) {
        if self.trigger == FlawTrigger::PerDay {
            self.phase = FlawPhase::Endurance;
            self.stage_group = None;
            return;
        }
        self.phase = phase_for_description(&self.description).unwrap_or_default();
        self.stage_group = is_rocket.then(|| stage_group_for(self.phase, stage_groups, rng));
    }
}

/// The stage group a rocket flaw of `phase` lives on: max-Q is the
/// first stage's, payload deploy, the landing and docking the last's, the rest
/// anywhere.
fn stage_group_for(phase: FlawPhase, stage_groups: usize, rng: &mut StdRng) -> usize {
    let groups = stage_groups.max(1);
    match phase {
        FlawPhase::MaxQ => 0,
        FlawPhase::PayloadDeploy | FlawPhase::Entry | FlawPhase::Descent | FlawPhase::Landing | FlawPhase::Rendezvous => groups - 1,
        _ => rng.gen_range(0..groups),
    }
}

/// The pool entry with this exact text, if any pool has it.
fn entry_for_description(text: &str) -> Option<&'static FlawEntry> {
    ALL_POOLS.iter()
        .flat_map(|pool| pool.degradation.iter().chain(pool.part_loss.iter()).chain(pool.stage_loss.iter())
            .chain(pool.pad_abort.iter()).chain(pool.payload_loss.iter()).chain(pool.power_draw.iter())
            .chain(pool.extra_dv.iter()))
        .find(|e| e.text == text)
}

/// Whether a flaw's words need `feature` — a hoverslam's timing flaws
/// are the ones that require `Feature::Hoverslam`.
/// The phase a pool entry with this exact text carries, if any pool has it.
pub fn phase_for_description(text: &str) -> Option<FlawPhase> {
    entry_for_description(text).map(|e| e.phase)
}

/// The exposure a pool entry with this exact text carries, if any pool has it.
pub fn exposure_for_description(text: &str) -> Option<FlawExposure> {
    entry_for_description(text).map(|e| e.exposure)
}

const ALL_POOLS: [&FlawPool; 9] = [
    &ENGINE_FLAWS, &ENGINE_ENDURANCE_FLAWS, &ELECTRIC_FLAWS, &NUCLEAR_FLAWS, &SOLAR_SAIL_FLAWS,
    &ROCKET_FLAWS, &ROCKET_ENDURANCE_FLAWS, &REACTOR_FLAWS, &REACTOR_ENDURANCE_FLAWS,
];

/// Which kind of design a flaw belongs to. Selects the description
/// pools it is worded from and whether it can be an endurance (`PerDay`)
/// flaw at all — this, with the per-domain complexity that sets the
/// count, is where flaws differ between engines, rockets and reactors.
/// The probability model underneath is shared (`roll_flaw_core`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlawDomain {
    /// An engine; the cycle picks a specialised pool (electric,
    /// nuclear, solar sail) when known.
    Engine(Option<crate::engine::EngineCycle>),
    Rocket,
    Reactor,
}

impl FlawDomain {
    /// Fraction of generated flaws that are `PerDay`. `None` means the
    /// domain has no endurance flaws and draws no trigger roll.
    pub(crate) fn endurance_fraction(self, cfg: &FlawsConfig) -> Option<f64> {
        match self {
            FlawDomain::Engine(_) => None,
            FlawDomain::Rocket => Some(cfg.rocket_endurance_fraction),
            FlawDomain::Reactor => Some(cfg.reactor_endurance_fraction),
        }
    }
}

/// Which entries a flaw may be worded from (25_2_EDL_CORE.md §2.2):
/// any that fit the design, or only those on the way down. A design's
/// EDL items draw their flaws with `Edl`, so a lander's extra risk is a
/// landing risk and not more of the ascent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Words {
    Any,
    Edl,
    /// A flyback booster's words (25_3_REUSE.md §2.7): EDL entries that
    /// need `Feature::BoostBack`, which live on the first group.
    Booster,
    /// A docking port's words (28_2_DOCKING_AND_CARGO.md §2), every one
    /// of them an `ExtraDeltaV`; `Any` never draws that consequence.
    Rendezvous,
}

impl Words {
    fn admits(self, entry: &FlawEntry) -> bool {
        match self {
            Words::Any => true,
            Words::Edl => entry.phase.is_edl() && !entry.is_booster(),
            Words::Booster => entry.is_booster(),
            Words::Rendezvous => entry.phase == FlawPhase::Rendezvous,
        }
    }
}

/// `generate_flaws`'s second count for a flyback booster
/// (25_3_REUSE.md §2.7): `booster_complexity` flaws worded from the way
/// back, every one on the first group, per flight.
pub fn generate_booster_flaws(
    domain: FlawDomain, booster_complexity: u32, stage_groups: usize, features: &[Feature],
    rng: &mut StdRng, next_flaw_id: &mut crate::id::IdAllocator<FlawId>, cfg: &FlawsConfig,
) -> Vec<Flaw> {
    generate_flaws_from(domain, booster_complexity, stage_groups, features, Words::Booster, rng, next_flaw_id, cfg)
}

/// EDL hardware fitted to a finished design: `edl_complexity` flaws on
/// the way down, worded from `items` alone.
pub fn generate_edl_flaws(
    domain: FlawDomain, edl_complexity: u32, stage_groups: usize, items: &[Feature],
    rng: &mut StdRng, next_flaw_id: &mut crate::id::IdAllocator<FlawId>, cfg: &FlawsConfig,
) -> Vec<Flaw> {
    generate_flaws_from(domain, edl_complexity, stage_groups, items, Words::Edl, rng, next_flaw_id, cfg)
}

/// A docking port's own count (28_2_DOCKING_AND_CARGO.md §2):
/// `port_complexity` flaws in docking with it, on the top group.
pub fn generate_rendezvous_flaws(
    domain: FlawDomain, port_complexity: u32, stage_groups: usize, features: &[Feature],
    rng: &mut StdRng, next_flaw_id: &mut crate::id::IdAllocator<FlawId>, cfg: &FlawsConfig,
) -> Vec<Flaw> {
    generate_flaws_from(domain, port_complexity, stage_groups, features, Words::Rendezvous, rng, next_flaw_id, cfg)
}

/// A count of its own, centred on `complexity` and worded from `words`,
/// all per flight. Nothing is drawn, dice included, at zero.
#[allow(clippy::too_many_arguments)]
fn generate_flaws_from(
    domain: FlawDomain, complexity: u32, stage_groups: usize, features: &[Feature], words: Words,
    rng: &mut StdRng, next_flaw_id: &mut crate::id::IdAllocator<FlawId>, cfg: &FlawsConfig,
) -> Vec<Flaw> {
    if complexity == 0 {
        return Vec::new();
    }
    let count = gaussian_sample(complexity as f64, cfg.count_stddev, rng).round().max(0.0) as u32;
    (0..count).map(|_| {
        let id = next_flaw_id.mint();
        generate_single_flaw_from(domain, id, FlawTrigger::PerFlight, stage_groups, features, words, rng, cfg)
    }).collect()
}

/// Generate the flaws of a newly completed design.
///
/// The count is drawn from a gaussian centred on `effective_complexity`
/// (stddev `cfg.count_stddev`), floored at zero. Each flaw then rolls
/// its trigger (domains with endurance flaws only), then the shared
/// probability core, then a description from the domain's pool. A
/// design with EDL items draws a second count centred on
/// `edl_complexity`, every one of them a flaw on the way down (always
/// per flight: nothing wears out while landing); a design without
/// draws nothing more, so its stream is what it always was.
#[allow(clippy::too_many_arguments)]
pub fn generate_flaws(
    domain: FlawDomain,
    effective_complexity: u32,
    edl_complexity: u32,
    stage_groups: usize,
    features: &[Feature],
    rng: &mut StdRng,
    next_flaw_id: &mut crate::id::IdAllocator<FlawId>,
    cfg: &FlawsConfig,
) -> Vec<Flaw> {
    let mean = effective_complexity as f64;
    let count_f = gaussian_sample(mean, cfg.count_stddev, rng);
    let count = count_f.round().max(0.0) as u32;

    let mut flaws: Vec<Flaw> = (0..count).map(|_| {
        let id = next_flaw_id.mint();
        let trigger = match domain.endurance_fraction(cfg) {
            Some(fraction) if rng.gen::<f64>() < fraction => FlawTrigger::PerDay,
            _ => FlawTrigger::PerFlight,
        };
        generate_single_flaw(domain, id, trigger, stage_groups, features, rng, cfg)
    }).collect();
    if edl_complexity > 0 {
        let edl_count = gaussian_sample(edl_complexity as f64, cfg.count_stddev, rng).round().max(0.0) as u32;
        flaws.extend((0..edl_count).map(|_| {
            let id = next_flaw_id.mint();
            generate_single_flaw_from(domain, id, FlawTrigger::PerFlight, stage_groups, features, Words::Edl, rng, cfg)
        }));
    }
    flaws
}

/// The description's pool entry sets the phase, exposure and arming;
/// only entries whose words fit the design's `features` are drawn; a
/// rocket flaw also draws the stage group it lives on from
/// `stage_groups`.
pub fn generate_single_flaw(
    domain: FlawDomain, id: FlawId, trigger: FlawTrigger, stage_groups: usize, features: &[Feature],
    rng: &mut StdRng, cfg: &FlawsConfig,
) -> Flaw {
    generate_single_flaw_from(domain, id, trigger, stage_groups, features, Words::Any, rng, cfg)
}

/// `generate_single_flaw` worded from `words`: the consequence is drawn
/// among the classes that have such words for this design, and the
/// entry among them.
#[allow(clippy::too_many_arguments)]
pub fn generate_single_flaw_from(
    domain: FlawDomain, id: FlawId, trigger: FlawTrigger, stage_groups: usize, features: &[Feature],
    words: Words, rng: &mut StdRng, cfg: &FlawsConfig,
) -> Flaw {
    let pool = FlawPool::for_flaw(domain, trigger);
    let (consequence, activation_chance, discovery_roll) = roll_flaw_core(domain, pool, words, features, rng, cfg);
    let wanted = draw_exposure(&cfg.exposure_mix(domain), rng);
    let entry = pool.pick(&consequence, wanted, features, words, rng);
    let phase = if trigger == FlawTrigger::PerDay { FlawPhase::Endurance } else { entry.phase };
    // A booster's words live on the first group, the way the top
    // stage's EDL words live on the last.
    let stage_group = (domain == FlawDomain::Rocket && trigger == FlawTrigger::PerFlight)
        .then(|| if entry.is_booster() { 0 } else { stage_group_for(phase, stage_groups, rng) });
    // A pad abort is the first stage's moment whatever the words.
    let stage_group = if matches!(consequence, FlawConsequence::PadAbort { .. }) {
        stage_group.map(|_| 0)
    } else {
        stage_group
    };
    Flaw {
        id,
        description: entry.text.to_string(),
        consequence,
        activation_chance,
        discovery_roll,
        discovered: false,
        trigger,
        phase,
        stage_group,
        exposure: entry.exposure,
        arms: entry.arms,
    }
}

/// Draw a consequence from the domain's weights, redrawing without a
/// class the pool has no words for (endurance pools have no pad
/// aborts; reactors lose no payloads) — and, drawing EDL words, without
/// a class that has none fitting the design on the way down. Magnitudes
/// come from the config ranges.
fn draw_consequence(
    domain: FlawDomain, pool: &FlawPool, words: Words, features: &[Feature], rng: &mut StdRng, cfg: &FlawsConfig,
) -> FlawConsequence {
    if words == Words::Rendezvous {
        let [least, most] = cfg.rendezvous_extra_dv_m_s;
        return FlawConsequence::ExtraDeltaV(rng.gen_range(least..most.max(least + 1.0)));
    }
    let mut weights = cfg.consequence_weights(domain);
    let shape = |k: usize, rng: &mut StdRng| match k {
        0 => FlawConsequence::PerformanceDegradation(rng.gen_range(cfg.degradation_min..cfg.degradation_max)),
        1 => FlawConsequence::EngineLoss,
        2 => FlawConsequence::StageLoss,
        3 => FlawConsequence::PadAbort {
            delay_days: rng.gen_range(cfg.pad_abort_delay_days[0]..=cfg.pad_abort_delay_days[1].max(cfg.pad_abort_delay_days[0])),
        },
        4 => FlawConsequence::PayloadLoss,
        _ => FlawConsequence::PowerDraw(rng.gen_range(cfg.power_draw_w[0]..cfg.power_draw_w[1].max(cfg.power_draw_w[0] + 1.0))),
    };
    // A class whose words this pool lacks cannot be drawn.
    for (k, w) in weights.iter_mut().enumerate() {
        let probe = match k { 0 => FlawConsequence::PerformanceDegradation(0.0), 1 => FlawConsequence::EngineLoss,
            2 => FlawConsequence::StageLoss, 3 => FlawConsequence::PadAbort { delay_days: 0 },
            4 => FlawConsequence::PayloadLoss, _ => FlawConsequence::PowerDraw(0.0) };
        let has_words = match words {
            Words::Any => !pool.entries(&probe).is_empty(),
            Words::Edl | Words::Booster | Words::Rendezvous => pool.entries(&probe).iter().any(|e| words.admits(e) && e.fits(features)),
        };
        if !has_words {
            *w = 0.0;
        }
    }
    let total: f64 = weights.iter().filter(|w| **w > 0.0).sum();
    if total <= 0.0 {
        return FlawConsequence::EngineLoss;
    }
    let mut r = rng.gen::<f64>() * total;
    for (k, w) in weights.iter().enumerate() {
        if *w <= 0.0 {
            continue;
        }
        if r < *w {
            return shape(k, rng);
        }
        r -= w;
    }
    shape(2, rng)
}

/// Draw an exposure class from a domain's `[bench, integrated,
/// analysis]` mix. The mix need not sum to one.
fn draw_exposure(mix: &[f64; 3], rng: &mut StdRng) -> FlawExposure {
    let total: f64 = mix.iter().filter(|w| **w > 0.0).sum();
    if total <= 0.0 {
        return FlawExposure::Bench;
    }
    let mut r = rng.gen::<f64>() * total;
    for (weight, exposure) in mix.iter().zip(FlawExposure::ALL) {
        if *weight <= 0.0 {
            continue;
        }
        if r < *weight {
            return exposure;
        }
        r -= weight;
    }
    FlawExposure::Analysis
}

/// Roll the domain-agnostic core of a flaw: its consequence, activation
/// chance, and discovery draw. Shared by engine, rocket, and reactor
/// flaw generation so the probability model stays in one place.
///
/// Consequence weighting: ~50% performance degradation, ~35% engine/part
/// loss, ~15% stage loss. Activation chance is random^2 (skewed low);
/// the discovery draw is a plain uniform, raised to the exposure's
/// exponent and scaled by sqrt(activation) when a cycle rolls it
/// (`Flaw::discovery_probability`).
fn roll_flaw_core(
    domain: FlawDomain, pool: &FlawPool, words: Words, features: &[Feature], rng: &mut StdRng, cfg: &FlawsConfig,
) -> (FlawConsequence, f64, f64) {
    let consequence = draw_consequence(domain, pool, words, features, rng, cfg);

    let activation_chance: f64 = rng.gen::<f64>().powf(cfg.activation_exponent);
    let discovery_roll: f64 = rng.gen();

    (consequence, activation_chance, discovery_roll)
}

/// The words a flaw is described with, drawn uniformly among the
/// entries that fit the design. One pool per (domain, trigger) — and
/// per engine cycle for the cycles whose failure modes are nothing
/// like a chemical engine's.
///
/// Every entry names a *property of the design*, not an event: a flaw is
/// latent, built in and carried until revised, and the trigger decides
/// when it bites. Endurance (`PerDay`) pools read as wear and drift; the
/// rest as things that go wrong during a burn. Each consequence of each
/// pool keeps at least one entry per exposure class that requires
/// nothing, so no design ever finds a cell empty (`pool_coverage`).
#[derive(Debug, Clone, Copy)]
pub struct FlawPool {
    /// `PerformanceDegradation`: the part works worse.
    pub degradation: &'static [FlawEntry],
    /// `EngineLoss`: the part is lost (an engine shuts down, a reactor
    /// SCRAMs) but the stage survives.
    pub part_loss: &'static [FlawEntry],
    /// `StageLoss`: the whole stage is lost.
    pub stage_loss: &'static [FlawEntry],
    /// `PadAbort`: the launch is called off at first ignition. Rocket
    /// and chemical-engine pools; always `Ignition`, stage 1.
    pub pad_abort: &'static [FlawEntry],
    /// `PayloadLoss`: the payload is lost at deploy. Rocket pool only;
    /// always `PayloadDeploy`, the top stage.
    pub payload_loss: &'static [FlawEntry],
    /// `PowerDraw`: the part draws more bus power. Engine and reactor
    /// pools.
    pub power_draw: &'static [FlawEntry],
    /// `ExtraDeltaV`: docking costs more. Rocket pool only; always
    /// `Rendezvous`, the top stage.
    pub extra_dv: &'static [FlawEntry],
}

/// What a flaw's words assume the design has (22_FLAWS.md §3.4). A
/// pressure-fed engine never gets a turbopump flaw, a hypergolic never
/// an igniter flaw, a single-stage vehicle never a separation flaw, and
/// nothing without EDL hardware draws an entry, descent or landing flaw
/// (25_2_EDL_CORE.md §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    Turbopump,
    Preburner,
    GasGenerator,
    Igniter,
    RegenCooling,
    LiquidFeed,
    Cryogenic,
    Hypergolic,
    Solid,
    MultiEngine,
    Boosters,
    UpperStage,
    Fairing,
    /// The top stage carries a heat shield: it enters an atmosphere.
    HeatShield,
    /// The top stage carries parachutes: it descends through air.
    Parachute,
    /// The top stage carries landing legs: it touches down on land.
    Legs,
    /// The top stage lands on its engines: a braking and landing burn.
    LandingBurn,
    /// A first stage flies back after separation (25_3_REUSE.md §2.7):
    /// the flip, the entry burn, the relight at speed, the deck.
    BoostBack,
    /// The top stage carries a docking port (28_2_DOCKING_AND_CARGO.md §2).
    DockingPort,
}

/// What an engine of `cycle` burning `propellants` has for its flaws to
/// be about. Nuclear, electric and sail engines have their own pools
/// whose entries require nothing.
pub fn engine_features(cycle: crate::engine::EngineCycle, propellants: &[crate::propellant::Propellant]) -> Vec<Feature> {
    use crate::engine::EngineCycle;
    use crate::propellant::Propellant;
    let mut f = Vec::new();
    let solid = propellants.len() == 1 && propellants[0] == Propellant::SolidMix;
    if solid {
        f.push(Feature::Solid);
        f.push(Feature::Igniter);
        return f;
    }
    if matches!(cycle, EngineCycle::NuclearThermal | EngineCycle::ElectricPropulsion | EngineCycle::SolarSail) {
        return f;
    }
    f.push(Feature::LiquidFeed);
    f.push(Feature::RegenCooling);
    let hypergolic = propellants.iter().any(|p| matches!(p, Propellant::UDMH | Propellant::NTO));
    if hypergolic { f.push(Feature::Hypergolic) } else { f.push(Feature::Igniter) }
    if propellants.iter().any(|p| p.is_cryogenic()) {
        f.push(Feature::Cryogenic);
    }
    match cycle {
        EngineCycle::GasGenerator => { f.push(Feature::Turbopump); f.push(Feature::GasGenerator); }
        EngineCycle::Expander => f.push(Feature::Turbopump),
        EngineCycle::StagedCombustion | EngineCycle::FullFlow => { f.push(Feature::Turbopump); f.push(Feature::Preburner); }
        _ => {}
    }
    f
}

/// What a vehicle has for its flaws to be about: an upper stage to
/// separate, boosters, more than one engine on a stage, a fairing,
/// cryogenic or any liquid propellant.
pub fn rocket_features(design: &crate::rocket::RocketDesign) -> Vec<Feature> {
    let mut f = Vec::new();
    let stages = || design.stage_groups.iter().flatten();
    if design.stage_groups.len() >= 2 { f.push(Feature::UpperStage); }
    if design.stage_groups.iter().any(|g| g.len() > 1) { f.push(Feature::Boosters); }
    if stages().any(|s| s.engine_count > 1) { f.push(Feature::MultiEngine); }
    if stages().any(|s| s.fairing.is_some()) { f.push(Feature::Fairing); }
    if stages().any(|s| s.engine.propellant_mix.iter().any(|m| m.propellant.is_cryogenic())) { f.push(Feature::Cryogenic); }
    if stages().any(|s| !s.engine.is_solid() && !s.engine.is_low_thrust()) { f.push(Feature::LiquidFeed); }
    if design.stage_groups.last().is_some_and(|g| g.iter().any(|s| s.heat_shield.is_some())) { f.push(Feature::HeatShield); }
    if design.stage_groups.last().is_some_and(|g| g.iter().any(|s| s.legs.is_some())) { f.push(Feature::Legs); }
    if design.stage_groups.last().is_some_and(|g| g.iter().any(|s| s.recovery.is_some())) { f.push(Feature::Parachute); }
    if design.stage_groups.last().is_some_and(|g| g.iter().any(|s| s.landing.is_some())) { f.push(Feature::LandingBurn); }
    if design.stage_groups.first().is_some_and(|g| g.iter().any(|s| s.flyback().is_some())) { f.push(Feature::BoostBack); }
    if design.has_docking_port() { f.push(Feature::DockingPort); }
    f
}

/// One way a flaw can be worded: the flight event those words happen at
/// ("Separation pyrotechnics fire out of sequence" can only bite at
/// separation), what finds it on the ground, and what the design must
/// have for the words to make sense.
#[derive(Debug, Clone, Copy)]
pub struct FlawEntry {
    pub text: &'static str,
    pub phase: FlawPhase,
    pub exposure: FlawExposure,
    pub requires: &'static [Feature],
    /// When the flaw can roll (25_2_EDL_CORE.md §5.1).
    pub arms: Arms,
}

impl FlawEntry {
    /// Words for a flyback booster's way back.
    pub fn is_booster(&self) -> bool {
        self.requires.contains(&Feature::BoostBack)
    }

    /// Whether a design with `features` can have this flaw.
    pub fn fits(&self, features: &[Feature]) -> bool {
        self.requires.iter().all(|r| features.contains(r))
    }
}

const fn e(text: &'static str, phase: FlawPhase, exposure: FlawExposure, requires: &'static [Feature]) -> FlawEntry {
    FlawEntry { text, phase, exposure, requires, arms: Arms::Always }
}

/// A hoverslam entry: `e`, armed only on a landing burn whose excess
/// over local gravity is past `excess_m_s2`.
const fn ea(text: &'static str, phase: FlawPhase, exposure: FlawExposure, requires: &'static [Feature], excess_m_s2: f64) -> FlawEntry {
    FlawEntry { text, phase, exposure, requires, arms: Arms::HoverslamOver { excess_m_s2 } }
}

impl FlawPool {
    /// The entries for a consequence.
    pub fn entries(&self, consequence: &FlawConsequence) -> &'static [FlawEntry] {
        match consequence {
            FlawConsequence::PerformanceDegradation(_) => self.degradation,
            FlawConsequence::EngineLoss => self.part_loss,
            FlawConsequence::StageLoss => self.stage_loss,
            FlawConsequence::PadAbort { .. } => self.pad_abort,
            FlawConsequence::PayloadLoss => self.payload_loss,
            FlawConsequence::PowerDraw(_) => self.power_draw,
            FlawConsequence::ExtraDeltaV(_) => self.extra_dv,
        }
    }

    /// One entry for `consequence` that fits `features` and `words`, of
    /// exposure `wanted` when the pool has one, drawn uniformly. Falls
    /// back to any fitting entry of the consequence, then to any of the
    /// words, and (never, by `pool_coverage`) to any entry at all.
    fn pick(
        &self, consequence: &FlawConsequence, wanted: FlawExposure, features: &[Feature], words: Words, rng: &mut StdRng,
    ) -> &'static FlawEntry {
        let entries = self.entries(consequence);
        let mut fitting: Vec<&'static FlawEntry> = entries.iter().filter(|e| words.admits(e) && e.fits(features)).collect();
        if fitting.is_empty() {
            fitting = entries.iter().filter(|e| words.admits(e)).collect();
        }
        if fitting.is_empty() {
            fitting = entries.iter().collect();
        }
        let matching: Vec<&'static FlawEntry> = fitting.iter().copied().filter(|e| e.exposure == wanted).collect();
        if matching.is_empty() {
            fitting[rng.gen_range(0..fitting.len())]
        } else {
            matching[rng.gen_range(0..matching.len())]
        }
    }

    /// The pool a flaw of `domain` with `trigger` is worded from.
    fn for_flaw(domain: FlawDomain, trigger: FlawTrigger) -> &'static FlawPool {
        use crate::engine::EngineCycle;
        match (domain, trigger) {
            (FlawDomain::Rocket, FlawTrigger::PerDay) => &ROCKET_ENDURANCE_FLAWS,
            (FlawDomain::Rocket, FlawTrigger::PerFlight) => &ROCKET_FLAWS,
            (FlawDomain::Reactor, FlawTrigger::PerDay) => &REACTOR_ENDURANCE_FLAWS,
            (FlawDomain::Reactor, FlawTrigger::PerFlight) => &REACTOR_FLAWS,
            (FlawDomain::Engine(Some(EngineCycle::SolarSail)), FlawTrigger::PerFlight) => &SOLAR_SAIL_FLAWS,
            (FlawDomain::Engine(Some(EngineCycle::ElectricPropulsion)), FlawTrigger::PerFlight) => &ELECTRIC_FLAWS,
            (FlawDomain::Engine(Some(EngineCycle::NuclearThermal)), FlawTrigger::PerFlight) => &NUCLEAR_FLAWS,
            (FlawDomain::Engine(_), FlawTrigger::PerFlight) => &ENGINE_FLAWS,
            (FlawDomain::Engine(_), FlawTrigger::PerDay) => &ENGINE_ENDURANCE_FLAWS,
        }
    }
}

/// Chemical engines during a burn.
pub const ENGINE_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Turbopump seal leak", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Turbopump]),
        e("Injector pattern inefficiency", FlawPhase::Burn, FlawExposure::Bench, &[Feature::LiquidFeed]),
        e("Nozzle cooling channel restriction", FlawPhase::Burn, FlawExposure::Bench, &[Feature::RegenCooling]),
        e("Valve response lag", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Combustion instability at partial throttle", FlawPhase::Burn, FlawExposure::Bench, &[Feature::LiquidFeed]),
        e("Propellant feed pressure oscillation", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Chamber pressure runs below rating", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Gas generator runs fuel-rich, turbine starved", FlawPhase::Burn, FlawExposure::Bench, &[Feature::GasGenerator]),
        e("Preburner mixture drifts hot", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Preburner]),
        e("Grain burn rate below spec in a cold casing", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Solid]),
        e("Nozzle throat erodes faster than modelled", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Thrust vector response lags the autopilot", FlawPhase::Burn, FlawExposure::Integrated, &[]),
    ],
    part_loss: &[
        e("Turbopump bearing fatigue", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Turbopump]),
        e("Combustion chamber hot spot", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Igniter reliability issue", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::Igniter]),
        e("Oxidizer-rich preburner instability", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::Preburner]),
        e("Thermal stress cracking in nozzle", FlawPhase::Burn, FlawExposure::Bench, &[Feature::RegenCooling]),
        e("Main injector face erosion", FlawPhase::Burn, FlawExposure::Bench, &[Feature::LiquidFeed]),
        e("Hypergolic start transient hard enough to crack the chamber", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::Hypergolic]),
        e("Gas generator igniter fouls after a cold soak", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::GasGenerator, Feature::Cryogenic]),
        e("Pump inlet cavitates on low tank pressure", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::Turbopump]),
        e("Case insulation debonds under vibration", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::Solid]),
        e("Engine controller resets on a sensor dropout", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Coolant inlet manifold cracks at full thrust", FlawPhase::Burn, FlawExposure::Integrated, &[]),
    ],
    stage_loss: &[
        e("Propellant feed line vibration failure", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Stage separation bolt stress fracture", FlawPhase::Separation, FlawExposure::Analysis, &[]),
        e("Thrust structure resonance mode", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Ullage gas contamination risk", FlawPhase::Ignition, FlawExposure::Analysis, &[Feature::LiquidFeed]),
        e("Inter-stage electrical harness fault", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Catastrophic combustion instability", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::LiquidFeed]),
        e("Turbine disc overspeeds on a lost load", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Turbopump]),
        e("Preburner burns through into the pump housing", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Preburner]),
        e("Casing joint seal fails at pressure", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::Solid]),
        e("Thrust chamber mount cracks under static load", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Nozzle extension tears away at ignition", FlawPhase::Ignition, FlawExposure::Analysis, &[]),
        e("Fuel-rich start pool ignites outside the chamber", FlawPhase::Ignition, FlawExposure::Analysis, &[Feature::Igniter, Feature::LiquidFeed]),
    ],
    pad_abort: &[
        e("Igniter fails to light on the pad", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::Igniter]),
        e("Start sequence aborts on a slow main valve", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Turbopump spin-up stalls at ignition", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::Turbopump]),
        e("Chamber pressure fails to build, automatic abort", FlawPhase::Ignition, FlawExposure::Bench, &[]),
        e("Hypergolic leak check fails on the pad", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::Hypergolic]),
        e("Gas generator fails to light, pumps never spin", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::GasGenerator]),
    ],
    payload_loss: &[],
    power_draw: &[
        e("Igniter exciter stays powered through the burn", FlawPhase::Burn, FlawExposure::Bench, &[Feature::Igniter]),
        e("Valve actuators draw well over spec", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Engine controller heaters never cycle off", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Gimbal hydraulics run continuously", FlawPhase::Burn, FlawExposure::Integrated, &[]),
    ],
    extra_dv: &[],
};

/// Engines and their plumbing over a long mission.
pub const ENGINE_ENDURANCE_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Thermal cycling degradation", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Sensor drift accumulation", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
        e("Propellant line seal wear", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Attitude control thruster fouling", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Radiator coating degradation", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Reaction wheel bearing wear", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
    ],
    part_loss: &[
        e("Turbopump bearing wear", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::Turbopump]),
        e("Igniter electrode erosion", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::Igniter]),
        e("Fuel valve seat degradation", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Oxidizer seal embrittlement", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::Cryogenic]),
        e("Engine controller memory corruption", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
        e("Regenerative cooling tube fatigue", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::RegenCooling]),
    ],
    stage_loss: &[
        e("Avionics thermal failure", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Battery capacity degradation", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Structural fatigue crack propagation", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Guidance computer memory fault", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
        e("Wiring harness insulation breakdown", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Pressurization system leak", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::LiquidFeed]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[],
    extra_dv: &[],
};

/// Ion and Hall thrusters: grids, cathodes, xenon feed, the PPU.
pub const ELECTRIC_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Ion grid erosion rate higher than expected", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Beam neutralizer current drift", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Discharge chamber magnetic field asymmetry", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Xenon flow controller calibration offset", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Thruster plume divergence angle excessive", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Power processing unit efficiency loss", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    part_loss: &[
        e("Grid short circuit from sputtered material", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Cathode heater element failure", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Xenon isolator valve seizure", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("High-voltage breakdown in PPU", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Discharge chamber wall sputter-through", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Neutralizer keeper electrode erosion", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    stage_loss: &[
        e("Xenon tank pressure regulator failure", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Solar array connection arc fault", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Thruster gimbal mechanism binding", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Power bus overcurrent shutdown", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Propellant management unit leak", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Electromagnetic interference with avionics", FlawPhase::Burn, FlawExposure::Analysis, &[]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[
        e("PPU standby losses higher than spec", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Cathode heater never drops to keep-alive", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Xenon flow controller heaters stay on", FlawPhase::Burn, FlawExposure::Integrated, &[]),
    ],
    extra_dv: &[],
};

/// Nuclear-thermal engines: fuel elements, drums, hydrogen everywhere.
pub const NUCLEAR_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Fuel element hydrogen corrosion", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Reactor power distribution imbalance", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Turbopump hydrogen bearing wear", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Nozzle skirt hydrogen embrittlement", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Moderator element swelling", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Reflector drum actuator lag", FlawPhase::Burn, FlawExposure::Analysis, &[]),
    ],
    part_loss: &[
        e("Fuel element mid-section break", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Control drum servo mechanism failure", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Reactor thermal runaway risk", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Hydrogen leak in reactor pressure vessel", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Neutron poison buildup in fuel elements", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Turbopump seal failure from radiation damage", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    stage_loss: &[
        e("Radiation shielding structural failure", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Reactor SCRAM system false trigger", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Hydrogen tank embrittlement fracture", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Reactor coolant channel blockage", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Uncontrolled criticality excursion risk", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Nozzle detachment from thermal cycling", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[
        e("Control drum actuators hold current continuously", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Instrumentation heaters never cycle off", FlawPhase::Burn, FlawExposure::Integrated, &[]),
    ],
    extra_dv: &[],
};

/// Solar sails: film, booms, deployment.
pub const SOLAR_SAIL_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Sail reflectivity degradation", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Micrometeorite puncture damage", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Sail deployment mechanism binding", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Attitude control vane misalignment", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Sail surface wrinkling", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Solar radiation pressure modeling error", FlawPhase::Burn, FlawExposure::Analysis, &[]),
    ],
    part_loss: &[
        e("Sail boom structural failure", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Complete sail deployment failure", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Sail tearing from thermal stress", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Attitude control system failure", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Sail furling mechanism jam", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Boom hinge seizure", FlawPhase::Burn, FlawExposure::Analysis, &[]),
    ],
    stage_loss: &[
        e("Sail catastrophic tear propagation", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Boom collapse from impact", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Sail jettison mechanism malfunction", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Thermal deformation beyond recovery", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Complete attitude loss from sail asymmetry", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Sail connection point failure", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[],
    extra_dv: &[],
};

/// The vehicle rather than its engines: tankage, structure, separation,
/// avionics, plumbing. An engine project already owns injectors and
/// turbopumps, so a rocket project that borrowed those words read as if
/// you were revising somebody else's work.
pub const ROCKET_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Tank baffle slosh damping insufficient", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::LiquidFeed]),
        e("Aerodynamic fairing drag higher than modelled", FlawPhase::MaxQ, FlawExposure::Analysis, &[Feature::Fairing]),
        e("Guidance loop overcorrects in high winds", FlawPhase::MaxQ, FlawExposure::Analysis, &[]),
        e("Stage mass over budget after assembly", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Thrust vector alignment out of tolerance", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Residual propellant trapped at tank sump", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Pressurant bottle runs cold, tank pressure sags", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Booster thrust imbalance steers the stack", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::Boosters]),
        e("Engine-out trim costs more than budgeted", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::MultiEngine]),
        e("Interstage vents too slowly, upper stage starts in backpressure", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::UpperStage]),
        e("Harness routing picks up vibration noise on the rate gyro", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Tank insulation sheds, extra boiloff before liftoff", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::Cryogenic]),
        e("Heat shield ablates unevenly, entry runs off the corridor", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::HeatShield]),
        e("Parachute reefing line releases late, hard splashdown", FlawPhase::Descent, FlawExposure::Integrated, &[Feature::Parachute]),
        e("Drogue deploys off-axis, capsule swings under the canopy", FlawPhase::Descent, FlawExposure::Analysis, &[Feature::Parachute]),
        e("Throttle valve hysteresis makes the landing burn ragged", FlawPhase::Landing, FlawExposure::Integrated, &[Feature::LandingBurn]),
        e("Landing radar misreads the slope, touchdown off target", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn]),
        e("Landing leg damper bottoms out on touchdown", FlawPhase::Landing, FlawExposure::Integrated, &[Feature::Legs]),
        ea("Landing burn lights a beat late, touchdown harder than rated", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn], 0.0),
        ea("Throttle-up overshoots, vehicle climbs before it settles", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn], 0.0),
        // A flyback booster's way back (25_3_REUSE.md §2.7).
        e("Grid fins stall in the flip, booster enters off-axis", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Entry burn relights late, base heats past its margin", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Cold-gas thrusters run low before the flip completes", FlawPhase::Entry, FlawExposure::Integrated, &[Feature::BoostBack]),
        e("Fins saturate in the transonic, booster drifts off the ship", FlawPhase::Descent, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Entry burn cuts off early, booster comes down hot", FlawPhase::Descent, FlawExposure::Integrated, &[Feature::BoostBack]),
        e("Landing burn lights on two of three, touchdown harder than rated", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Leg crush core bottoms out on the deck", FlawPhase::Landing, FlawExposure::Integrated, &[Feature::BoostBack]),
        ea("Relight at speed hangs a beat, booster settles hard", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::BoostBack], 0.0),
    ],
    part_loss: &[
        e("Propellant feed starves the outboard engine", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::MultiEngine]),
        e("Engine bay overheats without purge flow", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Gimbal actuator mount flexes under load", FlawPhase::MaxQ, FlawExposure::Analysis, &[]),
        e("Pogo suppressor undersized for this stage", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::LiquidFeed]),
        e("Engine mount bolt preload inconsistent", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Feed line collapses under transient pressure", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Booster attach fitting yields under thrust", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::Boosters]),
        e("Upper-stage prevalve sticks in a cold soak", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::UpperStage, Feature::Cryogenic]),
        e("Helium regulator freezes during the burn", FlawPhase::Burn, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Engine controller power bus browns out", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Hydraulic reservoir leaks past a fitting", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Heat shield gap lets plume gas into the aft bay", FlawPhase::Burn, FlawExposure::Analysis, &[Feature::MultiEngine]),
        e("Entry plasma burns through a thruster housing", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::HeatShield]),
        e("Propellant fails to settle before the braking burn, engine starts dry", FlawPhase::Descent, FlawExposure::Integrated, &[Feature::LandingBurn]),
        e("Landing engine ingests debris kicked up at touchdown", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn]),
        ea("Landing engine start hangs on the timed burn, cuts out at the flare", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn], 10.0),
        e("Entry heating cooks a landing engine's igniter", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Landing engine will not relight at speed after the entry burn", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Propellant slosh in the flip starves a landing engine", FlawPhase::Descent, FlawExposure::Integrated, &[Feature::BoostBack]),
    ],
    stage_loss: &[
        e("Interstage buckles under max-Q loading", FlawPhase::MaxQ, FlawExposure::Analysis, &[Feature::UpperStage]),
        e("Separation pyrotechnics fire out of sequence", FlawPhase::Separation, FlawExposure::Analysis, &[Feature::UpperStage]),
        e("Common bulkhead weld porosity", FlawPhase::Burn, FlawExposure::Bench, &[Feature::LiquidFeed]),
        e("Payload fairing fails to jettison cleanly", FlawPhase::Separation, FlawExposure::Analysis, &[Feature::Fairing]),
        e("Tank pressurisation regulator runs away", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Flight computer resets during staging transient", FlawPhase::Separation, FlawExposure::Analysis, &[Feature::UpperStage]),
        e("Booster separation motor fires late, booster recontacts", FlawPhase::Separation, FlawExposure::Analysis, &[Feature::Boosters]),
        e("Residual thrust recontacts the upper stage at separation", FlawPhase::Separation, FlawExposure::Analysis, &[Feature::UpperStage]),
        e("Range telemetry drops out, flight termination triggers", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Tank dome weld fails at flight pressure", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Fuel line coupling leaks into the aft bay and ignites", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Harness connector pulls free at liftoff shock", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Aero loads exceed the fin attachment", FlawPhase::MaxQ, FlawExposure::Analysis, &[]),
        e("Hold-down release jams on one side", FlawPhase::Ignition, FlawExposure::Bench, &[]),
        e("Heat shield bondline fails under peak heating", FlawPhase::Entry, FlawExposure::Integrated, &[Feature::HeatShield]),
        e("Shield-to-backshell seal lets plasma into the aft bay", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::HeatShield]),
        e("Entry attitude control saturates, vehicle tumbles", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::HeatShield]),
        e("Main parachute fails to open on a tangled riser", FlawPhase::Descent, FlawExposure::Integrated, &[Feature::Parachute]),
        e("Parachute mortar fires before the drogue is cut away", FlawPhase::Descent, FlawExposure::Analysis, &[Feature::Parachute]),
        e("Braking burn cuts off early on a bad altimeter reading", FlawPhase::Descent, FlawExposure::Analysis, &[Feature::LandingBurn]),
        e("Landing burn starts late, vehicle hits the ground still braking", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn]),
        e("Landing leg latch fails to lock, vehicle tips over", FlawPhase::Landing, FlawExposure::Integrated, &[Feature::Legs]),
        ea("Landing burn timed off a stale altitude, vehicle impacts under power", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn], 0.0),
        ea("Flip to the landing attitude runs long, burn starts too low", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn], 5.0),
        ea("Engine start transient too slow for the timed burn, hits at speed", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::LandingBurn], 10.0),
        e("Booster tumbles in the flip and breaks up on entry", FlawPhase::Entry, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Entry burn fails to light, booster burns up on the way down", FlawPhase::Entry, FlawExposure::Integrated, &[Feature::BoostBack]),
        e("Grid fin actuator stalls, booster misses the landing zone", FlawPhase::Descent, FlawExposure::Analysis, &[Feature::BoostBack]),
        e("Landing leg latch fails to lock, booster tips over on the deck", FlawPhase::Landing, FlawExposure::Integrated, &[Feature::BoostBack]),
        e("Landing burn runs out of propellant above the deck", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::BoostBack]),
        ea("Booster hits the deck under power on a stale altitude", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::BoostBack], 0.0),
        ea("Flip runs long, landing burn starts too low to arrest the fall", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::BoostBack], 5.0),
    ],
    pad_abort: &[
        e("Hold-down release sensor reads unlatched", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Umbilical retract jams at T-zero", FlawPhase::Ignition, FlawExposure::Integrated, &[]),
        e("Propellant load aborts on a stuck fill valve", FlawPhase::Ignition, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Range safety link drops at T-minus zero", FlawPhase::Ignition, FlawExposure::Analysis, &[]),
        e("Pad abort on a stale pressurant reading", FlawPhase::Ignition, FlawExposure::Bench, &[Feature::LiquidFeed]),
        e("Flight computer fails its pre-launch self-test", FlawPhase::Ignition, FlawExposure::Bench, &[]),
    ],
    payload_loss: &[
        e("Payload adapter release springs stick", FlawPhase::PayloadDeploy, FlawExposure::Analysis, &[]),
        e("Fairing debris strikes the payload", FlawPhase::PayloadDeploy, FlawExposure::Analysis, &[Feature::Fairing]),
        e("Deploy sequencer fires with the stage still rotating", FlawPhase::PayloadDeploy, FlawExposure::Analysis, &[]),
        e("Payload clamp band hangs up", FlawPhase::PayloadDeploy, FlawExposure::Integrated, &[]),
        e("Vibration environment exceeds payload qualification", FlawPhase::PayloadDeploy, FlawExposure::Bench, &[]),
        e("Cargo racks tear loose at touchdown", FlawPhase::Landing, FlawExposure::Integrated, &[Feature::Legs]),
        e("Capsule floods after splashdown, cargo ruined", FlawPhase::Landing, FlawExposure::Analysis, &[Feature::Parachute]),
    ],
    power_draw: &[],
    extra_dv: &[
        e("Docking camera washes out in direct sun", FlawPhase::Rendezvous, FlawExposure::Bench, &[Feature::DockingPort]),
        e("Capture ring rebounds instead of latching", FlawPhase::Rendezvous, FlawExposure::Bench, &[Feature::DockingPort]),
        e("Docking radar loses lock at close range", FlawPhase::Rendezvous, FlawExposure::Integrated, &[Feature::DockingPort]),
        e("Attitude hold hunts during the final approach", FlawPhase::Rendezvous, FlawExposure::Integrated, &[Feature::DockingPort]),
        e("Relative navigation drifts on a long approach", FlawPhase::Rendezvous, FlawExposure::Analysis, &[Feature::DockingPort]),
        e("Braking plumes push the other craft away", FlawPhase::Rendezvous, FlawExposure::Analysis, &[Feature::DockingPort]),
    ],
};

/// The airframe and its systems wearing and drifting in transit —
/// "no micrometeoroid shielding", not "pitting weakened a tank wall".
pub const ROCKET_ENDURANCE_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Tank insulation degrades, boiloff climbs", FlawPhase::Endurance, FlawExposure::Analysis, &[Feature::Cryogenic]),
        e("Star tracker alignment drifts with thermal cycling", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
        e("Attitude control propellant leaks past a seat", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Solar array hinge stiffens, pointing lags", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Thermal coating erodes under UV", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Reaction wheel imbalance grows with hours", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
    ],
    part_loss: &[
        e("Restart accumulator loses pressure over days", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Engine bay heater fails, propellant lines chill", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Ullage motor propellant slowly vents", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Gimbal actuator lubricant migrates in vacuum", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Feed line bellows fatigues on each thermal cycle", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Engine controller watchdog trips intermittently", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
    ],
    stage_loss: &[
        e("No micrometeoroid shielding over the tank wall", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
        e("Battery cell imbalance goes uncorrected", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Harness insulation embrittles and shorts", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Pressurant slowly leaks past a check valve", FlawPhase::Endurance, FlawExposure::Integrated, &[Feature::LiquidFeed]),
        e("Structural adhesive creeps under sustained load", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Flight computer accumulates uncorrected bit flips", FlawPhase::Endurance, FlawExposure::Analysis, &[]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[],
    extra_dv: &[],
};

/// Reactors at power. Degradation reads as lost output; part loss as a
/// shutdown (the reactor trips, not the stage).
pub const REACTOR_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Coolant loop flow restriction", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Radiator fin degradation reduces heat rejection", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Control drum drift derates output", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Fuel element swelling reduces thermal transfer", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Thermoelectric converter efficiency loss", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Partial coolant channel blockage", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    part_loss: &[
        e("Control drum actuator seizure triggers SCRAM", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Coolant pump failure forces reactor shutdown", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Fuel element cladding breach", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Reactor overheats and trips offline", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Neutron poison buildup stalls the core", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Primary coolant loop leak", FlawPhase::Burn, FlawExposure::Integrated, &[]),
    ],
    stage_loss: &[
        e("Reactor pressure vessel rupture", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Uncontrolled criticality excursion", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Radiation shielding structural failure", FlawPhase::Burn, FlawExposure::Analysis, &[]),
        e("Coolant flash-boil breaches the stage", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Thermal runaway destroys the stage", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Reactor debris severs stage structure", FlawPhase::Burn, FlawExposure::Analysis, &[]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[
        e("Coolant pump parasitic draw over spec", FlawPhase::Burn, FlawExposure::Bench, &[]),
        e("Control drum actuators hold current continuously", FlawPhase::Burn, FlawExposure::Integrated, &[]),
        e("Shield heater never cycles off", FlawPhase::Burn, FlawExposure::Bench, &[]),
    ],
    extra_dv: &[],
};

/// Reactors over a long mission: burnup, fouling, embrittlement, creep.
pub const REACTOR_ENDURANCE_FLAWS: FlawPool = FlawPool {
    degradation: &[
        e("Radiator coating erosion degrades heat rejection", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Fuel burnup lowers reactivity over time", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Neutron embrittlement of core structure", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Coolant loop fouling accumulates", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Thermoelectric junction degradation", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Control drum bearing wear derates output", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
    ],
    part_loss: &[
        e("Fuel cladding creep-ruptures after prolonged heat", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Coolant pump bearing wears out and seizes", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Cumulative xenon poisoning stalls the core", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Control-drum actuator fails from thermal cycling", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Primary loop develops a slow coolant leak", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Reactor trips offline on degraded shielding sensors", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
    ],
    stage_loss: &[
        e("Coolant embrittlement leads to pressure-vessel failure", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Long-term radiation damage collapses the structure", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Cumulative thermal fatigue cracks the reactor mount", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Shielding degradation triggers a runaway excursion", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Radiator manifold fatigue ruptures the coolant loop", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
        e("Structural creep severs the stage under load", FlawPhase::Endurance, FlawExposure::Integrated, &[]),
    ],
    pad_abort: &[],
    payload_loss: &[],
    power_draw: &[],
    extra_dv: &[],
};

/// What a flight exercised, granted to the projects whose hardware flew
/// (22_FLAWS.md §3.2): for the next `cycles_left` testing cycles the
/// flaws it covers roll discovery at the flight-review exponent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlightReview {
    pub cycles_left: u32,
    /// The (phase, stage group) events the flight reached. Engine flaws
    /// match on phase alone; rocket flaws on both.
    pub exercised: Vec<(FlawPhase, usize)>,
    /// Whether the flight lasted long enough to review endurance flaws.
    pub endurance: bool,
}

impl FlightReview {
    /// Whether this review covers `flaw`, on a design of `stage_groups`
    /// groups (a rocket flaw's group is clamped the way rolls clamp it).
    pub fn covers(&self, flaw: &Flaw, stage_groups: usize) -> bool {
        if flaw.trigger == FlawTrigger::PerDay {
            return self.endurance;
        }
        let last = stage_groups.saturating_sub(1);
        self.exercised.iter().any(|(phase, group)| {
            *phase == flaw.phase && flaw.stage_group.is_none_or(|g| g.min(last) == *group)
        })
    }
}

/// Roll for flaw discovery during a testing cycle, each undiscovered
/// flaw at the exponent `exponent_of` gives it (its class's, or a flight
/// review's). Returns indices of newly discovered flaws.
pub fn roll_discoveries_with_rng(
    flaws: &mut [Flaw], rng: &mut StdRng, exponent_of: impl Fn(&Flaw) -> f64,
) -> Vec<usize> {
    let mut discovered = Vec::new();
    for (i, flaw) in flaws.iter_mut().enumerate() {
        if !flaw.discovered {
            let roll: f64 = rng.gen();
            if roll < flaw.discovery_probability(exponent_of(flaw)) {
                flaw.discovered = true;
                discovered.push(i);
            }
        }
    }
    discovered
}

/// Sample from a gaussian distribution using Box-Muller transform.
fn gaussian_sample(mean: f64, stddev: f64, rng: &mut StdRng) -> f64 {
    let u1: f64 = rng.gen();
    let u2: f64 = rng.gen();
    let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
    mean + stddev * z
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{test_rng};
    use rand::SeedableRng;


    fn cfg() -> FlawsConfig {
        FlawsConfig::default()
    }

    #[test]
    fn test_generate_flaws_count_near_complexity() {
        // Run many times and check average is near effective_complexity
        let mut total = 0u32;
        let trials = 1000;
        for seed in 0..trials {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
            let flaws = generate_flaws(FlawDomain::Engine(None), 7, 0, 0, &[], &mut rng, &mut next_id, &cfg());
            total += flaws.len() as u32;
        }
        let avg = total as f64 / trials as f64;
        // Should be close to 7 (±1 is fine for 1000 trials)
        assert!((avg - 7.0).abs() < 1.0, "Average flaw count {} should be near 7", avg);
    }

    #[test]
    fn test_generate_flaws_can_be_zero() {
        // With low complexity, some runs should produce zero flaws
        let mut found_zero = false;
        for seed in 0..1000 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
            let flaws = generate_flaws(FlawDomain::Engine(None), 2, 0, 0, &[], &mut rng, &mut next_id, &cfg());
            if flaws.is_empty() {
                found_zero = true;
                break;
            }
        }
        assert!(found_zero, "Should sometimes generate zero flaws at low complexity");
    }

    #[test]
    fn test_flaw_ids_are_sequential() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(10);
        let flaws = generate_flaws(FlawDomain::Engine(None), 6, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        for (i, flaw) in flaws.iter().enumerate() {
            assert_eq!(flaw.id, FlawId(10 + i as u64));
        }
        assert_eq!(next_id.next_raw(), 10 + flaws.len() as u64);
    }

    #[test]
    fn test_flaws_start_undiscovered() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let flaws = generate_flaws(FlawDomain::Engine(None), 8, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        for flaw in &flaws {
            assert!(!flaw.discovered);
        }
    }

    #[test]
    fn test_activation_chance_in_range() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let flaws = generate_flaws(FlawDomain::Engine(None), 9, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        for flaw in &flaws {
            assert!(flaw.activation_chance >= 0.0, "activation_chance should be non-negative");
            assert!(flaw.activation_chance <= 1.0, "activation_chance should be <= 1");
        }
    }

    #[test]
    fn test_activation_chance_skewed_low() {
        // With random^2, most values should be below 0.5
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let flaws = generate_flaws(FlawDomain::Engine(None), 100, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        let below_half = flaws.iter().filter(|f| f.activation_chance < 0.5).count();
        assert!(
            below_half as f64 / flaws.len() as f64 > 0.6,
            "Most activation chances should be below 0.5 (got {}/{})",
            below_half, flaws.len(),
        );
    }

    #[test]
    fn test_discovery_probability_bounded_by_sqrt_activation() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let flaws = generate_flaws(FlawDomain::Engine(None), 9, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        for flaw in &flaws {
            let p = flaw.discovery_probability(cfg().discovery_exponent(flaw.exposure));
            assert!(
                p <= flaw.activation_chance.sqrt() + 0.001,
                "discovery {} should be <= sqrt(activation {}) = {}",
                p, flaw.activation_chance, flaw.activation_chance.sqrt()
            );
            assert!((0.0..=1.0).contains(&flaw.discovery_roll));
        }
    }

    #[test]
    fn test_roll_discoveries() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let mut flaws = generate_flaws(FlawDomain::Engine(None), 8, 0, 0, &[], &mut rng, &mut next_id, &cfg());

        // Force a near-certain discovery on the first flaw for testing
        if !flaws.is_empty() {
            flaws[0].discovery_roll = 1.0;
            flaws[0].activation_chance = 1.0;
            flaws[0].exposure = FlawExposure::Bench;
        }

        // Roll many times — should eventually discover the high-probability flaw
        let mut discovered_first = false;
        for seed in 0..100 {
            let mut roll_rng = StdRng::seed_from_u64(seed + 1000);
            let newly = roll_discoveries_with_rng(&mut flaws, &mut roll_rng, |f| cfg().discovery_exponent(f.exposure));
            if newly.contains(&0) {
                discovered_first = true;
                break;
            }
            // Reset for next attempt
            if !discovered_first {
                flaws[0].discovered = false;
            }
        }
        assert!(discovered_first, "Should discover a flaw with 0.99 probability");
    }

    #[test]
    fn test_consequence_display() {
        assert_eq!(
            FlawConsequence::PerformanceDegradation(0.05).to_string(),
            "5% performance loss"
        );
        assert_eq!(FlawConsequence::EngineLoss.to_string(), "engine loss");
        assert_eq!(FlawConsequence::StageLoss.to_string(), "stage loss");
    }

    #[test]
    fn test_gaussian_distribution() {
        let mut rng = test_rng();
        let samples: Vec<f64> = (0..10000).map(|_| gaussian_sample(7.0, 1.5, &mut rng)).collect();
        let mean: f64 = samples.iter().sum::<f64>() / samples.len() as f64;
        assert!((mean - 7.0).abs() < 0.1, "Gaussian mean {} should be near 7.0", mean);
    }

    #[test]
    fn test_daily_rate_per_flight_unchanged() {
        let flaw = Flaw {
            id: FlawId(1), description: "test".into(),
            consequence: FlawConsequence::EngineLoss,
            activation_chance: 0.5,
            discovery_roll: 0.3,
            discovered: false,
            trigger: FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        assert_eq!(flaw.daily_rate(), 0.5);
    }

    #[test]
    fn test_daily_rate_per_day_conversion() {
        let flaw = Flaw {
            id: FlawId(1), description: "test".into(),
            consequence: FlawConsequence::EngineLoss,
            activation_chance: 0.30,
            discovery_roll: 0.3,
            discovered: false,
            trigger: FlawTrigger::PerDay,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let rate = flaw.daily_rate();
        // 1 - (1 - 0.30)^(1/365) ≈ 0.000977
        assert!(rate > 0.0009 && rate < 0.0011,
            "Daily rate should be ~0.097%/day, got {}", rate);

        // Verify: cumulative over 365 days should recover ~0.30
        let cumulative = 1.0 - (1.0 - rate).powi(365);
        assert!((cumulative - 0.30).abs() < 0.001,
            "Cumulative over 365 days should be ~0.30, got {}", cumulative);
    }

    #[test]
    fn test_rocket_flaws_have_per_day() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let flaws = generate_flaws(FlawDomain::Rocket, 10, 0, 3, &[], &mut rng, &mut next_id, &cfg());
        let per_day_count = flaws.iter().filter(|f| f.trigger == FlawTrigger::PerDay).count();
        // With 30% chance and ~10 flaws, expect ~3 PerDay (allow 0-8 for randomness)
        assert!(per_day_count > 0, "Should have some PerDay flaws");
        assert!(per_day_count < flaws.len(), "Should have some PerFlight flaws too");
    }

    #[test]
    fn test_reactor_flaws_have_endurance_mix() {
        // Reactors run continuously, so ~30% of their flaws are PerDay
        // endurance flaws and the rest PerFlight. Aggregate over seeds so
        // the statistical split is reliable.
        let mut per_day = 0usize;
        let mut per_flight = 0usize;
        for seed in 0..200 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
            for flaw in generate_flaws(FlawDomain::Reactor, 10, 0, 0, &[], &mut rng, &mut next_id, &cfg()) {
                match flaw.trigger {
                    FlawTrigger::PerDay => per_day += 1,
                    FlawTrigger::PerFlight => per_flight += 1,
                }
            }
        }
        assert!(per_day > 0, "reactors should have some PerDay endurance flaws");
        assert!(per_flight > 0, "reactors should have some PerFlight flaws too");
        // Roughly 30% endurance — allow a wide band for randomness.
        let frac = per_day as f64 / (per_day + per_flight) as f64;
        assert!(frac > 0.15 && frac < 0.45, "endurance fraction {} should be ~0.30", frac);
    }

    #[test]
    fn test_reactor_flaws_count_near_complexity() {
        let mut total = 0u32;
        let trials = 1000;
        for seed in 0..trials {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
            let flaws = generate_flaws(FlawDomain::Reactor, 8, 0, 0, &[], &mut rng, &mut next_id, &cfg());
            total += flaws.len() as u32;
        }
        let avg = total as f64 / trials as f64;
        assert!((avg - 8.0).abs() < 1.0, "Average reactor flaw count {} should be near 8", avg);
    }

    #[test]
    fn test_reactor_flaws_ids_sequential_and_undiscovered() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(5);
        let flaws = generate_flaws(FlawDomain::Reactor, 9, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        for (i, flaw) in flaws.iter().enumerate() {
            assert_eq!(flaw.id, FlawId(5 + i as u64));
            assert!(!flaw.discovered);
        }
        assert_eq!(next_id.next_raw(), 5 + flaws.len() as u64);
    }

    #[test]
    fn test_engine_flaws_all_per_flight() {
        let mut rng = test_rng();
        let mut next_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let flaws = generate_flaws(FlawDomain::Engine(None), 10, 0, 0, &[], &mut rng, &mut next_id, &cfg());
        for flaw in &flaws {
            assert_eq!(flaw.trigger, FlawTrigger::PerFlight,
                "Engine flaws should all be PerFlight");
        }
    }
}

#[cfg(test)]
mod description_pool_tests {
    use super::*;
    use rand::SeedableRng;

    fn cfg() -> FlawsConfig {
        crate::balance_config::BalanceConfig::default().flaws
    }

    const ALL_ROCKET_FEATURES: [Feature; 6] = [
        Feature::UpperStage, Feature::Boosters, Feature::MultiEngine, Feature::Fairing,
        Feature::Cryogenic, Feature::LiquidFeed,
    ];
    const ALL_EDL_FEATURES: [Feature; 4] = [
        Feature::HeatShield, Feature::Parachute, Feature::Legs, Feature::LandingBurn,
    ];
    const EDL_PHASES: [FlawPhase; 3] = [FlawPhase::Entry, FlawPhase::Descent, FlawPhase::Landing];

    fn gg_kerolox() -> Vec<Feature> {
        use crate::propellant::Propellant;
        engine_features(crate::engine::EngineCycle::GasGenerator, &[Propellant::LOX, Propellant::RP1])
    }

    /// Every description a rocket project can produce, over enough rolls
    /// to reach every entry in both pools.
    fn all_rocket_descriptions() -> Vec<String> {
        let mut rng = StdRng::seed_from_u64(7);
        let cfg = cfg();
        let mut out = Vec::new();
        for i in 0..2_000u64 {
            let trigger = if i % 2 == 0 { FlawTrigger::PerFlight } else { FlawTrigger::PerDay };
            out.push(generate_single_flaw(FlawDomain::Rocket, FlawId(i), trigger, 3, &ALL_ROCKET_FEATURES, &mut rng, &cfg).description);
        }
        out
    }

    fn all_engine_descriptions() -> Vec<String> {
        let mut rng = StdRng::seed_from_u64(7);
        let cfg = cfg();
        let mut out = Vec::new();
        for i in 0..2_000u64 {
            let trigger = if i % 2 == 0 { FlawTrigger::PerFlight } else { FlawTrigger::PerDay };
            out.push(generate_single_flaw(FlawDomain::Engine(None), FlawId(i), trigger, 0, &gg_kerolox(), &mut rng, &cfg).description);
        }
        out
    }

    /// A rocket project owns tankage, structure, separation and avionics;
    /// an engine project owns injectors and turbopumps. Revising a rocket
    /// used to hand you "Injector pattern inefficiency", which reads as
    /// somebody else's work.
    #[test]
    fn rocket_flaws_never_borrow_engine_internals() {
        let rocket = all_rocket_descriptions();
        let engine = all_engine_descriptions();

        for d in &rocket {
            assert!(!engine.contains(d),
                "rocket flaw {d:?} is also in the engine pool");
        }
        // And the obvious engine-internal words stay out of it.
        for word in ["Injector", "injector", "Turbopump", "turbopump",
                     "Combustion chamber", "preburner", "Nozzle"] {
            assert!(!rocket.iter().any(|d| d.contains(word)),
                "a rocket flaw mentions {word:?}");
        }
    }

    /// Both triggers draw from the rocket pools — the endurance half is
    /// the one a player sees most, since it is what strands a craft.
    #[test]
    fn both_rocket_triggers_have_their_own_pool() {
        let mut rng = StdRng::seed_from_u64(11);
        let cfg = cfg();
        let per_flight: Vec<String> = (0..300u64)
            .map(|i| generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, &ALL_ROCKET_FEATURES, &mut rng, &cfg).description)
            .collect();
        let per_day: Vec<String> = (0..300u64)
            .map(|i| generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerDay, 3, &ALL_ROCKET_FEATURES, &mut rng, &cfg).description)
            .collect();

        assert!(per_flight.iter().any(|d| d.contains("Interstage")
            || d.contains("separation") || d.contains("Separation")),
            "per-flight flaws are staging and burn events");
        assert!(per_day.iter().any(|d| d.contains("boiloff")
            || d.contains("drifts") || d.contains("erodes")),
            "per-day flaws are wear and drift");
        assert!(per_flight.iter().all(|d| !per_day.contains(d)),
            "the two pools stay distinct");
    }

    /// Only the description changed: the probability model is still shared
    /// with engine and reactor flaws.
    #[test]
    fn rocket_flaws_keep_the_shared_probability_core() {
        let cfg = cfg();
        let mut a = StdRng::seed_from_u64(3);
        let mut b = StdRng::seed_from_u64(3);
        let rocket = generate_single_flaw(FlawDomain::Rocket, FlawId(1), FlawTrigger::PerFlight, 3, &[], &mut a, &cfg);
        let engine = generate_single_flaw(FlawDomain::Engine(None), FlawId(1), FlawTrigger::PerFlight, 0, &[], &mut b, &cfg);

        // FlawConsequence has no PartialEq; its Display is faithful enough.
        assert_eq!(rocket.consequence.to_string(), engine.consequence.to_string());
        assert_eq!(rocket.activation_chance, engine.activation_chance);
        assert_eq!(rocket.discovery_roll, engine.discovery_roll);
        assert_ne!(rocket.description, engine.description, "but the words differ");
    }

    /// A rocket flaw is pinned to a stage group and a flight event at
    /// generation; max-Q belongs to the first stage, wear to no stage.
    #[test]
    fn rocket_flaws_live_on_a_stage_at_an_event() {
        let cfg = cfg();
        let mut saw_max_q = false;
        for seed in 0..40u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<FlawId>::starting_at(0);
            for f in generate_flaws(FlawDomain::Rocket, 8, 0, 3, &[], &mut rng, &mut next_id, &cfg) {
                match f.trigger {
                    FlawTrigger::PerDay => {
                        assert_eq!(f.phase, FlawPhase::Endurance);
                        assert_eq!(f.stage_group, None);
                    }
                    FlawTrigger::PerFlight => {
                        assert_ne!(f.phase, FlawPhase::Endurance, "{}", f.description);
                        let g = f.stage_group.expect("a rocket flaw names its stage");
                        assert!(g < 3, "group {g} on a three-group design");
                        if f.phase == FlawPhase::MaxQ {
                            saw_max_q = true;
                            assert_eq!(g, 0, "max-Q is the first stage's moment");
                        }
                    }
                }
            }
            for f in generate_flaws(FlawDomain::Engine(None), 8, 0, 0, &[], &mut rng, &mut next_id, &cfg) {
                assert_eq!(f.stage_group, None, "engine flaws are not pinned to a stage");
            }
        }
        assert!(saw_max_q, "the rocket pool has max-Q entries");
    }

    /// A flaw from before phases existed gets the phase its own words
    /// carry in the pools, and a rocket flaw draws a stage.
    #[test]
    fn legacy_flaws_take_the_phase_of_their_pool_entry() {
        let mut flaw = Flaw {
            id: FlawId(7),
            description: "Separation pyrotechnics fire out of sequence".into(),
            consequence: FlawConsequence::StageLoss,
            activation_chance: 0.2, discovery_roll: 0.1, discovered: false,
            trigger: FlawTrigger::PerFlight,
            phase: FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        };
        let mut rng = StdRng::seed_from_u64(1);
        flaw.assign_legacy_phase(true, 2, &mut rng);
        assert_eq!(flaw.phase, FlawPhase::Separation);
        assert!(matches!(flaw.stage_group, Some(g) if g < 2));

        flaw.description = "Something the pools never said".into();
        flaw.assign_legacy_phase(false, 0, &mut rng);
        assert_eq!(flaw.phase, FlawPhase::Burn);
        assert_eq!(flaw.stage_group, None);

        flaw.trigger = FlawTrigger::PerDay;
        flaw.assign_legacy_phase(true, 2, &mut rng);
        assert_eq!(flaw.phase, FlawPhase::Endurance);
        assert_eq!(flaw.stage_group, None);

        assert_eq!(phase_for_description("Igniter reliability issue"), Some(FlawPhase::Ignition));
    }

    /// Rocket flaws come out mostly integration and analysis, engine
    /// flaws mostly bench, following the per-domain mix; and the class
    /// a flaw carries is its pool entry's.
    #[test]
    fn exposure_follows_the_domain_mix_and_the_entry() {
        let cfg = cfg();
        let mut counts = std::collections::HashMap::<(bool, FlawExposure), usize>::new();
        for seed in 0..60u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<FlawId>::starting_at(0);
            for (is_rocket, domain) in [(true, FlawDomain::Rocket), (false, FlawDomain::Engine(None))] {
                for f in generate_flaws(domain, 8, 0, 3, &[], &mut rng, &mut next_id, &cfg) {
                    assert_eq!(Some(f.exposure), exposure_for_description(&f.description));
                    *counts.entry((is_rocket, f.exposure)).or_default() += 1;
                }
            }
        }
        let share = |is_rocket: bool, x: FlawExposure| {
            let total: usize = FlawExposure::ALL.iter().map(|e| counts.get(&(is_rocket, *e)).copied().unwrap_or(0)).sum();
            counts.get(&(is_rocket, x)).copied().unwrap_or(0) as f64 / total as f64
        };
        assert!(share(false, FlawExposure::Bench) > 0.5, "engines: bench {:.2}", share(false, FlawExposure::Bench));
        assert!(share(true, FlawExposure::Bench) < 0.3, "rockets: bench {:.2}", share(true, FlawExposure::Bench));
        assert!(share(true, FlawExposure::Analysis) > 0.2, "rockets: analysis {:.2}", share(true, FlawExposure::Analysis));
    }

    /// The same draw is a smaller chance for a harder class: an analysis
    /// flaw at exponent 9 is found far less often than a bench flaw at 2.
    #[test]
    fn harder_exposures_discover_slower() {
        let cfg = cfg();
        let flaw = |exposure: FlawExposure| Flaw {
            id: FlawId(1), description: String::new(),
            consequence: FlawConsequence::EngineLoss, activation_chance: 0.25,
            discovery_roll: 0.8, discovered: false, trigger: FlawTrigger::PerFlight,
            phase: FlawPhase::Burn, stage_group: None, exposure, arms: Arms::Always,
        };
        let p = |x: FlawExposure| { let f = flaw(x); f.discovery_probability(cfg.discovery_exponent(x)) };
        assert!((p(FlawExposure::Bench) - 0.8f64.powi(2) * 0.5).abs() < 1e-12);
        assert!(p(FlawExposure::Bench) > p(FlawExposure::Integrated));
        assert!(p(FlawExposure::Integrated) > p(FlawExposure::Analysis));
        assert!((p(FlawExposure::Analysis) - 0.8f64.powf(cfg.discovery_exponent_analysis) * 0.5).abs() < 1e-12);

        let mut legacy = flaw(FlawExposure::Bench);
        legacy.description = "Separation pyrotechnics fire out of sequence".into();
        legacy.assign_legacy_exposure(true);
        assert_eq!(legacy.exposure, FlawExposure::Analysis);
        legacy.description = "never in a pool".into();
        legacy.assign_legacy_exposure(true);
        assert_eq!(legacy.exposure, FlawExposure::Integrated);
        legacy.assign_legacy_exposure(false);
        assert_eq!(legacy.exposure, FlawExposure::Bench);
    }

    /// Every engine the designer can make, and every rocket shape, finds
    /// at least one fitting entry in every (consequence, exposure) cell
    /// of its pools — the mix is never forced onto the wrong class, and
    /// the picker's last-resort fallback never runs.
    #[test]
    fn pool_coverage() {
        use crate::engine_project::PropellantPreset;
        let consequences = [
            FlawConsequence::PerformanceDegradation(0.05), FlawConsequence::EngineLoss, FlawConsequence::StageLoss,
        ];
        // Endurance pools are wear: nothing in them is a bench find, so
        // they only need a fitting entry per consequence.
        let check_with = |pool: &FlawPool, features: &[Feature], what: &str, every_exposure: bool| {
            for c in &consequences {
                let exposures: &[Option<FlawExposure>] = if every_exposure {
                    &[Some(FlawExposure::Bench), Some(FlawExposure::Integrated), Some(FlawExposure::Analysis)]
                } else {
                    &[None]
                };
                for x in exposures {
                    assert!(
                        pool.entries(c).iter().any(|e| e.fits(features) && x.is_none_or(|x| e.exposure == x)),
                        "{what}: no {} entry of exposure {:?} fits {:?}", c.short_label(), x, features,
                    );
                }
            }
        };
        let check = |pool: &FlawPool, features: &[Feature], what: &str| check_with(pool, features, what, true);
        let check_endurance = |pool: &FlawPool, features: &[Feature], what: &str| check_with(pool, features, what, false);
        for preset in [
            PropellantPreset::Kerolox, PropellantPreset::Hydrolox, PropellantPreset::Methalox,
            PropellantPreset::Hypergolic, PropellantPreset::Solid, PropellantPreset::Hydrogen,
            PropellantPreset::Xenon, PropellantPreset::Photon,
        ] {
            for &cycle in preset.compatible_cycles() {
                let features = engine_features(cycle, &preset.propellants());
                let what = format!("{cycle:?} {preset:?}");
                check(FlawPool::for_flaw(FlawDomain::Engine(Some(cycle)), FlawTrigger::PerFlight), &features, &what);
                check_endurance(FlawPool::for_flaw(FlawDomain::Engine(Some(cycle)), FlawTrigger::PerDay), &features, &what);
            }
        }
        for mask in 0..(1u32 << ALL_ROCKET_FEATURES.len()) {
            let features: Vec<Feature> = ALL_ROCKET_FEATURES.iter().enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0).map(|(_, f)| *f).collect();
            check(&ROCKET_FLAWS, &features, "rocket");
            check_endurance(&ROCKET_ENDURANCE_FLAWS, &features, "rocket endurance");
        }
        check(&REACTOR_FLAWS, &[], "reactor");
        check_endurance(&REACTOR_ENDURANCE_FLAWS, &[], "reactor endurance");
    }

    /// Words fit the hardware: no turbopump on a pressure-fed, no igniter
    /// on a hypergolic, no valves on a solid, no separation on a
    /// single-stage vehicle, no fairing flaw without a fairing.
    #[test]
    fn descriptions_fit_the_design() {
        use crate::engine::EngineCycle;
        use crate::propellant::Propellant;
        let cfg = cfg();
        let words = |domain: FlawDomain, groups: usize, features: &[Feature]| -> Vec<String> {
            let mut rng = StdRng::seed_from_u64(11);
            (0..1500u64)
                .map(|i| generate_single_flaw(domain, FlawId(i), FlawTrigger::PerFlight, groups, features, &mut rng, &cfg).description)
                .collect()
        };
        let none_mention = |ws: &[String], bad: &[&str]| {
            for w in ws {
                for b in bad {
                    assert!(!w.to_lowercase().contains(&b.to_lowercase()), "{w:?} mentions {b:?}");
                }
            }
        };
        let pressure_fed = engine_features(EngineCycle::PressureFed, &[Propellant::LOX, Propellant::RP1]);
        none_mention(&words(FlawDomain::Engine(Some(EngineCycle::PressureFed)), 0, &pressure_fed),
            &["Turbopump", "turbine", "pump", "preburner", "gas generator"]);
        let hypergolic = engine_features(EngineCycle::PressureFed, &[Propellant::NTO, Propellant::UDMH]);
        none_mention(&words(FlawDomain::Engine(Some(EngineCycle::PressureFed)), 0, &hypergolic), &["igniter"]);
        let solid = engine_features(EngineCycle::PressureFed, &[Propellant::SolidMix]);
        none_mention(&words(FlawDomain::Engine(Some(EngineCycle::PressureFed)), 0, &solid),
            &["valve", "injector", "feed", "pump", "cooling channel"]);
        let gg = engine_features(EngineCycle::GasGenerator, &[Propellant::LOX, Propellant::RP1]);
        none_mention(&words(FlawDomain::Engine(Some(EngineCycle::GasGenerator)), 0, &gg), &["preburner"]);
        assert!(words(FlawDomain::Engine(Some(EngineCycle::GasGenerator)), 0, &gg).iter().any(|w| w.contains("Turbopump")));

        let single = [Feature::LiquidFeed];
        none_mention(&words(FlawDomain::Rocket, 1, &single), &["separation", "interstage", "fairing", "booster", "upper stage", "outboard"]);
        let full = words(FlawDomain::Rocket, 3, &ALL_ROCKET_FEATURES);
        for needed in ["Separation", "fairing", "Booster"] {
            assert!(full.iter().any(|w| w.contains(needed)), "a full-featured rocket never drew a {needed} flaw");
        }
    }

    /// Entry, descent and landing flaws exist only for hardware that
    /// goes through them: a full-featured launcher never draws one, a
    /// vehicle with every piece of EDL hardware draws all three phases
    /// on its top stage, and every EDL entry names the hardware it
    /// needs (25_2_EDL_CORE.md §2.1).
    #[test]
    fn edl_words_need_edl_hardware() {
        let cfg = cfg();
        let draw = |features: &[Feature]| -> Vec<Flaw> {
            let mut rng = StdRng::seed_from_u64(5);
            (0..1500u64)
                .map(|i| generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, features, &mut rng, &cfg))
                .collect()
        };
        for f in draw(&ALL_ROCKET_FEATURES) {
            assert!(!EDL_PHASES.contains(&f.phase), "a launcher drew {:?}: {}", f.phase, f.description);
        }
        let mut all: Vec<Feature> = ALL_ROCKET_FEATURES.to_vec();
        all.extend(ALL_EDL_FEATURES);
        let lander = draw(&all);
        for phase in EDL_PHASES {
            let at: Vec<&Flaw> = lander.iter().filter(|f| f.phase == phase).collect();
            assert!(!at.is_empty(), "a lander never drew a {phase:?} flaw");
            assert!(at.iter().all(|f| f.stage_group == Some(2)), "{phase:?} flaws live on the top stage");
        }
        for pool in ALL_POOLS {
            for entry in pool.degradation.iter().chain(pool.part_loss).chain(pool.stage_loss)
                .chain(pool.pad_abort).chain(pool.payload_loss).chain(pool.power_draw)
            {
                let edl = EDL_PHASES.contains(&entry.phase);
                let needs = entry.requires.iter().any(|r| ALL_EDL_FEATURES.contains(r) || *r == Feature::BoostBack);
                assert_eq!(edl, needs, "{:?}: an EDL phase and EDL hardware go together", entry.text);
            }
        }
    }

    /// Every word on the way down names one piece of hardware, so a flaw
    /// comes and goes with it (`Flaw::edl_item`).
    #[test]
    fn every_flaw_on_the_way_down_belongs_to_its_hardware() {
        let cfg = cfg();
        let mut rng = crate::test_util::test_rng();
        let mut ids = crate::id::IdAllocator::<FlawId>::starting_at(0);
        for item in [Feature::LandingBurn, Feature::Legs, Feature::HeatShield, Feature::Parachute] {
            for f in generate_edl_flaws(FlawDomain::Rocket, 100, 2, &[item], &mut rng, &mut ids, &cfg) {
                assert_eq!(f.edl_item(), Some(item), "{}", f.description);
            }
        }
        for f in generate_booster_flaws(FlawDomain::Rocket, 100, 2, &[Feature::BoostBack], &mut rng, &mut ids, &cfg) {
            assert_eq!(f.edl_item(), None, "a booster's: {}", f.description);
        }
    }

    /// The ground sees a booster's way back more dimly than a lander's
    /// way down, and a flight that flew it sees both alike.
    #[test]
    fn the_ground_sees_a_boosters_way_back_dimly() {
        use crate::project::DesignProject;
        type Rocket = DesignProject<crate::rocket::RocketDesign>;
        let cfg = cfg();
        assert!(cfg.booster_discovery_penalty > 0.0);
        let mut rng = crate::test_util::test_rng();
        let mut ids = crate::id::IdAllocator::<FlawId>::starting_at(0);
        let mut flaw = generate_booster_flaws(FlawDomain::Rocket, 8, 2, &[Feature::BoostBack], &mut rng, &mut ids, &cfg).remove(0);
        let review = FlightReview { cycles_left: 1, exercised: vec![(flaw.phase, 0), (flaw.phase, 1)], endurance: false };
        let ground = |f: &Flaw| Rocket::discovery_exponent_for(f, None, 2, 0, &cfg);
        let flown = |f: &Flaw| Rocket::discovery_exponent_for(f, Some(&review), 2, 0, &cfg);
        assert!(flaw.is_booster_return(2));
        let (dim, seen) = (ground(&flaw), flown(&flaw));
        flaw.stage_group = Some(1);
        assert!(!flaw.is_booster_return(2), "a lander's");
        assert_eq!(dim, ground(&flaw) + cfg.booster_discovery_penalty);
        assert_eq!(seen, flown(&flaw));
    }

    /// A flyback booster's words (25_3_REUSE.md §2.7) need
    /// `Feature::BoostBack`, live on the first group, and are drawn by
    /// the booster's own count — never by the top stage's EDL draw.
    #[test]
    fn booster_words_live_on_the_first_group() {
        let cfg = cfg();
        let mut all: Vec<Feature> = ALL_ROCKET_FEATURES.to_vec();
        all.extend(ALL_EDL_FEATURES);
        all.push(Feature::BoostBack);
        let mut rng = StdRng::seed_from_u64(3);
        let mut ids = crate::id::IdAllocator::<FlawId>::starting_at(1);
        let booster = generate_booster_flaws(FlawDomain::Rocket, 6, 3, &all, &mut rng, &mut ids, &cfg);
        assert!(booster.len() >= 3, "{}", booster.len());
        for f in &booster {
            assert!(f.phase.is_edl(), "{:?}: {}", f.phase, f.description);
            assert_eq!(f.stage_group, Some(0), "{}", f.description);
            assert_eq!(f.trigger, FlawTrigger::PerFlight);
            assert!(entry_for_description(&f.description).is_some_and(|e| e.is_booster()), "{}", f.description);
        }
        assert!(generate_booster_flaws(FlawDomain::Rocket, 0, 3, &all, &mut rng, &mut ids, &cfg).is_empty());
        // The top stage's EDL draw never picks booster words.
        for i in 0..400u64 {
            let f = generate_single_flaw_from(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, &all, Words::Edl, &mut rng, &cfg);
            assert!(entry_for_description(&f.description).is_some_and(|e| !e.is_booster()), "{}", f.description);
            assert_eq!(f.stage_group, Some(2));
        }
        // A launcher without a flyback never draws them at all.
        let mut launcher: Vec<Feature> = ALL_ROCKET_FEATURES.to_vec();
        launcher.extend(ALL_EDL_FEATURES);
        for i in 0..400u64 {
            let f = generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, &launcher, &mut rng, &cfg);
            assert!(entry_for_description(&f.description).is_some_and(|e| !e.is_booster()), "{}", f.description);
        }
    }

    /// A docking port's words (28_2_DOCKING_AND_CARGO.md §2) come from
    /// its own count alone, cost delta-v and nothing worse, and live on
    /// the top group; a design without a port rolls no dice for one.
    #[test]
    fn rendezvous_words_come_from_the_ports_own_count() {
        use rand::RngCore;
        let cfg = cfg();
        let mut all: Vec<Feature> = ALL_ROCKET_FEATURES.to_vec();
        all.push(Feature::DockingPort);
        let mut rng = StdRng::seed_from_u64(5);
        let mut ids = crate::id::IdAllocator::<FlawId>::starting_at(1);
        let port = generate_rendezvous_flaws(FlawDomain::Rocket, 60, 3, &all, &mut rng, &mut ids, &cfg);
        assert!(port.len() > 50, "{}", port.len());
        let [least, most] = cfg.rendezvous_extra_dv_m_s;
        for f in &port {
            assert_eq!((f.phase, f.stage_group, f.trigger), (FlawPhase::Rendezvous, Some(2), FlawTrigger::PerFlight));
            assert!(matches!(f.consequence, FlawConsequence::ExtraDeltaV(dv) if (least..most).contains(&dv)), "{:?}", f.consequence);
        }
        for exposure in FlawExposure::ALL {
            assert!(port.iter().any(|f| f.exposure == exposure), "{exposure:?}");
        }
        for i in 0..1500u64 {
            let f = generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, &all, &mut rng, &cfg);
            assert_ne!(f.phase, FlawPhase::Rendezvous, "the vehicle's own count never draws {}", f.description);
        }
        let mut untouched = rng.clone();
        assert!(generate_rendezvous_flaws(FlawDomain::Rocket, 0, 3, &all, &mut rng, &mut ids, &cfg).is_empty());
        assert_eq!(rng.next_u64(), untouched.next_u64());
    }

    /// Hoverslam words are landing-burn words with an arming threshold:
    /// a lander's draw holds both hover words (always armed) and
    /// hoverslam words (armed over their excess), and every armed entry
    /// in the pools is a `Landing` word that needs a landing burn
    /// (25_2_EDL_CORE.md §5.1).
    #[test]
    fn hoverslam_words_arm_over_a_threshold() {
        let cfg = cfg();
        let mut all: Vec<Feature> = ALL_ROCKET_FEATURES.to_vec();
        all.extend(ALL_EDL_FEATURES);
        let mut rng = StdRng::seed_from_u64(9);
        let draws: Vec<Flaw> = (0..1500u64)
            .map(|i| generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, &all, &mut rng, &cfg))
            .collect();
        let landing: Vec<&Flaw> = draws.iter().filter(|f| f.phase == FlawPhase::Landing).collect();
        assert!(landing.iter().any(|f| f.arms == Arms::Always), "hover words");
        assert!(landing.iter().any(|f| matches!(f.arms, Arms::HoverslamOver { .. })), "hoverslam words");
        for f in &landing {
            assert_eq!(f.stage_group, Some(2));
        }
        for pool in ALL_POOLS {
            for entry in pool.degradation.iter().chain(pool.part_loss).chain(pool.stage_loss)
                .chain(pool.pad_abort).chain(pool.payload_loss).chain(pool.power_draw)
            {
                if let Arms::HoverslamOver { excess_m_s2 } = entry.arms {
                    assert_eq!(entry.phase, FlawPhase::Landing, "{:?}", entry.text);
                    // A flyback booster lands on its burn by construction.
                    assert!(entry.requires.contains(&Feature::LandingBurn) || entry.requires.contains(&Feature::BoostBack), "{:?}", entry.text);
                    assert!(excess_m_s2 >= 0.0);
                }
            }
        }
        // A design without a landing burn never draws one.
        let mut rng = StdRng::seed_from_u64(9);
        for i in 0..1500u64 {
            let f = generate_single_flaw(FlawDomain::Rocket, FlawId(i), FlawTrigger::PerFlight, 3, &ALL_ROCKET_FEATURES, &mut rng, &cfg);
            assert_eq!(f.arms, Arms::Always, "{}", f.description);
        }
    }

    /// A review covers the events the flight reached: a rocket flaw on
    /// its phase and stage, an engine flaw on its phase, wear only on a
    /// long flight.
    #[test]
    fn a_flight_review_covers_what_flew() {
        let mk = |phase: FlawPhase, group: Option<usize>, trigger: FlawTrigger| Flaw {
            id: FlawId(1), description: String::new(), consequence: FlawConsequence::EngineLoss,
            activation_chance: 0.2, discovery_roll: 0.5, discovered: false, trigger,
            phase, stage_group: group, exposure: FlawExposure::Analysis, arms: Default::default(),
        };
        let review = FlightReview {
            cycles_left: 3,
            exercised: vec![(FlawPhase::Ignition, 0), (FlawPhase::Burn, 0), (FlawPhase::Separation, 0), (FlawPhase::Ignition, 1)],
            endurance: false,
        };
        assert!(review.covers(&mk(FlawPhase::Burn, Some(0), FlawTrigger::PerFlight), 2));
        assert!(!review.covers(&mk(FlawPhase::Burn, Some(1), FlawTrigger::PerFlight), 2), "stage 2 never burned");
        assert!(review.covers(&mk(FlawPhase::Ignition, Some(1), FlawTrigger::PerFlight), 2));
        assert!(review.covers(&mk(FlawPhase::Ignition, None, FlawTrigger::PerFlight), 2), "engine flaws match on phase");
        assert!(!review.covers(&mk(FlawPhase::MaxQ, Some(0), FlawTrigger::PerFlight), 2));
        assert!(!review.covers(&mk(FlawPhase::Endurance, None, FlawTrigger::PerDay), 2));
        let long = FlightReview { endurance: true, ..review.clone() };
        assert!(long.covers(&mk(FlawPhase::Endurance, None, FlawTrigger::PerDay), 2));
        // A stage past the design clamps to the last group, as rolls do.
        assert!(review.covers(&mk(FlawPhase::Burn, Some(7), FlawTrigger::PerFlight), 1));
    }

    /// The new consequences land where they belong: a pad abort is the
    /// first stage's ignition, a payload loss the top stage's deploy,
    /// and wear pools never carry either.
    #[test]
    fn new_consequences_sit_at_their_events() {
        let cfg = cfg();
        let mut saw = [false; 3];
        for seed in 0..80u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut next_id = crate::id::IdAllocator::<FlawId>::starting_at(0);
            for f in generate_flaws(FlawDomain::Rocket, 12, 0, 3, &ALL_ROCKET_FEATURES, &mut rng, &mut next_id, &cfg) {
                match f.consequence {
                    FlawConsequence::PadAbort { delay_days } => {
                        saw[0] = true;
                        assert_eq!((f.phase, f.stage_group), (FlawPhase::Ignition, Some(0)), "{}", f.description);
                        assert!((cfg.pad_abort_delay_days[0]..=cfg.pad_abort_delay_days[1]).contains(&delay_days));
                    }
                    FlawConsequence::PayloadLoss => {
                        saw[1] = true;
                        assert_eq!((f.phase, f.stage_group), (FlawPhase::PayloadDeploy, Some(2)), "{}", f.description);
                    }
                    FlawConsequence::PowerDraw(_) => panic!("rockets have no power-draw words"),
                    _ => {}
                }
                if f.trigger == FlawTrigger::PerDay {
                    assert!(matches!(f.consequence,
                        FlawConsequence::PerformanceDegradation(_) | FlawConsequence::EngineLoss | FlawConsequence::StageLoss));
                }
            }
            for f in generate_flaws(FlawDomain::Engine(None), 12, 0, 0, &gg_kerolox(), &mut rng, &mut next_id, &cfg) {
                if let FlawConsequence::PowerDraw(w) = f.consequence {
                    saw[2] = true;
                    assert!(w >= cfg.power_draw_w[0] && w < cfg.power_draw_w[1]);
                    assert_eq!(f.phase, FlawPhase::Burn);
                }
                assert!(!matches!(f.consequence, FlawConsequence::PayloadLoss), "engines lose no payloads");
            }
        }
        assert_eq!(saw, [true, true, true], "pad abort, payload loss and power draw all get drawn");
    }
}
