use serde::{Serialize, Deserialize};

use crate::engine::EngineDesign;
use crate::power::{PowerSource, PowerSourceKind};

/// Unique identifier for a stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StageId(pub u64);

/// A payload fairing that sits on top of a stage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fairing {
    pub mass_kg: f64,
    pub diameter_m: f64,
}

/// How a stage lands on its engines (25_2_EDL_CORE.md §2.3): how many
/// of them light for the final burn, and the body it is designed to come
/// down on — which fixes the gravity the design's hover margin and
/// hoverslam flaws are judged against. A stage without one has no
/// landing burn: on an airless body that is a crash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LandingBurn {
    /// Engines lit for the landing burn, 1..=engine_count.
    pub engines: u32,
    /// The surface the landing is designed for.
    pub on: crate::location::LocationId,
    /// A first stage that comes back after separation and lands on this
    /// burn (25_3_REUSE.md §2.1); `None` for a stage that lands where
    /// the mission ends.
    #[serde(default)]
    pub flyback: Option<Flyback>,
}

/// Where a flyback booster comes down (25_3_REUSE.md §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlybackMode {
    /// Onto a recovery ship downrange: entry and landing burns only.
    Downrange,
    /// Back to the launch site: a boost-back burn as well.
    ReturnToSite,
}

impl FlybackMode {
    pub const ALL: [FlybackMode; 2] = [FlybackMode::Downrange, FlybackMode::ReturnToSite];

    pub fn name(self) -> &'static str {
        match self {
            FlybackMode::Downrange => "downrange",
            FlybackMode::ReturnToSite => "return to site",
        }
    }

    /// The stage line's tag.
    pub fn tag(self) -> &'static str {
        match self {
            FlybackMode::Downrange => "ASDS",
            FlybackMode::ReturnToSite => "RTLS",
        }
    }

    pub fn next(self) -> Option<Self> {
        match self {
            FlybackMode::Downrange => Some(FlybackMode::ReturnToSite),
            FlybackMode::ReturnToSite => None,
        }
    }
}

/// A flyback stage's way back, as last fitted (`edl::fit_flyback`):
/// the mode, the propellant held back for it, and the budget that set
/// the reserve — solved with the staging point it produces
/// (25_3_REUSE.md §2.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flyback {
    pub mode: FlybackMode,
    /// Propellant kept back for the way down, kg: dead mass on the
    /// ascent, what the booster flies back on.
    #[serde(default)]
    pub reserve_kg: f64,
    /// The budget the reserve was solved from; `None` until fitted, or
    /// when the stage cannot hold one (`FlybackBudget::fits`).
    #[serde(default)]
    pub budget: Option<FlybackBudget>,
}

/// What a flyback booster's way back costs, from where it stages
/// (25_3_REUSE.md §2.2). Every figure m/s but the masses and distances.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlybackBudget {
    pub staging_speed_m_s: f64,
    pub staging_altitude_m: f64,
    pub staging_pitch_rad: f64,
    pub downrange_m: f64,
    /// Return to site only: cancel the horizontal speed and come back.
    pub boost_back_m_s: f64,
    /// What brings the return speed down to what the skin survives.
    pub entry_burn_m_s: f64,
    /// The speed the bare skin survives entering at.
    pub skin_speed_m_s: f64,
    /// Killing what is left near the ground, plus the gravity it costs.
    pub landing_burn_m_s: f64,
    /// The three with the margin on.
    pub total_m_s: f64,
    /// The reserve the total comes to at the booster's exhaust velocity.
    pub reserve_kg: f64,
    /// Whether the stage can hold the reserve at all.
    pub fits: bool,
}

/// What a heat shield is rated to enter from (25_2_EDL_CORE.md §2.2):
/// the player picks the class, the shield's mass is solved for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryRating {
    /// Down from a low Mars orbit.
    MarsOrbit,
    /// Straight in from a Mars transfer.
    MarsDirect,
    /// Home from low Earth orbit.
    LeoReturn,
    /// Home from the Moon.
    LunarReturn,
    /// Home from a near-Earth asteroid.
    AsteroidReturn,
}

impl EntryRating {
    pub const ALL: [EntryRating; 5] = [
        EntryRating::MarsOrbit, EntryRating::MarsDirect, EntryRating::LeoReturn,
        EntryRating::LunarReturn, EntryRating::AsteroidReturn,
    ];

    /// The entry speed the shield is rated for, m/s.
    pub fn speed_m_s(self) -> f64 {
        match self {
            EntryRating::MarsOrbit => 4_000.0,
            EntryRating::MarsDirect => 6_000.0,
            EntryRating::LeoReturn => 8_000.0,
            EntryRating::LunarReturn => 11_500.0,
            EntryRating::AsteroidReturn => 12_500.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            EntryRating::MarsOrbit => "Mars orbit",
            EntryRating::MarsDirect => "Mars direct",
            EntryRating::LeoReturn => "LEO return",
            EntryRating::LunarReturn => "lunar return",
            EntryRating::AsteroidReturn => "asteroid return",
        }
    }

    /// The stage line's tag: "hs8" is a shield rated for 8 000 m/s.
    pub fn tag(self) -> String {
        format!("hs{:.0}", self.speed_m_s() / 1_000.0)
    }

    /// A Mars entry is flown in a broad aeroshell rather than a capsule.
    pub fn is_aeroshell(self) -> bool {
        matches!(self, EntryRating::MarsOrbit | EntryRating::MarsDirect)
    }

    /// The next rating up, or `None` past the last: how the designer
    /// cycles `[H]` from no shield through the ratings and round.
    pub fn next(self) -> Option<Self> {
        let i = Self::ALL.iter().position(|r| *r == self).unwrap_or(0);
        Self::ALL.get(i + 1).copied()
    }
}

/// A stage's heat shield: its rating and what that came to when it was
/// last fitted (`Stage::fit_edl`), on this stage's own face and mass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeatShield {
    pub rating: EntryRating,
    /// Solved areal density, kg/m².
    pub areal_density_kg_m2: f64,
    /// Over the stage's base area.
    pub mass_kg: f64,
    /// The heat per m² the shield was sized for: the rating's speed on
    /// the stage as fitted. The flight compares what it actually meets
    /// against this.
    pub rated_heat_j_m2: f64,
}

/// Landing legs, as last fitted: a fraction of the dry mass they carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Legs {
    pub mass_kg: f64,
}

/// What a vehicle docks with (28_2_DOCKING_AND_CARGO.md §1), as fitted:
/// wanted on both sides of a dock, and only good on the top stage. A
/// port of 0 kg belongs to a craft that was in space before ports were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockingPort {
    pub mass_kg: f64,
}

/// The two ways down through air (25_2_EDL_CORE.md §2.2), named by what
/// they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryKind {
    /// The drogue + main package: opens subsonic, so thick air only,
    /// and sized to bring its rated mass to a splashdown on Earth.
    Parachutes,
    /// One disk-gap-band canopy that opens at Mach 2 in thin air, sized
    /// to its rated mass on Mars; on Earth it is a drogue alone.
    SupersonicChute,
}

impl RecoveryKind {
    pub const ALL: [RecoveryKind; 2] = [RecoveryKind::Parachutes, RecoveryKind::SupersonicChute];

    pub fn name(self) -> &'static str {
        match self {
            RecoveryKind::Parachutes => "parachutes",
            RecoveryKind::SupersonicChute => "supersonic chute",
        }
    }

    /// The next kind, or `None` past the last: how `[R]` cycles.
    pub fn next(self) -> Option<Self> {
        match self {
            RecoveryKind::Parachutes => Some(RecoveryKind::SupersonicChute),
            RecoveryKind::SupersonicChute => None,
        }
    }

    pub fn mass_fraction(self, edl: &crate::balance_config::EdlConfig) -> f64 {
        match self {
            RecoveryKind::Parachutes => edl.parachutes_mass_fraction,
            RecoveryKind::SupersonicChute => edl.supersonic_chute_mass_fraction,
        }
    }

    /// The air the canopy is sized on and the speed it brings its rated
    /// mass to there: `(surface id, m/s)`.
    pub fn design_point(self, edl: &crate::balance_config::EdlConfig) -> (&'static str, f64) {
        match self {
            RecoveryKind::Parachutes => ("earth_surface", edl.parachutes_design_speed_m_s),
            RecoveryKind::SupersonicChute => ("mars_surface", edl.supersonic_chute_design_speed_m_s),
        }
    }
}

/// A stage's canopy, as last fitted to its touchdown mass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recovery {
    pub kind: RecoveryKind,
    /// The touchdown mass it was sized for.
    pub rated_mass_kg: f64,
    pub mass_kg: f64,
    /// Canopy drag area, m².
    pub drag_area_m2: f64,
}

/// A rocket stage: structural mass, engines, propellant, optional fairing,
/// and any power sources (batteries, panels, RTGs, etc.).
///
/// The stage holds a reference to its engine design (by clone) and the number of
/// engines of that type. It does NOT own fuel composition — that comes from the engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stage {
    pub id: StageId,
    pub name: String,
    pub engine: EngineDesign,
    pub engine_count: u32,
    pub propellant_mass_kg: f64,
    pub structural_mass_kg: f64,
    pub fairing: Option<Fairing>,
    /// What the tanks and skin are made of (25_1_BODIES.md step 2);
    /// aluminium for every design from before the choice existed.
    #[serde(default)]
    pub material: crate::structure::StructuralMaterial,
    /// Power sources (batteries, solar panels, RTGs…) the player fitted to
    /// this stage. Empty is normal — and empty does not mean unpowered.
    /// Read it through [`Stage::effective_power_sources`] for anything
    /// physical; this field is only the explicit, editable list.
    #[serde(default)]
    pub power_sources: Vec<PowerSource>,
    /// Lands on its engines, with this many of them (25_2_EDL_CORE.md
    /// §2.3). `None` for every design from before landings existed.
    #[serde(default)]
    pub landing: Option<LandingBurn>,
    /// Enters an atmosphere behind this shield (§2.2).
    #[serde(default)]
    pub heat_shield: Option<HeatShield>,
    /// Sets down on these (§2.2).
    #[serde(default)]
    pub legs: Option<Legs>,
    /// Comes down through air under this (§2.2).
    #[serde(default)]
    pub recovery: Option<Recovery>,
    /// Docks with this (28_2_DOCKING_AND_CARGO.md §1).
    #[serde(default)]
    pub docking_port: Option<DockingPort>,
    /// What testing has taken off this stage (27_ROCKET_IMPROVEMENTS.md
    /// §2.2): multipliers the model honours. 1.0 until an improvement
    /// lands.
    #[serde(default)]
    pub refinements: Refinements,
    /// Times this stage has come back from a flight, counted on the
    /// project's design when a booster is recovered: the gate on a
    /// turnaround improvement.
    #[serde(default)]
    pub landings: u32,
    /// What the vehicle's brain draws from this stage, watts: its
    /// computers, radio and attitude control, whatever the stage weighs.
    /// `fit_avionics` puts it on the top stage and nowhere else; zero on
    /// vehicles built before it existed.
    #[serde(default)]
    pub avionics_w: f64,
}

/// Multipliers an improvement leaves on a stage
/// (27_ROCKET_IMPROVEMENTS.md §2.2): on the model's structural mass,
/// on a flown stage's refurbishment work, on its build work. Each 1.0
/// until testing takes something off.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refinements {
    pub structure: f64,
    pub turnaround: f64,
    pub build: f64,
}

impl Default for Refinements {
    fn default() -> Self {
        Refinements { structure: 1.0, turnaround: 1.0, build: 1.0 }
    }
}

impl Stage {
    /// The way back of a flyback stage, if it is one.
    pub fn flyback(&self) -> Option<&Flyback> {
        self.landing.as_ref().and_then(|b| b.flyback.as_ref())
    }

    /// Propellant held back for the way down, kg (25_3_REUSE.md §2.2):
    /// zero for every stage that is not a flyback booster.
    pub fn flyback_reserve_kg(&self) -> f64 {
        self.flyback().map_or(0.0, |f| f.reserve_kg).min(self.propellant_mass_kg).max(0.0)
    }

    /// What the stage may burn on the way up: its tanks less the reserve.
    pub fn usable_propellant_kg(&self) -> f64 {
        (self.propellant_mass_kg - self.flyback_reserve_kg()).max(0.0)
    }

    /// What the stage weighs when its usable propellant is gone: dry
    /// mass plus the reserve it carries home — the "dry" mass every
    /// delta-v and every ascent integration ends a burn at.
    pub fn burnout_mass_kg(&self) -> f64 {
        self.dry_mass_kg() + self.flyback_reserve_kg()
    }

    /// The least thrust the landing engines can hold at touchdown, N:
    /// the lit engines at their cycle's throttle floor. Zero without a
    /// landing burn.
    pub fn landing_min_thrust_n(&self) -> f64 {
        match &self.landing {
            Some(burn) => burn.engines.min(self.engine_count) as f64 * self.engine.thrust_n * self.engine.min_thrust_fraction(),
            None => 0.0,
        }
    }

    /// The stage's power sources as the physics sees them: the explicit
    /// list, or — when the player fitted nothing — the default battery
    /// every stage carries.
    ///
    /// Every mass, supply, capacity and drain calculation goes through
    /// here, so there is no such thing as a stage outside the power
    /// system. A stage used to be exempt when this list was empty, which
    /// made a design with no power sources immortal anywhere in the solar
    /// system.
    pub fn effective_power_sources(&self) -> std::borrow::Cow<'_, [PowerSource]> {
        if self.power_sources.is_empty() {
            std::borrow::Cow::Owned(vec![PowerSource::default_battery_for_stage(self)])
        } else {
            std::borrow::Cow::Borrowed(&self.power_sources)
        }
    }

    /// Dry mass: structural mass, all engines, the fairing if present, the
    /// power sources, the docking port and the EDL hardware.
    ///
    /// The default battery counts toward this — it is real kit, so it shows
    /// up in delta-v and thrust-to-weight like anything else bolted on.
    pub fn dry_mass_kg(&self) -> f64 {
        self.dry_mass_without_edl_kg() + self.edl_mass_kg()
    }

    /// The dry mass the EDL hardware is sized on: everything but the
    /// shield and the legs themselves.
    pub fn dry_mass_without_edl_kg(&self) -> f64 {
        let engine_mass = self.engine.mass_kg * self.engine_count as f64;
        let fairing_mass = self.fairing.as_ref().map_or(0.0, |f| f.mass_kg);
        let power_mass: f64 = self.effective_power_sources().iter().map(|p| p.mass_kg).sum();
        let port_mass = self.docking_port.as_ref().map_or(0.0, |p| p.mass_kg);
        self.structural_mass_kg + engine_mass + fairing_mass + power_mass + port_mass
    }

    /// Heat shield, legs and canopy, kg.
    pub fn edl_mass_kg(&self) -> f64 {
        self.heat_shield.as_ref().map_or(0.0, |h| h.mass_kg)
            + self.legs.as_ref().map_or(0.0, |l| l.mass_kg)
            + self.recovery.as_ref().map_or(0.0, |r| r.mass_kg)
    }

    /// The body's diameter, m: the tanks' at the tank fineness for a
    /// stage that stays in space, or the blunt body of a stage that
    /// enters an atmosphere — tanks plus dry kit at the bulk density,
    /// at the capsule fineness (25_2_EDL_CORE.md §2.2).
    pub fn body_diameter_m(&self, bodies: &crate::balance_config::BodiesConfig) -> f64 {
        let Some(fineness) = self.entry_fineness(bodies) else {
            return self.diameter_m(bodies.tank_fineness);
        };
        let v = self.tank_volume_m3() + self.dry_mass_without_edl_kg() / bodies.bulk_density_kg_m3.max(1.0);
        if v <= 0.0 || fineness <= 0.0 {
            return 0.0;
        }
        (4.0 * v / (std::f64::consts::PI * fineness)).cbrt()
    }

    /// The body's length, m: its diameter at the same fineness.
    pub fn body_length_m(&self, bodies: &crate::balance_config::BodiesConfig) -> f64 {
        self.body_diameter_m(bodies) * self.entry_fineness(bodies).unwrap_or(bodies.tank_fineness)
    }

    /// The fineness of a stage that enters air: a capsule's, or a Mars
    /// aeroshell's; `None` for a stage that stays in space.
    fn entry_fineness(&self, bodies: &crate::balance_config::BodiesConfig) -> Option<f64> {
        let shield = self.heat_shield.as_ref()?;
        Some(if shield.rating.is_aeroshell() { bodies.aeroshell_fineness } else { bodies.capsule_fineness })
    }

    /// The face a heat shield covers, m².
    pub fn base_area_m2(&self, bodies: &crate::balance_config::BodiesConfig) -> f64 {
        let d = self.body_diameter_m(bodies);
        std::f64::consts::PI * d * d / 4.0
    }

    /// The structure's areal mass, kg/m²: what is behind the shield to
    /// soak heat, taken as the structure spread over the body's skin (a
    /// cylinder of the body's diameter and fineness, with its ends).
    pub fn skin_kg_per_m2(&self, bodies: &crate::balance_config::BodiesConfig) -> f64 {
        let d = self.body_diameter_m(bodies);
        if d <= 0.0 {
            return 0.0;
        }
        let fineness = self.entry_fineness(bodies).unwrap_or(bodies.tank_fineness);
        let area = std::f64::consts::PI * d * d * (fineness + 0.5);
        self.structural_mass_kg / area
    }

    /// Re-solve the heat shield and the legs for the stage as it is now,
    /// carrying `payload_kg` (25_2_EDL_CORE.md §2.2): the legs a fraction
    /// of the dry mass they hold up, the shield the areal density that
    /// keeps the rating's heat off the wall at the stage's wet mass —
    /// a stage that enters with its landing propellant aboard is as
    /// dense as that, and a lighter entry only runs cooler. Called
    /// whenever the stage changes, like the structure and the bell.
    pub fn fit_edl(&mut self, payload_kg: f64, edl: &crate::balance_config::EdlConfig, bodies: &crate::balance_config::BodiesConfig) {
        let base = self.dry_mass_without_edl_kg();
        if let Some(legs) = self.legs.as_mut() {
            legs.mass_kg = base * edl.legs_mass_fraction;
        }
        let legs_mass = self.legs.as_ref().map_or(0.0, |l| l.mass_kg);
        // The canopy is rated for what comes down under it: the stage
        // wet, its legs and shield, and the payload.
        if let Some(kind) = self.recovery.as_ref().map(|r| r.kind) {
            let shield_mass = self.heat_shield.as_ref().map_or(0.0, |h| h.mass_kg);
            let rated = base + self.propellant_mass_kg + legs_mass + shield_mass + payload_kg;
            let (air, speed) = kind.design_point(edl);
            let drag_area = crate::location::DELTA_V_MAP.surface_properties(air)
                .map_or(0.0, |p| crate::edl::drag_area_for_terminal_velocity(rated, speed, p.gravity_m_s2, p.atmosphere_density, edl));
            self.recovery = Some(Recovery { kind, rated_mass_kg: rated, mass_kg: rated * kind.mass_fraction(edl), drag_area_m2: drag_area });
        }
        let Some(rating) = self.heat_shield.as_ref().map(|h| h.rating) else { return };
        let area = self.base_area_m2(bodies);
        let wall = crate::edl::wall_heat_capacity_j_m2(self.skin_kg_per_m2(bodies), self.material);
        let chute_mass = self.recovery.as_ref().map_or(0.0, |r| r.mass_kg);
        // The shield's own mass is part of what it slows: a few rounds
        // settle it.
        let mut shield_mass = self.heat_shield.as_ref().map_or(0.0, |h| h.mass_kg);
        let mut areal = 0.0;
        let mut heat = 0.0;
        for _ in 0..4 {
            let entry_mass = base + self.propellant_mass_kg + legs_mass + chute_mass + shield_mass + payload_kg;
            let beta = crate::edl::ballistic_coefficient(entry_mass, area, edl);
            heat = crate::edl::entry_heat_j_m2(rating.speed_m_s(), beta, edl);
            areal = crate::edl::shield_areal_density_kg_m2(heat, wall, edl);
            shield_mass = areal * area;
        }
        self.heat_shield = Some(HeatShield { rating, areal_density_kg_m2: areal, mass_kg: shield_mass, rated_heat_j_m2: heat });
    }

    /// What one of this stage's power sources supplies at `sun_distance_au`:
    /// a fuel cell's peak if the stage's engine burns something it can run
    /// on (no solid, no xenon), otherwise the source's steady output.
    pub fn source_supply_w(&self, src: &PowerSource, sun_distance_au: f64) -> f64 {
        match src.kind {
            PowerSourceKind::FuelCell { peak_w, .. } => {
                if crate::power::fuel_cell_can_run_on(&self.engine) { peak_w } else { 0.0 }
            }
            _ => src.steady_output_w(sun_distance_au),
        }
    }

    /// Everything this stage's power sources supply at `sun_distance_au`.
    pub fn supply_w(&self, sun_distance_au: f64) -> f64 {
        self.effective_power_sources().iter()
            .map(|p| self.source_supply_w(p, sun_distance_au))
            .sum()
    }

    /// Battery capacity (kilowatt-days) aboard this stage, the default
    /// battery included when nothing was fitted.
    pub fn battery_capacity_kwd(&self) -> f64 {
        self.effective_power_sources().iter()
            .filter_map(|p| match p.kind {
                PowerSourceKind::Battery => Some(p.capacity_kwd),
                _ => None,
            })
            .sum()
    }

    /// Steady-state housekeeping draw in watts: ~1 W per 10 kg of dry mass
    /// (excluding power sources themselves so adding panels doesn't
    /// increase your own load), plus the avionics if this stage carries
    /// them.
    pub fn housekeeping_w(&self) -> f64 {
        let engine_mass = self.engine.mass_kg * self.engine_count as f64;
        let fairing_mass = self.fairing.as_ref().map_or(0.0, |f| f.mass_kg);
        let bus_mass = self.structural_mass_kg + engine_mass + fairing_mass;
        bus_mass * 0.1 + self.avionics_w // 1 W per 10 kg
    }

    /// Volume of the propellant the stage holds, from the engine's mix
    /// and each propellant's density.
    pub fn tank_volume_m3(&self) -> f64 {
        self.engine.propellant_mix.iter()
            .map(|f| self.propellant_mass_kg * f.mass_fraction / f.propellant.density_kg_per_l())
            .sum::<f64>() / 1000.0
    }

    /// The stage's diameter: what its tank volume needs at the
    /// configured fineness (length over diameter), never chosen
    /// (25_1_BODIES.md step 1). Zero for a stage with no propellant.
    pub fn diameter_m(&self, tank_fineness: f64) -> f64 {
        let v = self.tank_volume_m3();
        if v <= 0.0 || tank_fineness <= 0.0 {
            return 0.0;
        }
        (4.0 * v / (std::f64::consts::PI * tank_fineness)).cbrt()
    }

    /// The bell exit each of this stage's engines may have: the stage's
    /// diameter shared among its engines, `d / √N`. `None` when the
    /// stage has no size to speak of.
    pub fn bell_exit_budget_m(&self, tank_fineness: f64) -> Option<f64> {
        let d = self.diameter_m(tank_fineness);
        (d > 0.0).then(|| d / (self.engine_count.max(1) as f64).sqrt())
    }

    /// Refit the stage's vacuum bell to its own diameter from the
    /// family's base design: the long bell is the largest of the
    /// engine's own rules that still fits under the stage. A sea-level
    /// bell, or a family with no nozzle choice, is left as it is.
    pub fn fit_vacuum_bell(
        &mut self, base: &EngineDesign, nozzle: &crate::balance_config::NozzleConfig, tank_fineness: f64,
    ) {
        if !self.engine.is_vacuum_variant() || base.is_vacuum_variant() {
            return;
        }
        if !crate::engine_project::design_has_nozzle_choice(&self.engine) {
            return;
        }
        self.engine = base.with_vacuum_bell_within(nozzle, self.bell_exit_budget_m(tank_fineness));
    }

    /// Wet mass: dry mass + propellant.
    pub fn wet_mass_kg(&self) -> f64 {
        self.dry_mass_kg() + self.propellant_mass_kg
    }

    /// Total thrust from all engines on this stage (Newtons).
    pub fn total_thrust_n(&self) -> f64 {
        self.engine.thrust_n * self.engine_count as f64
    }

    /// Take the stage out of the vehicle: no engines, no thrust, no
    /// propellant. It stays in its group so stage indices keep lining
    /// up with a flying `Rocket`'s per-stage state.
    pub fn disable(&mut self) {
        self.engine_count = 0;
        self.engine.thrust_n = 0.0;
        self.engine.isp_s = 0.0;
        self.propellant_mass_kg = 0.0;
    }

    /// Propellant mass flow of the whole stage (all engines), kg/s.
    pub fn mass_flow_kg_s(&self) -> f64 {
        self.engine.mass_flow_rate() * self.engine_count as f64
    }

    /// Burn time in seconds (all usable propellant, all engines firing).
    pub fn burn_time_s(&self) -> f64 {
        let flow_rate = self.engine.mass_flow_rate() * self.engine_count as f64;
        if flow_rate <= 0.0 {
            return 0.0;
        }
        self.usable_propellant_kg() / flow_rate
    }

    /// Delta-v this stage provides, given a payload mass sitting above it.
    /// Uses the Tsiolkovsky rocket equation: dv = Ve * ln(m0 / mf)
    /// where m0 = wet + payload, mf = dry + payload.
    pub fn delta_v(&self, payload_mass_kg: f64) -> f64 {
        let m0 = self.wet_mass_kg() + payload_mass_kg;
        let mf = self.burnout_mass_kg() + payload_mass_kg;
        if mf <= 0.0 {
            return 0.0;
        }
        self.engine.exhaust_velocity() * (m0 / mf).ln()
    }
}

// ─── Sizing ──────────────────────────────────────────────────────────
//
// How a stage's tank and structure are chosen for the stack around it.
// Pure functions over `Stage` lists: the rocket designer calls them as
// the player edits, and anything headless — a policy that designs its
// own vehicle — can too (17_3_PHYSICS.md D5).

/// Thrust-to-weight each stage group is sized for at its own ignition.
///
/// The first stage has to lift the stack off the pad, so it wants real
/// margin — real launchers leave the ground between about 1.2 and 1.5.
/// Everything above ignites already moving, so 1.0 is enough to keep it
/// accelerating, and anything more is engine it didn't need.
///
/// Sizing every stage against its own thrust deliberately keeps the
/// answer independent of the designer's payload field: that defaults to
/// a nominal test mass most players never touch, and a rule that solved
/// for a mission delta-v would quietly hang every tank in the vehicle off
/// a number nobody chose.
pub const TARGET_LIFTOFF_TWR: f64 = 1.2;

pub const TARGET_STAGE_TWR: f64 = 1.0;

/// Burn time a side booster is sized to, seconds. A booster in a
/// parallel group cannot be sized by the group's thrust-to-weight — the
/// core and every booster would be solving the same equation, and the
/// first one solved took the whole budget while the rest got the floor.
/// Boosters burn out first and are sized like the real ones: about two
/// minutes of their own thrust, with the core then sized to the TWR
/// target given what the boosters add.
pub const BOOSTER_BURN_SECONDS: f64 = 130.0;

/// Burn time a solid motor is sized to, seconds, wherever it sits: a
/// solid's load is its grain, cast for its burn, not a tank to top up to
/// a thrust-to-weight.
pub const SOLID_BURN_SECONDS: f64 = 100.0;

/// Vacuum delta-v a low-thrust stage is sized towards.
///
/// Spiral transfers out of Earth orbit run roughly 3-8 km/s depending on
/// how far out they go; the middle of that band gives an ion stage a tank
/// that can do its job without dominating the vehicle it rides on.
pub const LOW_THRUST_DV_TARGET: f64 = 6_000.0;

/// Floor and ceiling on an auto-sized tank. The floor keeps a stage the
/// solver can't satisfy (an engine too weak to lift what's above it)
/// visible and editable rather than empty; the ceiling matches the cap
/// the `+` key already enforces.
pub const MIN_AUTOSIZED_PROPELLANT: f64 = 100.0;

pub const MAX_AUTOSIZED_PROPELLANT: f64 = 2_000_000.0;

/// Step size for inline propellant adjustments (`+`/`-` in the
/// designer): ~10 seconds of burn time per press.
pub const PROPELLANT_STEP_BURN_SECONDS: f64 = 10.0;

/// Dry mass a stage would come to with a given propellant load.
///
/// Mirrors `recompute_structural_masses` followed by `Stage::dry_mass_kg`,
/// so the sizing solver prices its candidates exactly the way the designer
/// will price the answer — engines, fairing and power sources included,
/// not just the tank.
pub fn dry_mass_for(
    stage: &Stage, propellant_kg: f64, is_first: bool, interstage_carried_kg: Option<f64>,
) -> f64 {
    let mix: Vec<(crate::propellant::Propellant, f64)> = stage.engine.propellant_mix.iter()
        .map(|f| (f.propellant, f.mass_fraction))
        .collect();
    let structural = crate::structure::compute_structural_mass(
        propellant_kg, &mix, &stage.engine, stage.engine_count, is_first, interstage_carried_kg, stage.material,
    ).total * stage.refinements.structure;
    let mut probe = stage.clone();
    probe.structural_mass_kg = structural;
    probe.dry_mass_kg()
}

/// Choose a propellant load for one stage, in the context of the stack
/// around it.
///
/// Every stage is sized by thrust-to-weight at its own ignition: whatever
/// tank leaves it at `TARGET_LIFTOFF_TWR` off the pad, or
/// `TARGET_STAGE_TWR` once it's already moving. Low-thrust stages are the
/// exception — a TWR target is meaningless for them — and are sized for
/// the spiral they fly instead.
///
/// A stage sized purely by burn time, as this used to be, can come out
/// too small to get what's above it moving. That doesn't show up as a
/// delta-v problem: it shows up as the next stage igniting slow and steep
/// and spending its propellant fighting gravity instead of going
/// sideways. Sizing each stage against what it actually has to lift puts
/// every handover somewhere the vehicle can recover from.
///
/// Solved by bisection because a tank pays for itself twice: propellant
/// mass, and the structure that has to hold it.
pub fn autosize_propellant(
    stage_groups: &[Vec<Stage>],
    group_index: usize,
    inner_index: usize,
    payload_kg: f64,
    launch_from: &str,
) -> f64 {
    let Some(stage) = stage_groups.get(group_index).and_then(|g| g.get(inner_index)) else {
        return MIN_AUTOSIZED_PROPELLANT;
    };
    let is_first = group_index == 0;
    let has_interstage = group_index + 1 < stage_groups.len();

    // Mass of every stage above this group, plus the payload. Fixed while
    // this tank is solved for.
    let stack_above: f64 = stage_groups[group_index + 1..].iter()
        .flat_map(|g| g.iter())
        .map(|s| s.wet_mass_kg())
        .sum::<f64>();
    let mass_above = stack_above + payload_kg;
    // The core of a group carries the interstage; side boosters don't.
    let carried = if has_interstage && inner_index == 0 { Some(stack_above) } else { None };

    // Wet mass of this stage at a candidate propellant load.
    let wet_at = |p: f64| p + dry_mass_for(stage, p, is_first, carried);

    // A solid motor, or a side booster, is sized by burn time: the
    // group's thrust-to-weight is the core's equation, solved with the
    // boosters' thrust and mass already in it.
    if stage.engine.is_solid() || inner_index > 0 {
        let seconds = if stage.engine.is_solid() { SOLID_BURN_SECONDS } else { BOOSTER_BURN_SECONDS };
        let load = stage.mass_flow_kg_s() * seconds;
        return ((load / 100.0).ceil() * 100.0).clamp(MIN_AUTOSIZED_PROPELLANT, MAX_AUTOSIZED_PROPELLANT);
    }

    let target = if stage.engine.is_low_thrust() {
        // Electric propulsion is *defined* by having a thrust-to-weight
        // far below 1 — the delta-v graph routes it from orbit and refuses
        // it the launch edge outright — so sizing it to a TWR target would
        // just floor every ion tank. Size it for the spiral it will
        // actually fly. This is also the case the old flat burn-time rule
        // got worst: 120 seconds of an ion engine's mass flow is grams.
        SizingTarget::DeltaV(LOW_THRUST_DV_TARGET)
    } else {
        // Siblings in the same group fire alongside this stage, so they
        // contribute both thrust and mass.
        let (sibling_thrust, sibling_mass): (f64, f64) = stage_groups[group_index].iter()
            .enumerate()
            .filter(|(si, _)| *si != inner_index)
            .fold((0.0, 0.0), |(t, m), (_, s)| (t + s.total_thrust_n(), m + s.wet_mass_kg()));
        let thrust = stage.total_thrust_n() + sibling_thrust;
        let gravity = crate::location::DELTA_V_MAP.surface_properties(launch_from)
            .map_or(9.81, |p| p.gravity_m_s2);
        if thrust <= 0.0 || gravity <= 0.0 {
            return MIN_AUTOSIZED_PROPELLANT;
        }
        // Ignition mass the target TWR allows, less everything that isn't
        // this stage. What's left is the budget for tank plus propellant.
        let twr = if is_first { TARGET_LIFTOFF_TWR } else { TARGET_STAGE_TWR };
        let budget = thrust / (twr * gravity) - mass_above - sibling_mass;
        SizingTarget::WetMass(budget)
    };

    let achieved = |p: f64| match target {
        SizingTarget::WetMass(_) => wet_at(p),
        SizingTarget::DeltaV(_) => {
            // This stage's own delta-v carrying everything above it —
            // the same expression `Stage::delta_v` evaluates.
            let dry = mass_above + dry_mass_for(stage, p, is_first, carried);
            let wet = dry + p;
            if dry <= 0.0 || wet <= dry {
                0.0
            } else {
                stage.engine.exhaust_velocity() * (wet / dry).ln()
            }
        }
    };
    let goal = match target {
        SizingTarget::WetMass(m) => m,
        SizingTarget::DeltaV(dv) => dv,
    };

    // Both `achieved` functions rise monotonically with propellant, so
    // bisect. If even an empty tank overshoots — an engine too weak to
    // lift what's already above it — the floor is the honest answer, and
    // the designer's TWR column will say why.
    if achieved(MIN_AUTOSIZED_PROPELLANT) >= goal {
        return MIN_AUTOSIZED_PROPELLANT;
    }
    if achieved(MAX_AUTOSIZED_PROPELLANT) <= goal {
        return MAX_AUTOSIZED_PROPELLANT;
    }
    let (mut lo, mut hi) = (MIN_AUTOSIZED_PROPELLANT, MAX_AUTOSIZED_PROPELLANT);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if achieved(mid) <= goal { lo = mid } else { hi = mid }
    }
    let sized = lo;

    // Round *up* to 100 kg, the granularity `+`/`-` moves in. Rounding to
    // nearest would let the answer land under its own target — on a small
    // high-Isp stage the whole solution can be a couple of hundred kg, and
    // dropping to the lower step there costs a fifth of the delta-v.
    ((sized / 100.0).ceil() * 100.0)
        .clamp(MIN_AUTOSIZED_PROPELLANT, MAX_AUTOSIZED_PROPELLANT)
}

/// What `autosize_propellant` is solving for, so the bisection can share
/// one loop across the two rules.
enum SizingTarget {
    /// Total wet mass this stage should come to.
    WetMass(f64),
    /// Delta-v this stage should deliver.
    DeltaV(f64),
}

/// Compute thrust-scaled propellant step size for inline adjustments.
/// Rounded to nearest 100 kg, min 100 kg.
pub fn propellant_step(engine: &EngineDesign, engine_count: u32) -> f64 {
    let raw = engine.mass_flow_rate() * engine_count as f64 * PROPELLANT_STEP_BURN_SECONDS;
    (raw / 100.0).round().max(1.0) * 100.0
}

/// Put the avionics on the core of the top group, the last piece of the
/// vehicle to be let go, and take them off every other stage.
pub fn fit_avionics(stage_groups: &mut [Vec<Stage>]) {
    let top = stage_groups.len().saturating_sub(1);
    for (gi, group) in stage_groups.iter_mut().enumerate() {
        for (si, stage) in group.iter_mut().enumerate() {
            stage.avionics_w = if gi == top && si == 0 { crate::power::AVIONICS_W } else { 0.0 };
        }
    }
}

/// Recompute what each stage carries for its place in the stack: the
/// avionics on the top one, the aero shell on group 0 (exposed to
/// airflow), an interstage on every group but the last.
pub fn recompute_structural_masses(stage_groups: &mut [Vec<Stage>]) {
    // First, since the battery that runs them is part of the wet mass
    // the interstages below carry.
    fit_avionics(stage_groups);
    // Top down: a stage's interstage is sized by the wet mass of the
    // stack above it, which needs that stack's structure settled first.
    let n = stage_groups.len();
    let mut stack_above = 0.0;
    for gi in (0..n).rev() {
        let is_first = gi == 0;
        let has_interstage = gi + 1 < n;
        for (si, stage) in stage_groups[gi].iter_mut().enumerate() {
            let propellant_mix: Vec<(crate::propellant::Propellant, f64)> =
                stage.engine.propellant_mix.iter()
                    .map(|f| (f.propellant, f.mass_fraction))
                    .collect();
            // The core of a group carries the interstage; side boosters don't.
            let carried = if has_interstage && si == 0 { Some(stack_above) } else { None };
            let breakdown = crate::structure::compute_structural_mass(
                stage.propellant_mass_kg,
                &propellant_mix,
                &stage.engine,
                stage.engine_count,
                is_first,
                carried,
                stage.material,
            );
            // Lighter than the model where testing found how.
            stage.structural_mass_kg = breakdown.total * stage.refinements.structure;
        }
        stack_above += stage_groups[gi].iter().map(|s| s.wet_mass_kg()).sum::<f64>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::*;

    /// 25_1_BODIES.md step 2: a stage from before materials existed is
    /// aluminium, which is exactly what it was.
    #[test]
    fn a_stage_without_a_material_is_aluminium() {
        let s = Stage {
            id: StageId(1), name: "S1".into(), engine: test_engine(), engine_count: 1,
            propellant_mass_kg: 1_000.0, structural_mass_kg: 100.0, fairing: None,
            material: crate::structure::StructuralMaterial::Composite, power_sources: Vec::new(), landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let mut json: serde_json::Value = serde_json::to_value(&s).unwrap();
        json.as_object_mut().unwrap().remove("material");
        let back: Stage = serde_json::from_value(json).unwrap();
        assert_eq!(back.material, crate::structure::StructuralMaterial::Aluminium);
    }

    /// 25_1_BODIES.md step 1: a stage is as wide as its tanks need at
    /// the configured fineness. Falcon 9's first stage (411 t kerolox)
    /// comes out 3.7 m (real 3.66); Electron's (9.25 t) 1.05 m (real 1.2).
    /// A shielded stage is a blunt body sized on its whole bulk, not a
    /// slim tank; its shield and legs are solved from the fit and count
    /// in the dry mass; a heavier rating is a heavier shield; the legs
    /// are a fraction of what they hold up.
    #[test]
    fn a_capsule_fits_its_shield_and_legs() {
        use crate::balance_config::{BodiesConfig, EdlConfig};
        let bodies = BodiesConfig::default();
        let edl = EdlConfig::default();
        let mut capsule = Stage {
            id: StageId(1), name: "Capsule".into(),
            engine: crate::test_util::kerolox_engine(1, 20_000.0, 60.0, 300.0), engine_count: 1,
            propellant_mass_kg: 300.0, structural_mass_kg: 1_500.0, fairing: None,
            material: crate::structure::StructuralMaterial::Steel, power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let bare = capsule.dry_mass_kg();
        let slim = capsule.body_diameter_m(&bodies);
        capsule.heat_shield = Some(HeatShield { rating: EntryRating::LeoReturn, areal_density_kg_m2: 0.0, mass_kg: 0.0, rated_heat_j_m2: 0.0 });
        capsule.legs = Some(Legs { mass_kg: 0.0 });
        capsule.fit_edl(500.0, &edl, &bodies);
        let d = capsule.body_diameter_m(&bodies);
        assert!(d > 2.0 * slim, "blunt body {d} m against the tanks' {slim} m");
        assert!((1.5..3.5).contains(&d), "{d}");
        let shield = capsule.heat_shield.as_ref().unwrap();
        assert!(shield.mass_kg > 0.0 && shield.areal_density_kg_m2 > 0.0);
        assert!((shield.mass_kg - shield.areal_density_kg_m2 * capsule.base_area_m2(&bodies)).abs() < 1e-6);
        let legs = capsule.legs.as_ref().unwrap();
        assert!((legs.mass_kg - edl.legs_mass_fraction * capsule.dry_mass_without_edl_kg()).abs() < 1e-9);
        assert!((capsule.dry_mass_kg() - (bare + shield.mass_kg + legs.mass_kg)).abs() < 1e-6);

        let leo_mass = shield.mass_kg;
        capsule.heat_shield.as_mut().unwrap().rating = EntryRating::LunarReturn;
        capsule.fit_edl(500.0, &edl, &bodies);
        assert!(capsule.heat_shield.as_ref().unwrap().mass_kg > leo_mass * 1.5, "a lunar return needs more shield");
        assert_eq!(EntryRating::LeoReturn.tag(), "hs8");
        assert_eq!(EntryRating::AsteroidReturn.next(), None);
    }

    #[test]
    fn diameter_follows_the_tanks() {
        let mut s = Stage {
            id: StageId(1), name: "S1".into(), engine: test_engine(), engine_count: 9,
            propellant_mass_kg: 411_000.0, structural_mass_kg: 0.0, fairing: None, material: crate::structure::StructuralMaterial::Aluminium, power_sources: Vec::new(), landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let d = s.diameter_m(10.0);
        assert!((d - 3.7).abs() < 0.15, "F9 S1 {d}");
        assert!((s.bell_exit_budget_m(10.0).unwrap() - d / 3.0).abs() < 1e-9, "nine engines share the width");
        s.propellant_mass_kg = 9_250.0;
        let d = s.diameter_m(10.0);
        assert!((d - 1.05).abs() < 0.1, "Electron S1 {d}");
        s.propellant_mass_kg = 0.0;
        assert_eq!(s.diameter_m(10.0), 0.0);
        assert!(s.bell_exit_budget_m(10.0).is_none());
    }
    use crate::propellant::Propellant;

    fn test_engine() -> EngineDesign {
        EngineDesign {
            id: EngineId(1),
            name: "TestEngine".into(),
            cycle: EngineCycle::GasGenerator,
            thrust_n: 1_000_000.0,
            mass_kg: 500.0,
            isp_s: 300.0,
            propellant_mix: vec![
                PropellantFraction { propellant: Propellant::LOX, mass_fraction: 0.725 },
                PropellantFraction { propellant: Propellant::RP1, mass_fraction: 0.275 },
            ],
            propulsion: Propulsion::nozzle(9_000_000.0, 10.96, 1.2, false),
        }
    }

    fn test_stage() -> Stage {
        Stage {
            id: StageId(1),
            name: "S1".into(),
            engine: test_engine(),
            engine_count: 1,
            propellant_mass_kg: 20_000.0,
            structural_mass_kg: 1_500.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        }
    }

    /// Mass of the battery a bare stage carries by default. Every dry-mass
    /// figure below includes it: the stage fits no power sources of its own,
    /// so `effective_power_sources` hands it the default kit, and that kit
    /// weighs something.
    fn default_battery_mass(s: &Stage) -> f64 {
        PowerSource::default_battery_for_stage(s).mass_kg
    }

    #[test]
    fn test_dry_mass_no_fairing() {
        let s = test_stage();
        // structural 1500 + 1 engine * 500 = 2000, + the default battery
        assert_eq!(s.dry_mass_kg(), 2000.0 + default_battery_mass(&s));
    }

    #[test]
    fn test_dry_mass_with_fairing() {
        let mut s = test_stage();
        s.fairing = Some(Fairing { mass_kg: 200.0, diameter_m: 4.0 });
        assert_eq!(s.dry_mass_kg(), 2200.0 + default_battery_mass(&s));
    }

    #[test]
    fn test_wet_mass() {
        let s = test_stage();
        assert_eq!(s.wet_mass_kg(), 22_000.0 + default_battery_mass(&s));
    }

    #[test]
    fn test_multi_engine_thrust() {
        let mut s = test_stage();
        s.engine_count = 9;
        assert_eq!(s.total_thrust_n(), 9_000_000.0);
    }

    #[test]
    fn test_multi_engine_dry_mass() {
        let mut s = test_stage();
        s.engine_count = 3;
        // 1500 + 3*500 = 3000, + the default battery
        assert_eq!(s.dry_mass_kg(), 3000.0 + default_battery_mass(&s));
    }

    #[test]
    fn test_burn_time() {
        let s = test_stage();
        let ve = s.engine.exhaust_velocity(); // 300 * 9.80665 ≈ 2941.995
        let flow = s.engine.thrust_n / ve; // 1e6 / 2942 ≈ 339.9
        let expected = 20_000.0 / flow;
        assert!((s.burn_time_s() - expected).abs() < 0.1, "got {}", s.burn_time_s());
    }

    #[test]
    fn test_delta_v_no_payload() {
        let s = test_stage();
        let ve = s.engine.exhaust_velocity();
        // Against the stage's real masses, not the bare 2000/22000: the
        // default battery is part of the dry mass it has to haul.
        let expected = ve * (s.wet_mass_kg() / s.dry_mass_kg()).ln();
        let dv = s.delta_v(0.0);
        assert!((dv - expected).abs() < 1.0, "expected {}, got {}", expected, dv);
        assert!(
            s.dry_mass_kg() > 2_000.0,
            "premise: the default battery is real mass, got {}", s.dry_mass_kg(),
        );
    }

    #[test]
    fn test_delta_v_with_payload() {
        let s = test_stage();
        let ve = s.engine.exhaust_velocity();
        let payload = 5_000.0;
        let expected = ve
            * ((s.wet_mass_kg() + payload) / (s.dry_mass_kg() + payload)).ln();
        let dv = s.delta_v(payload);
        assert!((dv - expected).abs() < 1.0, "expected {}, got {}", expected, dv);
    }

    #[test]
    fn test_more_payload_less_delta_v() {
        let s = test_stage();
        let dv_light = s.delta_v(1_000.0);
        let dv_heavy = s.delta_v(10_000.0);
        assert!(dv_light > dv_heavy);
    }

    /// The avionics are on the top group's core and nowhere else, move
    /// up when a stage goes on top, and draw their power there.
    #[test]
    fn the_top_stage_runs_the_avionics() {
        let fitted = |groups: &[Vec<Stage>]| -> Vec<Vec<f64>> {
            groups.iter().map(|g| g.iter().map(|s| s.avionics_w).collect()).collect()
        };
        let w = crate::power::AVIONICS_W;
        let mut groups = vec![vec![test_stage(), test_stage()], vec![test_stage(), test_stage()]];
        recompute_structural_masses(&mut groups);
        assert_eq!(fitted(&groups), [[0.0, 0.0], [w, 0.0]]);
        let (top, beside) = (&groups[1][0], &groups[1][1]);
        assert!((top.housekeeping_w() - beside.housekeeping_w() - w).abs() < 1e-6);
        assert!(default_battery_mass(top) > default_battery_mass(beside));

        groups.push(vec![test_stage()]);
        recompute_structural_masses(&mut groups);
        assert_eq!(fitted(&groups), [vec![0.0, 0.0], vec![0.0, 0.0], vec![w]]);
    }

    /// 27_ROCKET_IMPROVEMENTS.md step 1: a structure refinement scales
    /// what the model sizes, in the recompute and in the probe the
    /// sizing solver prices with.
    #[test]
    fn a_structure_refinement_lightens_the_model() {
        let mut groups = vec![vec![test_stage()]];
        recompute_structural_masses(&mut groups);
        let plain = groups[0][0].structural_mass_kg;
        groups[0][0].refinements.structure = 0.9;
        recompute_structural_masses(&mut groups);
        let s = &groups[0][0];
        assert!((s.structural_mass_kg - 0.9 * plain).abs() < 1e-9);
        let probe = dry_mass_for(s, s.propellant_mass_kg, true, None);
        assert!((probe - s.dry_mass_kg()).abs() < 1e-6, "the probe prices the lighter stage: {probe} vs {}", s.dry_mass_kg());
    }
}
