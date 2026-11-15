# 26 — TODO sweep

Working through `TODO.txt` top to bottom. The first item (a launch the
planner cannot route flew with no legs) is done ahead of this plan: the
launch result carries the legs it was judged on and the flight falls
back to them (`LaunchSimResult.nominal_legs`). The rest, in the order I
propose to take them — small and certain first, the one that needs its
own plan last. One commit per item, asked.

## 1. Sort missions by time to expiration (TODO 3)

`available_contracts` is sorted by market id when a month's contracts
arrive (`advance.rs`), because the Contracts tab's selection is the
index into that list. Sorting inside the market by what closes first
keeps that property: key `(market_id, bid_deadline.unwrap_or(deadline),
deadline, id)` — a solicitation closes at its bid date, a take-it-or-
leave-it contract at its deadline. The accepted list (`active_contracts`)
sorts by deadline when a contract joins it, so the flights the player
owes soonest sit on top.

The bots iterate `available_contracts` in order and pick by score; a
tie broken by position could shift, so the oracle may move. If it does
I say where and why, and the bands are the gate.

Q1. Within each market, or one flat list ordered by closing date with
    the market as a column? I lean to within-market: the headers carry
    the modifiers and the reputation target.
    USER:  What I actually meant was within mission choices when launching a
    rocket.  But also within a market is good.
    CLAUDE: Both, then. The launch picker lists `active_contracts` in
    its own order, so that list is kept in deadline order as contracts
    are won; the Contracts tab sorts within each market by closing date.

## 2. Rocket designer column alignment (TODO 5)

The header row names `Engine N Prop Burn MR Eff dV Vac dV TWR`; the
stage row has `⌀2.5m Al` between Prop and Burn, so every column from
Burn on sits two words right of its heading, and an engine label with a
`[3P]`/`[id]` tag and a ` vac` nozzle note runs past its 14 characters
and pushes the rest further. Fix: the header gains `⌀` and `Mat`
columns at the row's widths; the engine label is padded and cut to its
column (the tag kept, the name shortened); the count prints `x{:<2}`
under an `N` heading of the same width; the rule line is redrawn to the
new width. The way-down line under a stage is already its own line.

Q2. Is that the misalignment you see, or a different row? A screenshot
    or the line that looks wrong would settle it.
    USER:  Yes, that should explain it.  With a copy/paste deleting that bit
    made everything reasonable.
    CLAUDE: Header gains the two columns; the engine label is held to
    its width.

## 3. Uprates less likely the more have happened (TODO 6)

`UpratesConfig.chance_decay` (new, default 0.7): the per-cycle chance is
`chance_per_cycle × decay^n`, `n` the uprates this project has already
rolled (accepted or still on offer — there is no declining one). The
same shape as `flaws.improvement_decay`, which the tier-1 improvements
already use; today uprates roll at a flat 3 % per cycle forever, so a
long-lived engine keeps climbing. Drawn from the world stream as today,
so the oracle moves only in worlds where an uprate's roll now fails.
Measured on the 200-seed bands; the engine curve and unit-cost figures
are what to watch.

Q3. 0.7 (the fourth uprate at a third of the first's odds), or steeper?
    USER:  0.7 sounds good.
    CLAUDE: 0.7.

## 4. Staged combustion build time and price (TODO 2)

What an engine costs comes from `work.engine_build_work(complexity,
mass, propellant handling)` and `resources::engine_material_cost(preset,
mass)`: the cycle enters only through complexity (staged combustion 8
against the gas generator's 6) and through mass (60 kg of
turbomachinery against 40). So a staged-combustion engine of the same
thrust is a little heavier and a third more work, and no dearer in
parts per kilogram. Step: a probe printing, for a 900 kN kerolox engine
at each cycle, the design mass, build work in days at one team, parts
cost and the resulting per-rocket unit cost, next to the yardstick
(RD-180 against Merlin, say). Then we decide whether the 8 is the right
lever or whether the cycle should carry a work or price multiplier of
its own.

Q4. What prompted the note — too cheap, too quick, or the bot's choice
    of cycle looking wrong?
    USER:  It seems to take so much longer to build that I can't ever see
    choosing it over a gas-generator given the modest benefits.  That seems to
    be at odds with realism and game balance.
    CLAUDE: The numbers bear you out: build work is 1.43^(complexity−5),
    so complexity 8 against 6 is 2.0× the build time, and design work
    is (c/5)^2.5, another 2.05×, for +15 % thrust and a 250 bar bell.
    The probe (step 4) prints the trade in days and dollars against
    RD-180/Merlin and we pick the lever from the figures.

### 4b. Design complexity and build complexity (Q9's answer)

Today one number on the project carries three things: how hard the
design is (design work, `(c/5)^2.5`), how many flaws it draws
(`flaw_complexity`, the propellants' problems folded in), and how hard
each unit is to make (build work, `1.43^(c−5)`). Staged combustion is
two points above the gas generator on all three at once, and 21_2's
expander trouble was the same knot: one integer that had to be right
for three uses.

**The split.** `complexity` on the project stays what it is and means
design: the work to design it, the flaws it draws, the
`ComplexityPenalty` a young technology adds (deficiencies already have
their own `BuildTimePenalty`, so the penalty was design-side all along).
Build complexity is *derived*, not stored: `balance::build_complexity
(cycle, propellants)` combines a second cycle table with the same
fuel rule (`max`, +1 when equal, +1 for hydrogen), and `engine_build_
work` takes it. Nothing new in a save; no migration; a project's build
complexity follows its cycle and propellant like its handling multiplier
does.

| cycle | design (today) | build (proposed) |
|---|---|---|
| pressure-fed | 5 | 5 |
| gas generator | 6 | 6 |
| expander | 6 | 6 |
| staged combustion | 8 | 7 |
| full-flow | 9 | 7 |
| nuclear thermal | 10 | 8 |
| electric | 8 | 7 |
| solar sail | 6 | 6 |

Kerolox staged combustion then builds in 1.43 × 1.13 (mass) = 1.6× a gas
generator's time, unit cost ~1.3× at the twentieth; design 1.91× and the
flaw pool unchanged. Full-flow builds like staged combustion (the
production step is the same preburner work; its extra is in the design),
2.95× → 1.6×. Nuclear thermal 7.2× → 2.9×, electric 2.9× → 1.6×: both
were paying design complexity on the line.

**Readers.** `engine_build_work` callers — the build order
(`ManufacturingOrder::new_engine`), the floor's lead-time estimate
(`floor.rs`), the third-party catalogue price (`catalogue_price`, which
prices a vendor's unit off build work) — pass build complexity; the
yardstick and cycle probes print both. Flaws, design work, the editor's
"Complexity" line and the deficiency penalty keep the design number; the
editor line reads "Complexity: 8 (build 7)". Rockets and reactors keep
one number: a rocket's complexity prices integration and refurbishment
and there is no cycle to split on.

**Prices.** The game's staged-combustion unit prices sit at the real
RD-180/RD-191 today ($1.9–2.4k/kN against $2.4–2.6k); after the split
they fall under them, as the gas generator already does (F-1 $1.2k/kN
against $5.9k). The price *level* is a separate matter the bots' economy
is tuned to; this step moves the ratio and records the yardstick, and
the level can be its own pass if you want it.

Q10. The build table above — staged combustion and full-flow one over
     the gas generator, nuclear thermal two?
     USER:  Yeah, that looks great
Q11. Derived rather than stored (no save change, deficiency penalties
     stay design-side)? The alternative is a second stored field that a
     `BuildComplexityPenalty` could later move.
     USER:  Yes, exactly

## 5. A stage out of power hands over to the next (TODO 4)

Today the daily power tick (`Rocket::run_daily_power_tick`) pools the
attached stages' supply and batteries against the whole stack's
housekeeping, and a deficit the batteries cannot cover strands the
flight. The proposal: before stranding, shed the lowest attached stage
whose propellant is spent — it is dead mass drawing housekeeping — and
run the tick again on what is left; repeat up the stack; strand only
when the stack that remains cannot keep itself lit. A stage that still
has propellant is not shed: dropping it is the mission anyway, and the
existing stranding rule (remaining Δv against the rest of the route)
already judges that. `rocket_perf::trip_power_along` is "the same model
as the flight loop", so it sheds the same way, and the designer's
endurance line and the payload table's power flag follow.

### 5b. Design (Q5/Q6 answered: any stage; a separation)

`Rocket::run_daily_power_tick_shedding(design, sun_au) -> PowerDay`
with `shed: Vec<usize>` (the groups let go, lowest first) and `dark:
bool`. Before the real tick, a clone of the rocket runs the tick as a
dry run; if it goes dark and more than one group is still attached, the
lowest attached group is jettisoned (every stage in it, boosters
included, propellant and all) and the dry run repeats on what is left.
Then the real tick runs on the surviving stack. Dark with one group
left is dark. The dry run is what makes the order right: the tick that
fails drains every battery it can reach, so deciding after it would
shed a stage and find the upper stage's battery already flat.

The flight loop, at its brownout site: each shed group is a
`FlightEvent::Separation { group }` on the way (Q6) — pushed to
`events_reached`, its flaws rolled through `roll_event_flaws` like a
separation on the ascent, a `GameEvent::StageShedForPower { rocket_name,
stage_name }` for the log — and the remaining-Δv-against-the-route check
runs after a shed, so a stack that saved its lights but not its mission
strands there and then, by the rule that already exists. `trip_power_
along` runs the same shedding tick on its simulated rocket, so the
payload table's power flag and the designer's ETA line say what the
flight will do. The spacecraft fleet's parked tick is left as it is
(Q12).

Q12. A parked spacecraft at its destination that goes dark: shed there
     too (a spent transfer stage dropped in orbit), or leave the parked
     tick alone? I lean to leaving it: a parked craft's lower stage is
     already its own problem in the planner, and the fleet tick does
     not roll flaws.
     USER:  Yes, if a user launches with Keep to LEO they might lose the
     spacecraft to power loss if a too-big part of the booster with no power
     attached still has a bit of fuel.

Q5. Shed only spent stages (my lean), or any lower stage when the
    upper stages alone could finish the route on their own Δv?
    USER:  Any stage.  The specific probelm was that we had power only on the
    3rd stage but the 2nd still had some delta-v in it.
    CLAUDE: Any lower stage, then: when the batteries drain, the lowest
    attached stage is shed and the tick re-run on what is left; the
    existing Δv-against-the-route rule decides whether the lighter stack
    still makes it. The preview sheds the same way.
Q6. A shed stage on a flight is an event ("S1 jettisoned to save power")
    and the flight review covers it; does it count as a separation for
    the flaw rolls? I lean to yes — it is one.
    USER:  Yes, I agree.
    CLAUDE: A separation, rolled as one.

## 6. Variants: a new rocket by modification (TODO 7)

This is a feature with its own questions and gets its own plan
(`26_1_VARIANTS.md`) once the sweep is through the rest. To start it:

Q7. A variant is a new `RocketProject` whose design starts as a copy of
    another's. What does it inherit — the parent's discovered flaws as
    discovered (the shared hardware is known), the undiscovered ones as
    a shared pool, or a fresh roll? Build counts for the learning
    curve? Shelved stages (a refurbished booster flies on either)?
    USER:  Lets say known flaws, undiscovered flaws in a shared pool, and maybe
    new flaws.  Refresh the learning curve and don't share stages.
    CLAUDE: Noted for 26_1: known flaws carried as known, the
    undiscovered pool shared (found on either, fixed on each), a chance
    of new flaws from the changed parts, learning curve restarted, no
    shared stages.
Q8. Does the parent stay live, so the two are sold side by side (Falcon
    9 and Falcon Heavy), or does a variant retire its parent?
    USER:  Side by side.  One thing this is for is Falcon+Dragon as opposed to
    regular Falcon.  Or New Glenn 7/2 verus New Glen 9/4
    CLAUDE: Side by side, parent live.

## 7. Steps

1. Contracts sorted by closing date (TODO 3). Test: a month's contracts
   arrive out of order and read back market-by-market soonest first;
   accepting one puts it in deadline order.
2. Designer columns (TODO 5). Render smoke; a test that the header and
   a stage row put `Burn` and the burn figure in the same column.
3. Uprate decay (TODO 6). Test: with `n` uprates rolled the chance is
   the configured product; bands re-measured.
4. Staged-combustion probe (TODO 2), figures recorded here, then the
   knob we choose.
5. Power hand-over (TODO 4) in the flight loop and `trip_power_along`
   together. Tests: a two-stage craft whose spent first stage drains
   the battery sheds it and arrives; one whose upper stage cannot keep
   itself lit still strands; the designer's flag agrees with the flight.
6. `26_1_VARIANTS.md`.

## 8. Record

**Step 1 — contracts sorted by when they close.** `Contract::closes_on`
(bid date for a solicitation, deadline otherwise);
`GameState::sort_available_contracts` keys the market list by (market,
closes_on, deadline, id) and replaces the market-id sort at the monthly
refresh; `Company::add_active_contract` keeps the held list in
(deadline, id) order at the three places the player wins or accepts a
contract, so the launch picker, which lists `active_contracts` as is,
shows the flight owed soonest first. Test: four contracts across two
markets read back by market then closing day; three held contracts read
back by deadline.

**Step 2 — designer columns.** The heading row is built on the stage
row's layout, heading for heading, with the `⌀` and `Mat` columns it
lacked; the rule is drawn to its width. The engine label is held to its
14 characters with the tag and bell note kept whole and the name cut;
the count prints `x{:<2}`; the diameter `⌀{:>4.1}m` and the material
`{:<3}` are fixed-width in both rows. Test (render smoke): the heading
row and the first stage row of the bot's design put `Burn` over a burn
time and `TWR` over a ratio, by column.

**Step 3 — uprate decay.** `UpratesConfig.chance_decay` (0.7, serde-
defaulted) and `chance_after(rolled)` = chance × decay^rolled; the
testing-cycle roll in `project.rs` counts the project's uprates
(offered, accepted or applied) and rolls against that. Tests: the
arithmetic; a project with one uprate applied never rolls a second at
zero decay and rolls it as surely as the first at a decay of one.

**Step 4 — the staged-combustion probe.** `probes::cycles` prints every
cycle at one sea-level thrust per propellant beside the gas generator.
Kerolox at 900 kN, each as a ratio to the gas generator:

| cycle | mass | TWR | Isp vac (pad) | design days | build days | unit cost (20th) |
|---|---|---|---|---|---|---|
| pressure-fed | 1.27 | 0.79 | 0.91 | 0.81 | 0.81 | 1.06 |
| gas generator | 1.22 t, 75 | — | 311 (271) | 200 d | 123 d | $1.7M |
| staged combustion | 1.13 | 0.89 | 1.058 (1.09) | 1.91 | 2.20 | 1.62 |
| full-flow | 1.02 | 0.98 | 1.058 (1.09) | 2.45 | 2.95 | 1.91 |

Methalox and hydrolox read the same shape (staged 1.9–2.2× to design
and build, 1.6–1.9× the unit cost, for +4–5 % vacuum Isp and 10 %
less TWR). What the Isp buys, on the Falcon 9 probe's airframe with
nine scale-1 engines of each family: LEO 14.1 t → 17.0 t (+20 %), GTO
3.4 → 4.6 t (+35 %) — but nine engines at the twentieth unit cost
$15M as gas generators and $25M as staged combustion, on a rocket the
bots build for ~$18M all in, and take twice as long to build and to
design. So the offer is +20 % payload for +$10M a launch and a year
more on the critical path, which is the "modest benefit" you saw.

Where the two-times comes from: build work is `1.43^(complexity − 5)`
and design work `(complexity / 5)^2.5`, and staged combustion is
complexity 8 against the gas generator's 6 — the cycle has no cost
lever of its own; complexity carries R&D, flaws and production alike.
Against the yardstick the game's staged-combustion *prices* are right
(RD-180 $1.9k/kN in game, $2.6k real; RD-191 2.4 against 2.4) — it is
the gas generator that is cheap (F-1 $1.2k/kN against $5.9k), and the
build time that has no real-world anchor at all. The TWR table
(`first_production_twr_1mn`: staged kerolox 74 against the gas
generator's 86) is a 21_2 calibration on RD-180/RD-191/RS-27A/F-1 and
I would leave it.

Q9. The lever. (a) `work.engine_build_complexity_factor` 1.43 → 1.2:
    staged combustion builds in 1.6× a gas generator's time (unit cost
    ~1.3×), full-flow 1.7× instead of 3×; pressure-fed barely moves;
    nuclear-thermal and electric get cheaper to build too. One knob,
    already in the balance file. (b) A per-cycle production multiplier
    on build work, so only the closed cycles move and by a chosen
    amount. (c) Either, plus the design-work exponent 2.5 → 2.0 (staged
    1.91× → 1.56× to design). I lean to (a) alone: production
    complexity should grow slower than R&D complexity, and the one knob
    is the honest fix; design time is the real-world cost of staged
    combustion and the flaw pool is its real-world risk.
    USER:  Do you remember our trouble tuning hydrolox expansion cycles versus
    other things and getting the numbers to work out?  I think maybe what we
    should do is something like (b) but instead of a modifier split complexity
    into design and build.

**Step 4b — design and build complexity.** `balance::cycle_build_
complexity` (pressure-fed 5, gas generator 6, expander 6, staged
combustion 7, full-flow 7, nuclear thermal 8, electric 7, sail 6) and
`balance::build_complexity(cycle, propellants)` through the same fuel
rule; `EngineProject::build_complexity()` derives it, nothing stored.
`ManufacturingOrder::new_engine`, the floor's lead time and the
third-party catalogue price take it; design work, the flaw pool and the
deficiency penalty keep `complexity`; the engine editor reads
"Complexity: 8 (build 7)". Kerolox at 900 kN against the gas generator:
staged combustion builds in 1.54× the time (was 2.20) for 1.32× the unit
cost at the twentieth (was 1.62); full-flow 1.44× and 1.21× (were 2.95
and 1.91); design 1.91× / 2.45× and Isp +5.8 % unchanged. Yardstick:
RD-191 $2.0k/kN (real 2.4), RD-180 1.6 (real 2.6), BE-4 1.8 (real 3.3),
RS-25D 5.7 (real 56 — a different matter). Oracle identical: the bots
build gas generators and the catalogue's staged-combustion vendors did
not move the basic bot's choices. Bands pass.

**Step 5 — a stage out of power hands over to the next.**
`Rocket::run_daily_power_tick_shedding -> PowerDay { shed, dark }`: a
dry run on a copy, the lowest attached group jettisoned (every stage,
propellant and all) while the dry run goes dark and more than one group
remains, then the day charged to what survives. The flight loop sheds
at its brownout site: each shed group a `FlightEvent::Separation` on
`events_reached`, its flaws rolled, `GameEvent::StageShedForPower` for
the log, then the remaining-Δv-against-the-route check (the existing
cut), so a stack that saved its lights but not its mission strands
there. The parked fleet sheds the same way (Q12) with the event and no
flaw roll. `rocket_perf::trip_power_along` runs the shedding tick and
now carries `TripPower.stranded_on_day`: the flight loop's two
stranding rules applied the day they would apply (a shed leaving too
little for the rest of the route; a burn short of its leg), which it
never needed before because the capability figure guaranteed the Δv and
nothing could take a stage away mid-route. `trip_power*` and
`survives_trip` take the balance for the cuts. Tests: the two-group
tick sheds its lower stage, propellant and all, and is dark anyway with
nothing above to live on; the three-stage fixture with a panel on its
top stage only sheds its unpowered second stage on the way to lunar
orbit, as a separation, and arrives, where the preview agreed
beforehand; the same with a top stage too small to finish is flagged by
the preview as stranded, not dark; a craft parked in LEO sheds its dark
transfer stage and stays.

**Step 6 — variants.** `docs/plans/26_1_VARIANTS.md`, three commits
(c7ce908, 42aae50, 96c9463). TODO.txt is empty.
