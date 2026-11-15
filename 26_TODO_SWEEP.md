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
