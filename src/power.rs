//! Electrical power generation and storage on rocket stages.
//!
//! Battery, solar panel, RTG, fuel cell and fission reactor, all
//! placeable from the designer's power editor.

use serde::{Deserialize, Serialize};

/// Solar irradiance at 1 AU, used as the reference for solar-panel rating.
pub const SOLAR_FLUX_1AU_W_M2: f64 = 1361.0;

/// How long the battery a stage carries by default can run that stage's
/// own housekeeping. Short on purpose: it is enough to reach orbit and
/// hand off a payload, not enough to cross the solar system, so anything
/// with a real cruise has to be given real power.
pub const DEFAULT_BATTERY_DAYS: f64 = 1.0;

/// What a vehicle's computers, radio and attitude control draw, watts,
/// however small the vehicle is. A small probe's bus runs on one to
/// three hundred.
pub const AVIONICS_W: f64 = 150.0;

/// Specific energy of a space-rated battery as a pack: cells, casing,
/// heaters and electronics. NASA flew nothing better than a lithium-ion
/// pack of about this in the 2000s (bare cells reach 250, which is what
/// this used to be); the game has no era scaling for it yet.
pub const BATTERY_WH_PER_KG: f64 = 130.0;

/// Kilograms of battery per kilowatt-day of capacity.
///
/// A kilowatt-day is 24 kWh, so this is `24_000 / BATTERY_WH_PER_KG` — some
/// 185 kg for every kWd. Capacity in this game is quoted in kilowatt-*days*
/// because the power balance ticks daily, which makes a "1 kWd battery" a
/// far bigger object than the number suggests: a 10 kWd pack is 240 kWh
/// and not far short of two tonnes.
pub const BATTERY_KG_PER_KWD: f64 = 24_000.0 / BATTERY_WH_PER_KG;

/// Reactant a hydrogen/oxygen fuel cell burns per kilowatt-day of output.
///
/// 2H₂ + O₂ → 2H₂O releases 237 kJ per mole of water, so 36 g of reactant
/// yields 0.132 kWh — 0.273 kg/kWh, or 6.6 kg/kWd, and that is the
/// thermodynamic ceiling at 100% efficiency. Apollo's cells ran around
/// 65%, putting a real one near 10 kg/kWd, which is roughly where this
/// sits. The previous 5 kg/kWd was below the Gibbs limit, i.e. a fuel
/// cell that got more energy out than the reaction contains.
pub const FUEL_CELL_KG_PER_KWD: f64 = 9.5;

/// Heat-rejection technology for a reactor's radiator. One variant for now;
/// the enum exists so future research can introduce better radiators
/// (heatpipe, pumped-fluid loops, droplet radiators…) without refactoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RadiatorKind {
    Standard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Radiator {
    pub kind: RadiatorKind,
    pub mass_kg: f64,
}

/// Specific power of a solar array at 1 AU, structure and deployment
/// included, at the 1 kW reference size. 80 W/kg is a good 2000s rigid
/// wing (a GEO comsat's; ISS-style wings are nearer 30, roll-out arrays
/// like ROSA reach ~150). Was 200, a deliberate thumb on the scale that
/// the TODO asked to check.
pub const SOLAR_PANEL_W_PER_KG: f64 = 80.0;

/// What kind of power source this is. Each variant carries its
/// kind-specific physics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PowerSourceKind {
    /// Pure storage — produces no power, only buffers it.
    Battery,
    /// Solar panel rated at `peak_w_at_1au` watts at Earth distance from
    /// the Sun. Output scales as 1/AU² with distance from the Sun.
    SolarPanel { peak_w_at_1au: f64 },
    /// Radioisotope thermoelectric generator — small constant trickle.
    Rtg { steady_w: f64 },
    /// Fuel cell — burns a tiny fraction of stage propellant for power.
    FuelCell { peak_w: f64, kg_per_kwd: f64 },
    /// Nuclear reactor — owns a cloned snapshot of the [`ReactorDesign`]
    /// the player researched. Mirrors how `Stage::engine` carries a
    /// cloned `EngineDesign`. The bundled radiator's heat-rejection
    /// efficiency comes from the design's `temperature_k`
    /// (Stefan-Boltzmann ∝ T⁴).
    Reactor {
        design: crate::reactor::ReactorDesign,
    },
}

/// A single power source on a stage. Mass is the total physical mass
/// (panel + structure, RTG + cask, reactor + radiator, etc.). Material
/// cost goes into the stage's bill of materials at build time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerSource {
    pub kind: PowerSourceKind,
    pub mass_kg: f64,
    /// Material cost (dollars). Labor is added by the manufacturing
    /// pipeline as part of the stage's build.
    #[serde(default)]
    pub material_cost: f64,
    /// Battery-only: maximum stored energy.
    #[serde(default)]
    pub capacity_kwd: f64,
}

impl PowerSource {
    /// Steady-state power output (watts) at the given distance from the
    /// Sun.
    ///
    /// For display and thrust derating this returns the rated output of
    /// every source — including fuel-cell peak power, since a fuel cell
    /// genuinely can supply that much continuously *as long as the
    /// stage's propellant lasts*. The per-day balance tick separately
    /// invokes fuel cells and deducts propellant for what they actually
    /// produced; batteries (zero-steady) are handled by the surge path.
    pub fn steady_output_w(&self, sun_distance_au: f64) -> f64 {
        match &self.kind {
            PowerSourceKind::Battery => 0.0,
            PowerSourceKind::SolarPanel { peak_w_at_1au } => {
                if sun_distance_au <= 0.0 { return 0.0; }
                peak_w_at_1au / (sun_distance_au * sun_distance_au)
            }
            PowerSourceKind::Rtg { steady_w } => *steady_w,
            PowerSourceKind::FuelCell { peak_w, .. } => *peak_w,
            PowerSourceKind::Reactor { design } => design.steady_w,
        }
    }

    /// The battery every stage carries whether or not the player fitted
    /// one: enough to run its own housekeeping for
    /// `DEFAULT_BATTERY_DAYS`. A stage with nothing on its power rack is
    /// not a stage exempt from power — it is a stage flying the minimum
    /// kit, and that kit has mass.
    ///
    /// Sized from the stage's own demand rather than re-deriving watts
    /// from mass, so `Stage::housekeeping_w` stays the single rule for
    /// what a bus draws.
    ///
    /// Free, unlike `new_battery`: the player never chose it, so billing
    /// for it would quietly move every design's unit cost.
    pub fn default_battery_for_stage(stage: &crate::stage::Stage) -> Self {
        let capacity_kwd = (stage.housekeeping_w() / 1000.0) * DEFAULT_BATTERY_DAYS;
        let mass_kg = (capacity_kwd * BATTERY_KG_PER_KWD).max(0.1);
        PowerSource {
            kind: PowerSourceKind::Battery,
            mass_kg,
            material_cost: 0.0,
            capacity_kwd,
        }
    }

    /// Build a freshly-charged battery of a given capacity. Mass comes
    /// from `BATTERY_KG_PER_KWD` — some 185 kg per kilowatt-day, so a battery
    /// big enough to run a bus for days is a substantial piece of the
    /// stage, not a rounding error.
    pub fn new_battery(capacity_kwd: f64) -> Self {
        let mass_kg = (capacity_kwd * BATTERY_KG_PER_KWD).max(0.1);
        // Material cost ~$50K per kWd (rough estimate, lithium pack scale).
        let material_cost = capacity_kwd * 50_000.0;
        PowerSource {
            kind: PowerSourceKind::Battery,
            mass_kg,
            material_cost,
            capacity_kwd,
        }
    }

    /// Resize an existing solar panel in place: update the peak watts
    /// and recompute mass + material cost from the same sub-linear
    /// curve as `new_solar_panel`. No-op on non-solar sources.
    pub fn resize_solar_panel(&mut self, new_peak_w_at_1au: f64) {
        if let PowerSourceKind::SolarPanel { peak_w_at_1au } = &mut self.kind {
            *peak_w_at_1au = new_peak_w_at_1au.max(1.0);
            let resized = PowerSource::new_solar_panel(*peak_w_at_1au);
            self.mass_kg = resized.mass_kg;
            self.material_cost = resized.material_cost;
        }
    }

    /// Build a solar panel rated at the given peak watts at 1 AU. Mass and
    /// material cost scale sub-linearly with size (mild economies of
    /// scale): mass ∝ peak^0.9, cost ∝ peak^0.85. No upper bound.
    pub fn new_solar_panel(peak_w_at_1au: f64) -> Self {
        let p = peak_w_at_1au.max(1.0);
        // Reference: a 1 kW panel at `SOLAR_PANEL_W_PER_KG`, $100K.
        let ref_w = 1000.0;
        let ref_mass = ref_w / SOLAR_PANEL_W_PER_KG;
        let ref_cost = 100_000.0;
        let mass_kg = ref_mass * (p / ref_w).powf(0.9);
        let material_cost = ref_cost * (p / ref_w).powf(0.85);
        PowerSource {
            kind: PowerSourceKind::SolarPanel { peak_w_at_1au },
            mass_kg,
            material_cost,
            capacity_kwd: 0.0,
        }
    }

    /// Build a fixed-size space-rated fission reactor at one of the
    /// three legacy preset scales. Player-designed reactors install by
    /// id through `installable_reactor_projects`; the presets remain for
    /// tests and for a quick fixed-size pick in the power editor.
    ///
    /// Preset → scale mapping (anchored to the historical Medium
    /// preset = `scale = 1.0`):
    ///   Small  → scale 0.1   (~5 kW)
    ///   Medium → scale 1.0   (~50 kW)
    ///   Large  → scale 10.0  (~500 kW)
    pub fn new_reactor(class: ReactorClass, costs: &crate::balance_config::CostsConfig) -> Self {
        use crate::reactor::{EnrichmentLevel, ReactorDesign, ReactorId};
        let (scale, label) = match class {
            ReactorClass::Small => (0.1, "Preset Small Reactor"),
            ReactorClass::Medium => (1.0, "Preset Medium Reactor"),
            ReactorClass::Large => (10.0, "Preset Large Reactor"),
        };
        // ReactorId(0) marks "preset, not from a player project".
        let design = ReactorDesign::new(ReactorId(0), label.into(), scale, EnrichmentLevel::Leu, costs);
        let mass_kg = design.mass_kg;
        let material_cost = design.material_cost;
        PowerSource {
            kind: PowerSourceKind::Reactor { design },
            mass_kg,
            material_cost,
            capacity_kwd: 0.0,
        }
    }

    /// Build a power source backed by a player-researched reactor
    /// design. Mass and material cost come from the design itself.
    pub fn from_reactor_design(design: crate::reactor::ReactorDesign) -> Self {
        let mass_kg = design.mass_kg;
        let material_cost = design.material_cost;
        PowerSource {
            kind: PowerSourceKind::Reactor { design },
            mass_kg,
            material_cost,
            capacity_kwd: 0.0,
        }
    }

    /// Build a fuel cell rated at `peak_w` watts. Burns the stage's own
    /// propellant at `kg_per_kwd` kg per kilowatt-day of output. Mass
    /// scales linearly at ~30 kg/kW (PEM-class), with material cost
    /// roughly $200K/kW.
    pub fn new_fuel_cell(peak_w: f64) -> Self {
        let p = peak_w.max(1.0);
        let mass_kg = (p / 1000.0) * 30.0;
        let material_cost = (p / 1000.0) * 200_000.0;
        PowerSource {
            kind: PowerSourceKind::FuelCell {
                peak_w: p,
                kg_per_kwd: FUEL_CELL_KG_PER_KWD,
            },
            mass_kg,
            material_cost,
            capacity_kwd: 0.0,
        }
    }

    /// Build a fixed-size RTG. Three real-world sizes (Cassini-class,
    /// MMRTG-class, small probe).
    pub fn new_rtg(class: RtgClass) -> Self {
        let (steady_w, mass_kg, material_cost) = match class {
            RtgClass::Small => (40.0, 12.0, 10_000_000.0),
            RtgClass::Mmrtg => (120.0, 45.0, 25_000_000.0),
            RtgClass::Cassini => (290.0, 56.0, 80_000_000.0),
        };
        PowerSource {
            kind: PowerSourceKind::Rtg { steady_w },
            mass_kg,
            material_cost,
            capacity_kwd: 0.0,
        }
    }
}

/// Discrete RTG sizes available to the player. (RTGs aren't continuously
/// scalable in the same way panels are — they're real engineered units.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RtgClass {
    /// ~40 W, small probe class.
    Small,
    /// ~120 W, MMRTG-class (Curiosity / Perseverance).
    Mmrtg,
    /// ~290 W, Cassini / Galileo class.
    Cassini,
}

impl RtgClass {
    pub fn display_name(self) -> &'static str {
        match self {
            RtgClass::Small => "Small RTG (40 W)",
            RtgClass::Mmrtg => "MMRTG (120 W)",
            RtgClass::Cassini => "Cassini-class RTG (290 W)",
        }
    }
}

/// Space-rated fission reactor sizes. Larger units run hotter and
/// achieve better mass-per-kW than smaller ones (better radiator
/// efficiency at higher temperature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReactorClass {
    /// ~5 kW, Topaz-II class.
    Small,
    /// ~50 kW, SAFE-400 class.
    Medium,
    /// ~500 kW, SP-100 follow-on class.
    Large,
}

/// Preset power sources surfaced in the rocket designer's power editor.
/// Each preset has a label, a constructor for the underlying
/// `PowerSource`, and an optional technology gate — presets whose
/// `tech_required` isn't unlocked are filtered out of the editor.
///
/// `auto_size_solar` is a marker the editor uses to know "ignore the
/// build closure and instead size the solar panel to the current stage's
/// demand." Set on the lone solar-panel preset.
pub struct PowerPreset {
    pub label: &'static str,
    pub build: fn(&crate::balance_config::CostsConfig) -> PowerSource,
    pub tech_required: Option<crate::technology::TechnologyId>,
    pub auto_size_solar: bool,
}

pub fn power_presets() -> &'static [PowerPreset] {
    &[
        PowerPreset { label: "Small Battery (0.5 kWd)",
            build: |_| PowerSource::new_battery(0.5),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Medium Battery (2 kWd)",
            build: |_| PowerSource::new_battery(2.0),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Large Battery (10 kWd)",
            build: |_| PowerSource::new_battery(10.0),
            tech_required: None, auto_size_solar: false },
        // Solar panels are sized by the editor to cover the current
        // stage's demand at the far end of the mission; the player tunes
        // them up/down with +/- once installed. The `build` here is a sentinel that
        // returns a placeholder; the editor swaps it for a properly
        // sized panel at add time.
        PowerPreset { label: "Solar Panel, auto-sized",
            build: |_| PowerSource::new_solar_panel(1.0),
            tech_required: None, auto_size_solar: true },
        PowerPreset { label: "Small RTG (40 W)",
            build: |_| PowerSource::new_rtg(RtgClass::Small),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "MMRTG (120 W)",
            build: |_| PowerSource::new_rtg(RtgClass::Mmrtg),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Cassini-class RTG (290 W)",
            build: |_| PowerSource::new_rtg(RtgClass::Cassini),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Small Fuel Cell (1 kW)",
            build: |_| PowerSource::new_fuel_cell(1_000.0),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Medium Fuel Cell (5 kW)",
            build: |_| PowerSource::new_fuel_cell(5_000.0),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Large Fuel Cell (20 kW)",
            build: |_| PowerSource::new_fuel_cell(20_000.0),
            tech_required: None, auto_size_solar: false },
        PowerPreset { label: "Small Reactor (5 kW)",
            build: |costs| PowerSource::new_reactor(ReactorClass::Small, costs),
            tech_required: Some(crate::technology::TECH_FISSION_REACTOR), auto_size_solar: false },
        PowerPreset { label: "Medium Reactor (50 kW)",
            build: |costs| PowerSource::new_reactor(ReactorClass::Medium, costs),
            tech_required: Some(crate::technology::TECH_FISSION_REACTOR), auto_size_solar: false },
        PowerPreset { label: "Large Reactor (500 kW)",
            build: |costs| PowerSource::new_reactor(ReactorClass::Large, costs),
            tech_required: Some(crate::technology::TECH_FISSION_REACTOR), auto_size_solar: false },
    ]
}

/// True iff this preset's tech requirement (if any) is unlocked in
/// `technologies`. Presets with no gate always pass.
pub fn preset_available(
    preset: &PowerPreset,
    technologies: &[crate::technology::Technology],
) -> bool {
    match preset.tech_required {
        None => true,
        Some(req) => technologies.iter().any(|t| t.id == req && t.unlocked),
    }
}

/// Synthesize a SolarPanel sized to cover this stage's full electrical
/// demand at 1 AU (housekeeping + engine.power_draw_w() × engine_count).
/// Used at design time when a new stage is created and as the
/// "Solar Panel (auto-sized)" preset in the editor.
///
/// The returned `PowerSource` is just a regular `SolarPanel` — there's
/// nothing special tagging it as "auto" once it's in the stage's
/// `power_sources` vec. The player adjusts its size from there via the
/// editor's +/- controls.
pub fn solar_panel_for_stage_demand(stage: &crate::stage::Stage) -> PowerSource {
    solar_panel_for_stage_at(stage, 1.0)
}

/// `solar_panel_for_stage_demand` for a trip that goes out to
/// `sun_distance_au`: the housekeeping is covered out there, where a
/// shortfall is the end of the vehicle. The engines' draw is covered at
/// 1 AU only; an electric stage throttles down with the sunlight, as the
/// real ones do, unless the player adds more panel.
pub fn solar_panel_for_stage_at(stage: &crate::stage::Stage, sun_distance_au: f64) -> PowerSource {
    let demand = stage.housekeeping_w() * sun_distance_au * sun_distance_au
        + stage.engine.power_draw_w() * stage.engine_count as f64;
    PowerSource::new_solar_panel(demand.max(1.0))
}

/// Keep a stage's auto-sized panels auto-sized when the stage has
/// changed from `before`: a panel that was exactly what
/// `solar_panel_for_stage_at` gives for somewhere on the map becomes
/// what it gives now. A panel sized by hand is left as it is.
pub fn refit_auto_panels(before: &crate::stage::Stage, stage: &mut crate::stage::Stage) {
    let refitted: Vec<PowerSource> = stage.power_sources.iter().map(|src| {
        let PowerSourceKind::SolarPanel { peak_w_at_1au: had } = src.kind else { return src.clone() };
        crate::location::DELTA_V_MAP.locations().iter().map(|l| l.sun_distance_au())
            .find(|&au| match solar_panel_for_stage_at(before, au).kind {
                PowerSourceKind::SolarPanel { peak_w_at_1au: auto } => (had - auto).abs() <= 1e-9 * auto.max(1.0),
                _ => false,
            })
            .map_or_else(|| src.clone(), |au| solar_panel_for_stage_at(stage, au))
    }).collect();
    stage.power_sources = refitted;
}

/// True if the stage's tanks hold what a fuel cell burns: hydrogen and
/// oxygen both. A cell on any other stage can be fitted but produces
/// nothing; kerosene, methane and hypergolics would need a reformer no
/// spacecraft carries, and a nuclear stage's hydrogen has no oxygen.
pub fn fuel_cell_can_run_on(engine: &crate::engine::EngineDesign) -> bool {
    use crate::propellant::Propellant;
    let holds = |p| engine.propellant_mix.iter().any(|f| f.propellant == p && f.mass_fraction > 0.0);
    holds(Propellant::LH2) && holds(Propellant::LOX)
}

/// What to say beside a power source that can do nothing on this stage.
pub fn fitting_problem(kind: &PowerSourceKind, engine: &crate::engine::EngineDesign) -> Option<&'static str> {
    match kind {
        PowerSourceKind::FuelCell { .. } if !fuel_cell_can_run_on(engine) => Some("needs a hydrogen/oxygen stage"),
        _ => None,
    }
}

/// Short summary label for the equipped-list display.
pub fn source_summary(src: &PowerSource) -> String {
    match &src.kind {
        PowerSourceKind::Battery => format!(
            "Battery ({:.2} kWd, {:.1} kg)", src.capacity_kwd, src.mass_kg),
        PowerSourceKind::SolarPanel { peak_w_at_1au } => format!(
            "Solar Panel ({:.0} W, {:.1} kg)", peak_w_at_1au, src.mass_kg),
        PowerSourceKind::Rtg { steady_w } => format!(
            "RTG ({:.0} W, {:.1} kg)", steady_w, src.mass_kg),
        PowerSourceKind::FuelCell { peak_w, .. } => format!(
            "Fuel Cell ({:.0} W, {:.1} kg)", peak_w, src.mass_kg),
        PowerSourceKind::Reactor { design } => format!(
            "Reactor ({:.0} W, {:.0} K, {:.1} kg)",
            design.steady_w, design.temperature_k, src.mass_kg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_panel_falls_off_with_distance() {
        let p = PowerSource::new_solar_panel(1000.0);
        let earth = p.steady_output_w(1.0);
        let mars = p.steady_output_w(1.52);
        let jupiter = p.steady_output_w(5.2);
        assert!((earth - 1000.0).abs() < 1.0);
        // Mars: 1000 / 1.52² ≈ 433 W
        assert!((mars - 1000.0 / (1.52 * 1.52)).abs() < 1.0);
        // Jupiter is much weaker — about 37 W from a 1 kW panel.
        assert!(jupiter < 50.0);
        assert!(earth > mars && mars > jupiter);
    }

    #[test]
    fn rtg_steady_output_does_not_depend_on_distance() {
        let r = PowerSource::new_rtg(RtgClass::Mmrtg);
        assert!((r.steady_output_w(1.0) - 120.0).abs() < 1.0);
        assert!((r.steady_output_w(10.0) - 120.0).abs() < 1.0);
    }

    #[test]
    fn battery_produces_no_steady_power_but_has_capacity() {
        let b = PowerSource::new_battery(2.0); // 2 kWd
        assert_eq!(b.steady_output_w(1.0), 0.0);
        assert!((b.capacity_kwd - 2.0).abs() < 1e-9);
    }

    /// The conversion this file once got wrong by a factor of 576, by
    /// treating a kilowatt-day as though it were a kilowatt-hour. Asserted
    /// against the energy density rather than the derived constant, so
    /// changing one without the other fails here.
    #[test]
    fn battery_mass_matches_its_stated_energy_density() {
        for kwd in [0.5, 2.0, 10.0] {
            let b = PowerSource::new_battery(kwd);
            let watt_hours = kwd * 24.0 * 1000.0;
            let expected_kg = watt_hours / BATTERY_WH_PER_KG;
            assert!(
                (b.mass_kg - expected_kg).abs() < 1e-9,
                "{kwd} kWd = {watt_hours} Wh should mass {expected_kg} kg, got {}",
                b.mass_kg,
            );
        }
        // The headline number: a 10 kWd pack is 240 kWh and 1.8 tonnes.
        assert!((PowerSource::new_battery(10.0).mass_kg - 240_000.0 / 130.0).abs() < 1e-6);
    }

    /// A fuel cell cannot extract more energy from H2/O2 than the reaction
    /// contains. 2H2 + O2 -> 2H2O gives 237 kJ per mole of water, so 36 g
    /// of reactant yields 0.132 kWh: 6.6 kg/kWd is the ceiling at 100%
    /// efficiency, and a real cell is worse.
    #[test]
    fn fuel_cell_reactant_use_stays_above_the_thermodynamic_floor() {
        const GIBBS_LIMIT_KG_PER_KWD: f64 = 6.58;
        let cell = PowerSource::new_fuel_cell(1_000.0);
        let PowerSourceKind::FuelCell { kg_per_kwd, .. } = cell.kind else {
            panic!("new_fuel_cell should build a fuel cell, got {:?}", cell.kind);
        };
        assert!(
            (kg_per_kwd - FUEL_CELL_KG_PER_KWD).abs() < 1e-9,
            "the cell should carry the shared rate, got {kg_per_kwd}",
        );
        assert!(
            kg_per_kwd > GIBBS_LIMIT_KG_PER_KWD,
            "{kg_per_kwd} kg/kWd is below the Gibbs limit of \
             {GIBBS_LIMIT_KG_PER_KWD} — that is a cell producing free energy",
        );
    }

    /// A cell burns hydrogen with oxygen, so it runs on a hydrolox stage
    /// and nothing else, and the editor says so on the others.
    #[test]
    fn a_fuel_cell_runs_only_on_hydrogen_and_oxygen() {
        use crate::engine_project::{engine_baseline, PropellantPreset as P};
        use crate::engine::EngineCycle as C;
        let cell = PowerSource::new_fuel_cell(1_000.0);
        let nozzle = crate::balance_config::BalanceConfig::default().nozzle;
        for (cycle, preset, runs) in [
            (C::GasGenerator, P::Hydrolox, true), (C::GasGenerator, P::Kerolox, false),
            (C::GasGenerator, P::Methalox, false), (C::PressureFed, P::Hypergolic, false),
            (C::PressureFed, P::Solid, false), (C::NuclearThermal, P::Hydrogen, false),
            (C::ElectricPropulsion, P::Xenon, false),
        ] {
            let engine = engine_baseline(cycle, preset).expect("a family")
                .design(crate::engine::EngineId(1), "E".into(), cycle, preset, 1.0, true, &nozzle);
            assert_eq!(fuel_cell_can_run_on(&engine), runs, "{preset:?}");
            assert_eq!(fitting_problem(&cell.kind, &engine).is_none(), runs, "{preset:?}");
            assert!(fitting_problem(&PowerSource::new_battery(1.0).kind, &engine).is_none());
        }
    }

    #[test]
    fn a_kilowatt_panel_weighs_its_specific_power() {
        let p = PowerSource::new_solar_panel(1000.0);
        assert!((p.mass_kg - 1000.0 / SOLAR_PANEL_W_PER_KG).abs() < 1e-9);
        assert!((p.mass_kg - 12.5).abs() < 1e-9, "80 W/kg: {}", p.mass_kg);
    }

    #[test]
    fn solar_panel_mass_and_cost_scale_sublinearly() {
        let small = PowerSource::new_solar_panel(1000.0);
        let big = PowerSource::new_solar_panel(10_000.0);
        // Mass ratio should be < 10× for 10× the power (sub-linear).
        let mass_ratio = big.mass_kg / small.mass_kg;
        assert!(mass_ratio < 10.0, "expected sub-linear, got {}", mass_ratio);
        // But still bigger.
        assert!(mass_ratio > 1.0);
    }

    #[test]
    fn reactor_output_is_constant_with_sun_distance() {
        let r = PowerSource::new_reactor(ReactorClass::Medium, &crate::balance_config::CostsConfig::default());
        assert!((r.steady_output_w(1.0) - 50_000.0).abs() < 1.0);
        assert!((r.steady_output_w(10.0) - 50_000.0).abs() < 1.0);
        // Total mass includes both reactor and radiator.
        if let PowerSourceKind::Reactor { design } = &r.kind {
            assert!(r.mass_kg > design.radiator.mass_kg,
                "total mass should include both reactor + radiator");
        } else {
            panic!("expected Reactor kind");
        }
    }

    #[test]
    fn larger_reactors_have_better_mass_per_kw() {
        // Higher-temp reactors radiate heat more efficiently → less
        // radiator mass per kW. Encoded in the bundled radiator mass.
        let small = PowerSource::new_reactor(ReactorClass::Small, &crate::balance_config::CostsConfig::default());
        let large = PowerSource::new_reactor(ReactorClass::Large, &crate::balance_config::CostsConfig::default());
        let small_kg_per_kw = small.mass_kg / 5.0;       // 5 kW class
        let large_kg_per_kw = large.mass_kg / 500.0;     // 500 kW class
        assert!(large_kg_per_kw < small_kg_per_kw,
            "expected larger reactor to have lower kg/kW: small={} large={}",
            small_kg_per_kw, large_kg_per_kw);
    }

    #[test]
    fn reactor_preset_locked_until_tech_unlocked() {
        use crate::technology::{Technology, TECH_FISSION_REACTOR};
        // Construct a technology list with the reactor tech LOCKED.
        let locked = vec![Technology {
            id: TECH_FISSION_REACTOR, name: "Fission Reactor".into(),
            description: "".into(),
            unlocked: false, difficulty: 2, deficiencies: vec![],
        }];
        let presets = power_presets();
        let reactor_preset = presets.iter()
            .find(|p| p.tech_required == Some(TECH_FISSION_REACTOR))
            .expect("at least one reactor preset");
        assert!(!preset_available(reactor_preset, &locked),
            "reactor should be unavailable when tech is locked");

        // Now unlock it.
        let unlocked = vec![Technology {
            id: TECH_FISSION_REACTOR, name: "Fission Reactor".into(),
            description: "".into(),
            unlocked: true, difficulty: 2, deficiencies: vec![],
        }];
        assert!(preset_available(reactor_preset, &unlocked));

        // Non-tech-gated presets always pass.
        let battery = presets.iter().find(|p| p.tech_required.is_none()).unwrap();
        assert!(preset_available(battery, &locked));
        assert!(preset_available(battery, &[]));
    }

    fn make_stage(power_draw_w: f64, engine_count: u32) -> crate::stage::Stage {
        use crate::engine::{EngineCycle, EngineDesign, Propulsion, EngineId, PropellantFraction};
        use crate::propellant::Propellant;
        use crate::stage::{Stage, StageId};
        // An electric thruster with the given draw (0 for "no engine draw").
        let engine = EngineDesign {
            id: EngineId(1), name: "E".into(),
            cycle: EngineCycle::ElectricPropulsion,
            thrust_n: 1.0, mass_kg: 100.0, isp_s: 300.0,
            propellant_mix: vec![PropellantFraction {
                propellant: Propellant::LOX, mass_fraction: 1.0,
            }],
            propulsion: Propulsion::Electric { power_draw_w },
        };
        Stage {
            id: StageId(1), name: "S".into(),
            engine, engine_count,
            propellant_mass_kg: 1000.0, structural_mass_kg: 200.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        }
    }

    #[test]
    fn auto_sized_solar_covers_chemical_stage_housekeeping() {
        // No engine power draw → panel covers just housekeeping.
        let stage = make_stage(0.0, 1);
        let panel = solar_panel_for_stage_demand(&stage);
        let expected = stage.housekeeping_w();
        match panel.kind {
            PowerSourceKind::SolarPanel { peak_w_at_1au } => {
                assert!((peak_w_at_1au - expected).abs() < 1e-6,
                    "expected {} W, got {}", expected, peak_w_at_1au);
            }
            _ => panic!("expected SolarPanel"),
        }
    }

    #[test]
    fn auto_sized_solar_covers_ion_stage_with_engine_draw() {
        // Ion-class power draw: panel covers housekeeping + engine.
        let stage = make_stage(150_000.0, 1);
        let panel = solar_panel_for_stage_demand(&stage);
        let expected = stage.housekeeping_w() + 150_000.0;
        match panel.kind {
            PowerSourceKind::SolarPanel { peak_w_at_1au } => {
                assert!((peak_w_at_1au - expected).abs() < 1e-6,
                    "expected {} W, got {}", expected, peak_w_at_1au);
            }
            _ => panic!("expected SolarPanel"),
        }
        // Should produce enough at 1 AU to power the engine.
        assert!(panel.steady_output_w(1.0) >= 150_000.0);
    }

    /// Sized for a trip out, a panel runs the housekeeping there with
    /// nothing to spare, and carries no more for an electric engine than
    /// one sized for home.
    #[test]
    fn a_panel_for_a_trip_covers_the_housekeeping_out_there() {
        for draw_w in [0.0, 10_000.0] {
            let stage = make_stage(draw_w, 1);
            for au in [0.72, 1.0, 1.52, 2.77] {
                let supply = solar_panel_for_stage_at(&stage, au).steady_output_w(au);
                assert!((supply - stage.housekeeping_w() - draw_w / (au * au)).abs() < 1e-6, "{draw_w} W at {au} AU: {supply}");
            }
        }
    }

    /// An auto-sized panel follows its stage's demand wherever it was
    /// sized for; one sized by hand and a battery stay as they are.
    #[test]
    fn auto_panels_follow_the_stage() {
        let mut before = make_stage(0.0, 1);
        before.power_sources = vec![
            solar_panel_for_stage_at(&before, 1.0), solar_panel_for_stage_at(&before, 1.52),
            PowerSource::new_solar_panel(1_234.0), PowerSource::new_battery(0.5),
        ];
        let mut stage = before.clone();
        stage.structural_mass_kg *= 1.5;
        refit_auto_panels(&before, &mut stage);
        let summary: Vec<String> = stage.power_sources.iter().map(|p| format!("{p:?}")).collect();
        assert_eq!(summary, [
            solar_panel_for_stage_at(&stage, 1.0), solar_panel_for_stage_at(&stage, 1.52),
            before.power_sources[2].clone(), before.power_sources[3].clone(),
        ].map(|p| format!("{p:?}")));
    }

    #[test]
    fn auto_sized_solar_scales_with_engine_count() {
        // 4× engines → 4× engine demand.
        let stage = make_stage(10_000.0, 4);
        let panel = solar_panel_for_stage_demand(&stage);
        let expected = stage.housekeeping_w() + 40_000.0;
        match panel.kind {
            PowerSourceKind::SolarPanel { peak_w_at_1au } => {
                assert!((peak_w_at_1au - expected).abs() < 1e-6);
            }
            _ => panic!("expected SolarPanel"),
        }
    }

    #[test]
    fn resize_solar_panel_updates_mass_and_cost() {
        let mut p = PowerSource::new_solar_panel(1_000.0);
        let mass_1k = p.mass_kg;
        let cost_1k = p.material_cost;
        p.resize_solar_panel(10_000.0);
        // Sub-linear scaling: mass ratio < 10× for 10× the power.
        assert!(p.mass_kg > mass_1k);
        assert!(p.mass_kg < mass_1k * 10.0);
        assert!(p.material_cost > cost_1k);
        match p.kind {
            PowerSourceKind::SolarPanel { peak_w_at_1au } => {
                assert!((peak_w_at_1au - 10_000.0).abs() < 1e-6);
            }
            _ => panic!("resize should preserve variant"),
        }
    }

    #[test]
    fn resize_solar_panel_is_noop_on_other_kinds() {
        let mut b = PowerSource::new_battery(2.0);
        let mass = b.mass_kg;
        b.resize_solar_panel(10_000.0);
        // Battery is unchanged.
        assert!((b.mass_kg - mass).abs() < 1e-9);
        assert!(matches!(b.kind, PowerSourceKind::Battery));
    }

    #[test]
    fn solar_preset_is_marked_auto_size() {
        // Exactly one solar preset, flagged auto_size_solar = true.
        let solar: Vec<&PowerPreset> = power_presets().iter()
            .filter(|p| p.label.contains("Solar"))
            .collect();
        assert_eq!(solar.len(), 1, "expected one Solar preset");
        assert!(solar[0].auto_size_solar);
        // Non-solar presets are not auto-size.
        let non_solar: Vec<&PowerPreset> = power_presets().iter()
            .filter(|p| !p.label.contains("Solar"))
            .collect();
        assert!(non_solar.iter().all(|p| !p.auto_size_solar));
    }

    /// New games include the fission-reactor tech entry (locked by
    /// default). This is the path that lets a player eventually research
    /// reactors — if the entry is missing the unlock event can't fire.
    #[test]
    fn new_game_includes_fission_reactor_tech() {
        use crate::seed::GameSeed;
        let seed = GameSeed::new(42);
        let techs = crate::technology::generate_technologies(&seed, &crate::balance_config::TechnologyConfig::default());
        let reactor_tech = techs.iter()
            .find(|t| t.id == crate::technology::TECH_FISSION_REACTOR);
        let reactor_tech = reactor_tech.expect("fission reactor tech missing");
        assert!(!reactor_tech.unlocked,
            "reactor tech should start locked");
    }
}
