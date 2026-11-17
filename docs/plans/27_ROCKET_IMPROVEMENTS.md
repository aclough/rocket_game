# 27 — Rocket improvements

ROADMAP "Later": *rocket projects find improvements in testing the way
engines do; the first vein is `Turnaround`* (25_3_REUSE.md §2.6).

## 1. Today

`DesignProject<D>` already carries `improvements`, rolls one per
testing cycle when `D::improvement_chance` is `Some`, actualises them
in the next revision, shows them on the project (`push_improvement_lines`)
and logs `ImprovementDiscovered` / `ImprovementActualized`. Rockets opt
out with `ImprovementKind = Never`, so a rocket project's
`improvements` is an always-empty list (saved as `[]`, so a real kind
deserialises old saves unchanged).

Engines mutate their design stats in place (`isp_s *= 1 + f`). A rocket
can't: a stage's `structural_mass_kg` is recomputed from the model by
`recompute_structural_masses` on every designer edit, so a mass taken
off the design would come back the next time the player touched a tank.
Rocket improvements have to live as **factors the model honours**.

Two things nearby are inert today and fall out of this work:
- `RocketProject.build_time_multiplier` is set by a rocket
  `BuildTimePenalty` tech deficiency but never read: stage orders
  (`ManufacturingOrder::new_stage`) take no multiplier. A rocket's
  build-time deficiency does nothing.
- 25_3's refurbishment work is balance config only.

## 2. Design

### 2.1 Three veins, each on one stage

```rust
pub enum RocketImprovementKind {
    /// This stage's structural mass down by the fraction.
    Structure { stage: StageId, frac: f64 },
    /// This stage's refurbishment work down by the fraction.
    Turnaround { stage: StageId, frac: f64 },
    /// This stage's build work down by the fraction.
    Production { stage: StageId, frac: f64 },
}
```

Display `S1: -2% dry mass`, `Booster: -10% refurbishment`, `S2: -8%
build work`, after a worded description drawn from a pool of three per
vein (`Structure`: "Thinner tank domes", "Lighter interstage truss",
"Optimized stringer layout"; `Turnaround`: "Quick-release leg pins",
"Borescope-only engine inspection", "Cooler entry burn profile";
`Production`: "Friction-stir welding fixture", "Common bulkhead
tooling", "Fewer tank inspection points"). The stage is named by its
`StageId` — the designer mints them per design and a modification
keeps them — and a record whose stage has since been removed stays in
the list, moot.

`Turnaround` is only drawn for a stage that has come back at least
once. Uprates stay an engine thing: no tier 2 for rockets in this
pass.

### 2.2 Where the effect lives

Two fields on `Stage`, both serde-defaulted so every save and every
design from before reads as it was:

```rust
pub struct Stage {
    …
    /// What testing has taken off this stage (27_ROCKET_IMPROVEMENTS.md):
    /// multipliers on the model's structural mass, on refurbishment
    /// work, on build work. 1.0 until an improvement lands.
    pub refinements: Refinements,   // { structure, turnaround, build: f64 }
    /// Times this stage has come back from a flight: the Turnaround gate.
    pub landings: u32,
}
```

- `recompute_structural_masses` scales each stage's breakdown total by
  its own `refinements.structure`, so a designer edit keeps the gain.
  `apply_improvement(Structure)` does `refinements.structure *= 1 - f`
  and scales that stage's `structural_mass_kg` in place, so the stored
  design is lighter today and the next recompute agrees.
- `order_refurbish_stage` multiplies `work_required` by the stage's
  `refinements.turnaround` (work only; material unchanged — the parts
  replaced are the parts replaced). Side boosters that come back
  separately each carry their own.
- `new_stage` multiplies build work by the stage's `refinements.build`
  and by `rp.build_time_multiplier` (Q4: the rocket build-time
  deficiency starts to bite).
- `landings` is counted on the **project's** design when a booster
  comes back (`flight_ops`, where the `InventoryStage` is pushed): the
  flown copy is a clone, the project is where testing looks. Side
  boosters count each for themselves.

The stage struct is built in 108 places (mostly test fixtures): a
mechanical sweep adding the two defaults, done in step 1.

### 2.3 Discovery

Same roll as engines, in `apply_daily_work`'s testing cycle:
`flaws.rocket_improvement_discovery_chance` (new, 0.06 against the
engine's 0.08) × `improvement_decay^found`, the decay over every
improvement on the project whatever its stage — a rocket with three
stages is not three times as improvable. Flight reviews are testing
cycles, so a flying rocket keeps finding them. The roll picks the vein
by weight — `Turnaround`'s weight counts only when some stage has
`landings > 0` — then a stage uniformly among those eligible (any
stage for `Structure` and `Production`, landed stages for
`Turnaround`). `ImprovementsConfig.rocket: RocketImprovementsConfig {
structure, turnaround, production: ImprovementRoll }`, draft:

| vein | weight | magnitude |
|---|---|---|
| Structure | 0.45 | 1–3 % |
| Turnaround | 0.35 | 5–15 % |
| Production | 0.20 | 5–12 % |

Improvements are accepted as found (no flaw risk), actualised by the
next revision — the Revise key already says "and pending improvements".

### 2.4 Variants (26_1)

A variant copies the design, so a stage carried over keeps its
refinements and its landings; a stage made fresh starts at 1.0 and
zero. It also copies the parent's **actualised** improvements into its
own list, so the Rockets pane shows where a stage's factor came from
and the decay counts them (the family has already found those).
Pending ones stay with the parent. Later finds are per project.

### 2.5 UI

Rockets pane: `push_improvement_lines` under the flaws (as the Engines
pane). Designer: the dry-mass column already reads the stored masses.
Nothing new in keys.

### 2.6 Bots and oracle

The improvement roll draws from the contingent RNG, so step 2 moves
the oracle on every seed; the 200-seed bands gate it. The basic bot
revises on discovered flaws, and pending improvements ride along as
they do for engines.

## 3. Steps

1. **The factors.** `refinements` and `landings` on `Stage` (the
   literal sweep), `recompute_structural_masses` honours the structure
   factor, refurbish work the turnaround factor, `new_stage` the build
   factor and `rp.build_time_multiplier`; a booster coming back counts
   on the project's stage. Oracle identical unless a seed's rocket
   carries a build-time deficiency (reported).
2. **The veins.** `RocketImprovementKind`, config, the roll with its
   stage pick and landing gate, `apply_improvement`, descriptions, the
   Rockets pane lines; tests for each vein landing on its stage and
   nowhere else. Bands.
3. **Variants and filing.** Actualised improvements copied to a
   variant; ROADMAP line removed; `git mv` to `docs/plans`.

## 4. Questions

1. **Veins.** `Structure`, `Turnaround`, `Production` — the right
   three? Anything you'd add (fairing mass, flyback reserve) or drop?
   USER:  This doesn't have to be too fancy, those are good.
   CLAUDE: The three it is.

2. **Turnaround only for designs that come back**, drawn from the stand
   as well as from flight reviews (§2.1, §2.3)? The alternative is to
   draw it only once the design has landed something.
   USER:  If we can have this happen only for designs that have landed that
   would be better.
   CLAUDE: Done per stage: `Stage.landings` counts on the project's design
   when that booster comes back, and `Turnaround` is drawn only for a
   stage with a landing (§2.2, §2.3).

3. **Design-level factor** (§2.2) rather than per stage: a variant's
   new stage inherits the family's lighter structure. OK?
   USER:  Would it be feasible to have all of htese be per-stage?  Turnaround is
   for a re-used stage.  I've actually built a rocket with seperately re-used
   side-boosters and that worked so we could have turnaround be reduced for
   each.
   CLAUDE: Yes — §2 rewritten per stage. Each kind names a `StageId`, each
   stage carries its own `refinements` and `landings`, and a side booster
   that lands on its own earns its own turnaround. The cost is the sweep
   over the 108 stage literals, which is step 1's bulk. One consequence to
   confirm: a variant's fresh stage starts at 1.0 (§2.4).

4. **Switching on `build_time_multiplier` for stage builds** (§2.2):
   it also makes the rocket build-time tech deficiency bite, which it
   never has. Do it here, or leave that penalty inert?
   USER:  Sounds good.
   CLAUDE: In step 1, alongside the stage's own build factor.

5. **Magnitudes** (§2.3 table) and a 0.06 discovery chance: a rocket
   flying monthly with reviews would find three or four in a couple of
   years, dry mass down ~5%, refurbishment down ~25% if it lands.
   USER:  And then diminishing returns.  Sounds about right.
   CLAUDE: The decay is `improvement_decay` (0.7) per improvement already
   on the project, over all stages together (§2.3). Production is now a
   fraction too (5–12% off that stage's build work) since it sits on
   the stage rather than the project's multiplier.

6. **Variants copy actualised improvements** (§2.4)?
   USER:  Yes
   CLAUDE: Step 3.

## 5. Record

**Step 1 — the factors** (1d423c9). `Stage.refinements: Refinements {
structure, turnaround, build }` and `Stage.landings: u32`, both
serde-defaulted; `recompute_structural_masses` and the sizing probe
`dry_mass_for` scale the breakdown by the structure factor;
`order_refurbish_stage` scales work by the turnaround factor;
`ManufacturingOrder::new_stage` takes a build multiplier, the stage's
build factor times `rp.build_time_multiplier` (Q4 — the rocket
build-time deficiency bites from here); a booster recovered counts a
landing on the project's stage. The 110 stage literals were swept from
the compiler's missing-field errors. Oracle identical.

**Step 2 — the veins** (12fca38). `RocketImprovementKind { Structure |
Turnaround | Production } { stage: StageId, frac }`,
`flaws.rocket_improvement_discovery_chance` 0.06,
`improvements.rocket` weights 0.45/0.35/0.20 at 1–3%, 5–15%, 5–12%;
the roll picks the vein by weight (turnaround only once a stage has
landed), then a stage among the eligible, then one of three stories;
`apply_improvement` lands on the named stage's factors, a structure
gain on the stored mass too; the Rockets pane lists them. `Never` is
gone. Oracle moves on every seed. Measured against a zero-chance
override that keeps the stream shift: the basic bot's failures rise
from 120 to 138 per thousand launches and its money moves within the
reshuffle noise, because a pending improvement lengthens the next
revision and a revising project is not testing (nor, for the bot,
building); halving the revision work halved the gap. Accepted as the
trade engines already make (option 1 of three offered; the others were
a cheaper per-kind actualisation cost and testing through a revision).

**Step 3 — variants.** A variant takes the parent's actualised
improvements with its stages (which keep their factors and landings),
numbering its own on from them; pending ones stay with the parent. The
ROADMAP line is gone.
