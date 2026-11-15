# 26_1 — Variants: a new rocket by modification

The last item of `26_TODO_SWEEP.md` (§6, Q7–Q8 answered there): a new
rocket project that starts as a copy of another's design — Falcon 9 and
Falcon 9 with Dragon, New Glenn 7/2 and 9/4 — sold side by side with its
parent, inheriting what the shared hardware is known to be.

## 1. Where we are

- **Modify** (`[M]`, `DesignerMode::Modify`, `apply_rocket_modification`)
  changes a project in place: propellant and power only, the layout and
  engines fixed. It reworks the design for `rocket_modification_work_
  fraction` of a full design and rolls one new hidden flaw per change
  (`modification_changes`: 1 for a stage added, removed or re-engined,
  0.5 for a resize), worded for the hardware changed. The project keeps
  its flaws (`flaws_drawn`), its builds, its shelf.
- **A new project** (`start_rocket_project`) mints an id that is also
  the design's id. The learning curve is `rocket_build_counts` by
  design id; stages on the shelf are `InventoryStage.rocket_project_id`;
  engine learning is by engine project and already shared by every
  rocket that flies the engine.
- **Flaws** are per project, by `FlawId` minted from one company-wide
  allocator. A flight's discoveries come back as (project, flaw id)
  (`FlawDiscoveries.rockets`); testing's are set in `apply_daily_work`.
  A rocket flaw carries `stage_group`: whose hardware it is.

## 2. Design

### 2.1 The variant

`RocketProject.variant_of: Option<RocketProjectId>` (serde-defaulted;
`None` on every project today). Made from the designer in a third mode,
`DesignerMode::Variant { parent }`, opened with `[V] Variant` on the
Rockets pane against a project whose design is complete (Q3) — the
designer pre-filled from the parent like Modify, but with every edit
open: stages added or removed, engines and counts changed, a top stage
swapped for a crewed one (Q1). `[D] Done` calls
`Company::start_rocket_variant(parent, name, stage_groups, …)`.

### 2.2 What it inherits

- **The drawings.** Complexity is recomputed from the new design; the
  design work is the full figure × `rocket_modification_work_fraction`,
  as a modification's is (Q2) — the parent's drawings are the start.
  Status `InDesign` with that work; `flaws_drawn = true`, so completion
  draws nothing afresh.
- **The flaws, by hardware.** The parent's flaws are cloned onto the
  variant *with their ids*, discovered or not, except those whose
  `stage_group` changed: a group counts as changed when a stage in it
  has a different engine or engine count, or the group was added or
  removed (a resize keeps them, as Modify does). Endurance flaws
  (`stage_group: None`) always carry. Then the modification roll runs
  over the changes against the parent, the same `per_change` roll
  `apply_rocket_modification` makes, and the variant's own new flaws
  are minted fresh (`new flaws` in Q7). Tech deficiency ids carry: the
  same technologies.
- **The shared pool.** A flaw on both projects is the same flaw. A daily
  pass, `sync_family_discoveries`, marks a flaw discovered on every
  project of a family (root and all its variants, by `variant_of`) once
  any one of them has found it, with a `FlawDiscovered` event naming
  where it was found (Q4). Revision stays per project: fixing it on the
  parent removes the parent's copy; the variant keeps its own,
  discovered, until its own revision — each has its own hardware to
  change.
- **Not inherited.** `rocket_build_counts` is by design id, so the
  learning curve restarts (Q7: refresh). Stages on the shelf, flown
  boosters, refurbishment orders are by project (Q7: no sharing). Auto-
  build target, auto-revise and auto-retrofit start at their defaults.
  The parent's flights and launch history stay its own.

### 2.3 Side by side

The parent stays live (Q8). Retiring either leaves the other as it is
(Q5): the family link is for discoveries only. The Rockets pane shows
"variant of ALV-1" under a variant's row and the designer's title reads
"Variant of ALV-1".

### 2.4 Bots, oracle, saves

No bot makes a variant: oracle identical. Saves gain one optional field
on rocket projects; the corpus loads unchanged.

## 3. Steps (one commit each, asked)

1. **The variant project.** `variant_of`; `start_rocket_variant` with
   the flaw carry by changed group and the modification roll (the roll
   factored out of `apply_rocket_modification`, one source). Tests: a
   variant with a resized stage carries every flaw, known as known and
   hidden as hidden, with the same ids; one with a re-engined second
   stage carries none of that group's and all of the others'; the new
   flaws are the modification's; the learning count starts at zero;
   the parent is untouched.
2. **The shared pool.** `sync_family_discoveries` in the daily advance.
   Tests: found on the parent in testing, discovered on the variant the
   next day with the event; found on the variant in flight, the same
   back; fixed on the parent by a revision, still on the variant.
3. **The designer.** `DesignerMode::Variant`, `[V]`, the title and the
   row line; render smoke.

## 4. Questions

1. Variant mode allows every edit the new-design mode does, rather than
   Modify's propellant-and-power limits?
   USER:  Basically yes.  Though ideally a variant only gets to benefit from the
   research from its parent to the extent that its stages remain similar.  If we
   add a whole new stage on top that stage should have the same flaw
   distribution as in a new design.
2. Design work: the modification fraction of the variant's full figure.
   The alternative is a fraction that grows with the changes made; I
   lean to the one fraction, as Modify charges.
   USER:  Yes, exactly.
3. Only a project whose design is complete can have a variant (there
   is nothing to inherit before its flaws are drawn)?
   USER:  Yup
4. The pool's discoveries announce themselves ("Found on ALV-1, so on
   ALV-1B: …") rather than appearing silently on the variant?
   USER:  I think appearing silently is fine.
5. Retiring the parent leaves the variant live, and the other way?
   USER:  Ideally yes unless it gets very ugly in code terms.

## 5. Record

**Step 1 — the variant project.** `DesignProject.variant_of:
Option<D::Id>` (serde-defaulted, `None` everywhere but a rocket
variant). `GameState::start_rocket_variant(parent, name, stage_groups)`:
refused before the parent's flaws are drawn (Q3); a new project through
`start_rocket_project`, `flaws_drawn` set, the design work at
`rocket_modification_work_fraction` (Q2). A group is *fresh* when a
stage in it changed engine or engine count, or the group is new; the
new design's own draw (`generate_flaws` + booster flaws on the variant's
design) is kept for the fresh groups only, so new hardware carries a
new design's flaw distribution (Q1's refinement); every other group
carries the parent's flaws with their ids, found or hidden; endurance
flaws carry; a group only resized rolls the modification's chance of
one more. `modification_changes` now names each change's group
(`Change = (group, weight, words)`) and the roll is
`roll_modification_flaws`, one source for Modify and variants.
`ProjectEvent::VariantStarted { parent }`. Tests: a resize carries all
four of a parent's flaws, found as found, with at most the one extra;
a re-engined second stage carries the first and third groups' and the
endurance flaw, and every new flaw is the second group's; the learning
count starts at zero, the parent untouched, the work the fraction; no
variant before the parent's design is complete.

**Step 2 — the shared pool.** `GameState::sync_family_discoveries`,
daily after the fleet tick: families by `variant_of` to a root; a flaw
id discovered on any member is marked discovered on every member that
still carries it, with no event (Q4). Revision stays per project. Test:
found on the parent and on the variant, each on the other the next day,
quietly; removed from the parent by a revision, still on the variant,
found.

**Step 3 — the designer.** `DesignerMode::Variant { parent }`;
`RocketDesignerState::variant_of` (pre-filled like Modify, every edit
open, named "<parent> B" until renamed); `[V]` on the Rockets pane (listed
in the `?` modal; the pane's hint bar is at its width), refused until
the parent's design is complete; `[D]` calls
`start_rocket_variant` after promoting any engines the session created
(the promotion factored out of the new-design path); the title reads
"Variant "X" of Y"; the pane's detail lines say "Variant of Y: flaws
found on either are found on both". Retiring either leaves the other as
it is (Q5): the link is read only by the sync. Render smoke covers the
mode.
