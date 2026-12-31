use std::collections::HashSet;

use rand::rngs::StdRng;
use serde::{Serialize, Deserialize};

use crate::balance;
use crate::balance_config::{BalanceConfig, FlawsConfig};
use crate::flaw::FlawDomain;
use rand::Rng;

use crate::project::{DesignProject, DesignStatus, Designable, Direction, Improvement, ImprovementId, NoSpec, ProjectKind, ProjectRef};
use crate::rocket::RocketDesign;
use crate::stage::StageId;
use crate::technology::TechDeficiencyKind;

/// Unique identifier for a rocket project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct RocketProjectId(pub u64);

/// Status of a rocket design project — the shared [`DesignStatus`].
/// A `Proposed` rocket is a draft a mission script is being planned
/// with (28_1_MISSIONS_TAB.md §4).
pub type RocketDesignStatus = DesignStatus;

/// A rocket design project with workflow state.
pub type RocketProject = DesignProject<RocketDesign>;

impl RocketProject {
    /// Count one more unit launched, and name it by its number: the
    /// third Explorer to go is `Explorer 3` (29_SPACECRAFT_UI.md §2).
    pub fn number_unit(&mut self, name: &mut String) {
        self.flights += 1;
        *name = format!("{name} {}", self.flights);
    }
}

/// What a rocket improvement takes off one stage
/// (27_ROCKET_IMPROVEMENTS.md §2.1). The stage is named by id; a record
/// whose stage has since been removed stays in the list, moot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RocketImprovementKind {
    /// This stage's structural mass down by the fraction.
    Structure { stage: StageId, frac: f64 },
    /// This stage's refurbishment work down by the fraction.
    Turnaround { stage: StageId, frac: f64 },
    /// This stage's build work down by the fraction.
    Production { stage: StageId, frac: f64 },
}

impl std::fmt::Display for RocketImprovementKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RocketImprovementKind::Structure { frac, .. } => write!(f, "-{:.0}% dry mass", frac * 100.0),
            RocketImprovementKind::Turnaround { frac, .. } => write!(f, "-{:.0}% refurbishment", frac * 100.0),
            RocketImprovementKind::Production { frac, .. } => write!(f, "-{:.0}% build work", frac * 100.0),
        }
    }
}

pub type RocketImprovement = Improvement<RocketImprovementKind>;

/// Roll one rocket improvement (27_ROCKET_IMPROVEMENTS.md §2.3): the
/// vein by weight — `Turnaround` only counts when some stage has come
/// back — then a stage uniformly among those it can land on, its size,
/// and the story behind it.
fn generate_rocket_improvement(
    design: &RocketDesign, rng: &mut StdRng, id: ImprovementId,
    cfg: &crate::balance_config::RocketImprovementsConfig,
) -> RocketImprovement {
    let stages: Vec<&crate::stage::Stage> = design.stage_groups.iter().flatten().collect();
    let landed: Vec<&crate::stage::Stage> = stages.iter().copied().filter(|s| s.landings > 0).collect();
    let turnaround_weight = if landed.is_empty() { 0.0 } else { cfg.turnaround.weight };
    let total = cfg.structure.weight + turnaround_weight + cfg.production.weight;
    let roll: f64 = rng.gen::<f64>() * total;
    let (vein, pool): (u8, &[&crate::stage::Stage]) = if roll < cfg.structure.weight || total <= 0.0 {
        (0, &stages)
    } else if roll < cfg.structure.weight + turnaround_weight {
        (1, &landed)
    } else {
        (2, &stages)
    };
    let roll_cfg = match vein { 0 => &cfg.structure, 1 => &cfg.turnaround, _ => &cfg.production };
    let frac = rng.gen_range(roll_cfg.min..roll_cfg.max);
    let stage = pool[rng.gen_range(0..pool.len())];
    let pick = rng.gen_range(0u32..3);
    let kind = match vein {
        0 => RocketImprovementKind::Structure { stage: stage.id, frac },
        1 => RocketImprovementKind::Turnaround { stage: stage.id, frac },
        _ => RocketImprovementKind::Production { stage: stage.id, frac },
    };
    let story = match (&kind, pick) {
        (RocketImprovementKind::Structure { .. }, 0) => "Thinner tank domes",
        (RocketImprovementKind::Structure { .. }, 1) => "Lighter interstage truss",
        (RocketImprovementKind::Structure { .. }, _) => "Optimized stringer layout",
        (RocketImprovementKind::Turnaround { .. }, 0) => "Quick-release leg pins",
        (RocketImprovementKind::Turnaround { .. }, 1) => "Borescope-only engine inspection",
        (RocketImprovementKind::Turnaround { .. }, _) => "Cooler entry burn profile",
        (RocketImprovementKind::Production { .. }, 0) => "Friction-stir welding fixture",
        (RocketImprovementKind::Production { .. }, 1) => "Common bulkhead tooling",
        (RocketImprovementKind::Production { .. }, _) => "Fewer tank inspection points",
    };
    let stage_name = if stage.name.is_empty() { format!("stage {}", stage.id.0) } else { stage.name.clone() };
    RocketImprovement {
        id,
        description: format!("{stage_name}: {story}"),
        kind,
        actualized: false,
        accepted: true,
    }
}

impl Designable for RocketDesign {
    type Id = RocketProjectId;
    fn project_ref(id: Self::Id) -> ProjectRef {
        ProjectRef::Rocket(id)
    }
    type Spec = NoSpec;
    /// Each one lands on a single stage (27_ROCKET_IMPROVEMENTS.md).
    type ImprovementKind = RocketImprovementKind;
    const KIND: ProjectKind = ProjectKind::Rocket;

    fn name(&self) -> &str {
        &self.name
    }

    fn flaw_domain(&self) -> FlawDomain {
        FlawDomain::Rocket
    }

    fn flaw_stage_groups(&self) -> usize {
        self.stage_groups.len()
    }

    fn flaw_features(&self) -> Vec<crate::flaw::Feature> {
        crate::flaw::rocket_features(self)
    }

    /// The project's complexity plus one opportunity per piece of EDL
    /// hardware on the landing stage (25_2_EDL_CORE.md §5.1).
    fn flaw_complexity(&self, _spec: &NoSpec, project_complexity: u32, _balance_cfg: &BalanceConfig) -> u32 {
        project_complexity
    }

    /// Each EDL item (a landing burn, a shield, a canopy, legs) is its
    /// own opportunity for flaws on the way down.
    fn edl_flaw_complexity(&self, balance_cfg: &BalanceConfig) -> u32 {
        crate::edl::edl_complexity(self, &balance_cfg.edl)
    }

    fn booster_flaw_complexity(&self, balance_cfg: &BalanceConfig) -> u32 {
        crate::edl::booster_complexity(self, &balance_cfg.edl)
    }

    fn rendezvous_flaw_complexity(&self, balance_cfg: &BalanceConfig) -> u32 {
        if self.has_docking_port() { balance_cfg.docking.port_flaw_complexity } else { 0 }
    }

    fn improvement_chance(cfg: &FlawsConfig) -> Option<f64> {
        Some(cfg.rocket_improvement_discovery_chance)
    }

    fn roll_improvement(&self, rng: &mut StdRng, id: ImprovementId, balance_cfg: &BalanceConfig) -> RocketImprovement {
        generate_rocket_improvement(self, rng, id, &balance_cfg.improvements.rocket)
    }

    /// Lands on the named stage's refinements (27_ROCKET_IMPROVEMENTS.md
    /// §2.2); a structure gain also comes off the stored structural
    /// mass today, so the design is lighter before the next recompute.
    fn apply_improvement(&mut self, kind: &RocketImprovementKind) {
        let (id, keep) = match kind {
            RocketImprovementKind::Structure { stage, frac }
            | RocketImprovementKind::Turnaround { stage, frac }
            | RocketImprovementKind::Production { stage, frac } => (*stage, 1.0 - frac),
        };
        for stage in self.stage_groups.iter_mut().flatten().filter(|s| s.id == id) {
            match kind {
                RocketImprovementKind::Structure { .. } => {
                    stage.refinements.structure *= keep;
                    stage.structural_mass_kg *= keep;
                }
                RocketImprovementKind::Turnaround { .. } => stage.refinements.turnaround *= keep,
                RocketImprovementKind::Production { .. } => stage.refinements.build *= keep,
            }
        }
    }

    /// Rockets carry no technology, so no deficiency ever reaches one.
    fn apply_deficiency(&mut self, _kind: &TechDeficiencyKind, _dir: Direction) {}
}

impl RocketProject {
    /// Whether new work can be taken on with it: finished, and not
    /// retired.
    pub fn is_flyable(&self) -> bool {
        !self.retired && !matches!(self.status, RocketDesignStatus::Proposed { .. } | RocketDesignStatus::InDesign { .. })
    }

    /// Create a new rocket project from a completed rocket design.
    pub fn new(
        project_id: RocketProjectId,
        design: RocketDesign,
        balance_cfg: &BalanceConfig,
    ) -> Self {
        let (total_stages, unique_engines, max_parallel) = design_stats(&design);
        let complexity = balance::rocket_complexity(total_stages, unique_engines, max_parallel);
        let work_required = balance_cfg.work.rocket_design_work_required(complexity);
        DesignProject::new_in_design(project_id, design, NoSpec {}, complexity, work_required, Vec::new())
    }

    /// A draft: real numbers, and no work until it is promoted.
    pub fn new_proposed(project_id: RocketProjectId, design: RocketDesign, balance_cfg: &BalanceConfig) -> Self {
        let mut project = Self::new(project_id, design, balance_cfg);
        if let DesignStatus::InDesign { work_required, .. } = project.status {
            project.status = DesignStatus::Proposed { work_required };
        }
        project
    }
}

/// Extract design statistics for complexity calculation.
fn design_stats(design: &RocketDesign) -> (u32, u32, u32) {
    let total_stages: u32 = design.stage_groups.iter()
        .map(|g| g.len() as u32)
        .sum();

    let mut engine_ids = HashSet::new();
    for group in &design.stage_groups {
        for stage in group {
            engine_ids.insert(stage.engine.id);
        }
    }
    let unique_engines = engine_ids.len() as u32;

    let max_parallel = design.stage_groups.iter()
        .map(|g| g.len() as u32)
        .max()
        .unwrap_or(1);

    (total_stages, unique_engines, max_parallel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{kerolox_engine, bal, test_rng};
    use crate::flaw::Flaw;
    use crate::project::WorkEvent;
    use crate::stage::*;




    fn simple_two_stage_design() -> RocketDesign {
        let e1 = kerolox_engine(1, 1_000_000.0, 500.0, 280.0);
        let e2 = kerolox_engine(2, 200_000.0, 100.0, 340.0);
        let s1 = Stage {
            id: StageId(1), name: "S1".into(),
            engine: e1, engine_count: 1,
            propellant_mass_kg: 50_000.0, structural_mass_kg: 3_000.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        let s2 = Stage {
            id: StageId(2), name: "S2".into(),
            engine: e2, engine_count: 1,
            propellant_mass_kg: 10_000.0, structural_mass_kg: 500.0,
            fairing: None,
            material: crate::structure::StructuralMaterial::Aluminium,
            power_sources: Vec::new(),
            landing: None, heat_shield: None, legs: None, recovery: None,
            docking_port: None, refinements: Default::default(), landings: 0, avionics_w: 0.0,
        };
        RocketDesign {
            id: crate::rocket::RocketDesignId(1),
            name: "TestRocket".into(),
            stage_groups: vec![vec![s1], vec![s2]],
        }
    }

    #[test]
    fn test_design_stats() {
        let design = simple_two_stage_design();
        let (total, unique, max_par) = design_stats(&design);
        assert_eq!(total, 2);
        assert_eq!(unique, 2);
        assert_eq!(max_par, 1);
    }

    #[test]
    fn test_new_rocket_project() {
        let design = simple_two_stage_design();
        let proj = RocketProject::new(RocketProjectId(1), design, &bal());
        assert!(matches!(proj.status, RocketDesignStatus::InDesign { .. }));
        assert_eq!(proj.teams_assigned, 0);
        assert!(proj.complexity >= 3 && proj.complexity <= 8);
    }

    #[test]
    fn test_rocket_project_design_completes() {
        let design = simple_two_stage_design();
        let mut proj = RocketProject::new(RocketProjectId(1), design, &bal());
        proj.teams_assigned = 4;
        let mut rng = test_rng();
        let mut next_flaw_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);

        let work_needed = match &proj.status {
            RocketDesignStatus::InDesign { work_required, .. } => *work_required,
            _ => panic!("should be InDesign"),
        };

        let mut all_events = Vec::new();
        for _ in 0..(work_needed as u32 + 10) {
            let events = proj.apply_daily_work(&mut rng, &mut next_flaw_id, &bal(), 0);
            all_events.extend(events);
        }

        assert!(all_events.iter().any(|e| matches!(e, WorkEvent::DesignComplete)));
        assert!(matches!(proj.status, RocketDesignStatus::Testing { .. }));
    }

    #[test]
    fn test_rocket_project_revision_fixes_all() {
        let design = simple_two_stage_design();
        let mut proj = RocketProject::new(RocketProjectId(1), design, &bal());
        proj.teams_assigned = 4;
        let mut rng = test_rng();
        let mut next_flaw_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);

        // Advance to testing
        for _ in 0..200 {
            proj.apply_daily_work(&mut rng, &mut next_flaw_id, &bal(), 0);
        }

        // Clear any generated flaws and add controlled test flaws
        proj.flaws.clear();
        proj.flaws.push(Flaw {
            id: crate::flaw::FlawId(900),
            description: "Test flaw 1".into(),
            consequence: crate::flaw::FlawConsequence::StageLoss,
            activation_chance: 0.1,
            discovery_roll: 0.5,
            discovered: true,
            trigger: crate::flaw::FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        });
        proj.flaws.push(Flaw {
            id: crate::flaw::FlawId(901),
            description: "Test flaw 2".into(),
            consequence: crate::flaw::FlawConsequence::EngineLoss,
            activation_chance: 0.05,
            discovery_roll: 0.3,
            discovered: true,
            trigger: crate::flaw::FlawTrigger::PerFlight,
            phase: crate::flaw::FlawPhase::Burn, stage_group: None, exposure: crate::flaw::FlawExposure::Bench, arms: Default::default(),
        });

        assert_eq!(proj.flaws.len(), 2);
        assert_eq!(proj.discovered_flaw_count(), 2);
        assert!(proj.start_revision());

        for _ in 0..50 {
            proj.apply_daily_work(&mut rng, &mut next_flaw_id, &bal(), 0);
        }

        assert_eq!(proj.flaws.len(), 0);
        // Revision increments once per revision cycle, not per flaw
        assert_eq!(proj.revision, 1);
        assert!(matches!(proj.status, RocketDesignStatus::Testing { .. }));
    }

    /// The route memos key on this, so it has to move when anything the
    /// planner reads moves — and stay put when nothing does.
    #[test]
    fn design_fingerprint_tracks_what_the_planner_reads() {
        let base = simple_two_stage_design();
        let f = base.fingerprint();
        assert_eq!(f, simple_two_stage_design().fingerprint(), "stable for equal designs");

        let mut renamed = simple_two_stage_design();
        renamed.name = "Something Else".into();
        renamed.stage_groups[0][0].name = "Booster".into();
        assert_eq!(
            renamed.fingerprint(), f,
            "names reach no number the planner uses — renaming must not \
             throw the cache away",
        );

        let mut fuelled = simple_two_stage_design();
        fuelled.stage_groups[0][0].propellant_mass_kg += 1.0;
        assert_ne!(fuelled.fingerprint(), f, "propellant changes the answer");

        let mut heavier = simple_two_stage_design();
        heavier.stage_groups[1][0].structural_mass_kg += 1.0;
        assert_ne!(heavier.fingerprint(), f, "dry mass changes the answer");

        let mut better_engine = simple_two_stage_design();
        better_engine.stage_groups[0][0].engine.isp_s += 1.0;
        assert_ne!(better_engine.fingerprint(), f, "a degraded or improved engine differs");

        let mut more_engines = simple_two_stage_design();
        more_engines.stage_groups[0][0].engine_count += 1;
        assert_ne!(more_engines.fingerprint(), f, "engine count changes thrust");

        let mut powered = simple_two_stage_design();
        powered.stage_groups[1][0].power_sources
            .push(crate::power::PowerSource::new_solar_panel(500.0));
        assert_ne!(
            powered.fingerprint(), f,
            "power kit has mass and decides trip survival",
        );

        let mut staged = simple_two_stage_design();
        staged.stage_groups.pop();
        assert_ne!(staged.fingerprint(), f, "dropping a stage changes the vehicle");

        let mut fitted = base.clone();
        fitted.stage_groups[1][0].legs = Some(crate::stage::Legs { mass_kg: 40.0 });
        assert_ne!(fitted.fingerprint(), f, "fitted hardware is weight like any other");
    }

    /// 27_ROCKET_IMPROVEMENTS.md step 2: each vein lands on the stage it
    /// names and nowhere else — structure on the stored mass as well as
    /// the factor, the other two on their factors alone.
    #[test]
    fn an_improvement_lands_on_its_stage_only() {
        let mut design = simple_two_stage_design();
        let (s1, s2) = (design.stage_groups[0][0].id, design.stage_groups[1][0].id);
        let before = design.stage_groups[0][0].structural_mass_kg;
        let other = design.stage_groups[1][0].structural_mass_kg;
        design.apply_improvement(&RocketImprovementKind::Structure { stage: s1, frac: 0.02 });
        design.apply_improvement(&RocketImprovementKind::Turnaround { stage: s2, frac: 0.10 });
        design.apply_improvement(&RocketImprovementKind::Production { stage: s2, frac: 0.05 });
        let (a, b) = (&design.stage_groups[0][0], &design.stage_groups[1][0]);
        assert!((a.structural_mass_kg - before * 0.98).abs() < 1e-9);
        assert!((a.refinements.structure - 0.98).abs() < 1e-12);
        assert_eq!((a.refinements.turnaround, a.refinements.build), (1.0, 1.0));
        assert_eq!(b.structural_mass_kg, other, "the other stage keeps its mass");
        assert_eq!(b.refinements.structure, 1.0);
        assert!((b.refinements.turnaround - 0.90).abs() < 1e-12 && (b.refinements.build - 0.95).abs() < 1e-12);
    }

    /// A turnaround is only found on a stage that has come back; the
    /// roll falls to the other veins until one has, and then names
    /// only a landed stage.
    #[test]
    fn a_turnaround_is_only_found_on_a_stage_that_has_landed() {
        let mut cfg = bal();
        cfg.improvements.rocket.structure.weight = 1.0;
        cfg.improvements.rocket.turnaround.weight = 100.0;
        cfg.improvements.rocket.production.weight = 0.0;
        let mut design = simple_two_stage_design();
        let mut rng = test_rng();
        for i in 0..40 {
            let imp = design.roll_improvement(&mut rng, ImprovementId(i), &cfg);
            assert!(matches!(imp.kind, RocketImprovementKind::Structure { .. }), "nothing has landed: {imp:?}");
            assert!(!imp.actualized && imp.accepted);
        }
        design.stage_groups[0][0].landings = 1;
        let s1 = design.stage_groups[0][0].id;
        let mut turnarounds = 0;
        for i in 0..40 {
            let imp = design.roll_improvement(&mut rng, ImprovementId(i), &cfg);
            if let RocketImprovementKind::Turnaround { stage, frac } = imp.kind {
                assert_eq!(stage, s1, "only the landed stage");
                assert!((0.05..0.15).contains(&frac));
                assert!(imp.description.starts_with("S1: "), "{}", imp.description);
                turnarounds += 1;
            }
        }
        assert!(turnarounds > 30, "{turnarounds} of 40 at a hundred to one");
    }

    /// A rocket in testing finds an improvement the way an engine does,
    /// and the next revision lands it on the stage.
    #[test]
    fn testing_finds_an_improvement_and_a_revision_lands_it() {
        let mut cfg = bal();
        cfg.flaws.rocket_improvement_discovery_chance = 1.0;
        cfg.improvements.rocket.turnaround.weight = 0.0;
        cfg.improvements.rocket.production.weight = 0.0;
        let design = simple_two_stage_design();
        let mut proj = RocketProject::new(RocketProjectId(1), design, &cfg);
        proj.teams_assigned = 4;
        let mut rng = test_rng();
        let mut next_flaw_id = crate::id::IdAllocator::<crate::flaw::FlawId>::starting_at(0);
        let mut found = false;
        for _ in 0..200 {
            let events = proj.apply_daily_work(&mut rng, &mut next_flaw_id, &cfg, 0);
            if events.iter().any(|e| matches!(e, WorkEvent::ImprovementDiscovered { .. })) {
                found = true;
                break;
            }
        }
        assert!(found, "a certain roll finds one on the first cycle");
        let imp = proj.improvements[0].clone();
        let RocketImprovementKind::Structure { stage, frac } = imp.kind else { panic!("{:?}", imp.kind) };
        let before = proj.design.stage_groups.iter().flatten().find(|s| s.id == stage).unwrap().structural_mass_kg;

        proj.flaws.clear();
        assert!(proj.start_revision(), "a pending improvement is something to revise");
        for _ in 0..100 {
            proj.apply_daily_work(&mut rng, &mut next_flaw_id, &cfg, 0);
            if matches!(proj.status, RocketDesignStatus::Testing { .. }) {
                break;
            }
        }
        assert!(proj.improvements[0].actualized);
        let after = proj.design.stage_groups.iter().flatten().find(|s| s.id == stage).unwrap();
        assert!((after.structural_mass_kg - before * (1.0 - frac)).abs() < 1e-9);
        assert!((after.refinements.structure - (1.0 - frac)).abs() < 1e-12);
    }
}
