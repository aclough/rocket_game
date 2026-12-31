# 29 — Telling spacecraft apart, and getting rid of them

From TODO: *spacecraft in flight should get a number to distinguish it
from others of the same design*, *the ability to remove spacecraft*, and
*the list of destinations doesn't scroll when doing free flight*.

Done, all five steps: the record is in §8.

## 1. What is wrong today

Your save of June 2011 has eight spacecraft with two names between them:
three `Capsule` on Earth's surface, and five `Explorer` (one in SSO, three
on the Moon, one on Bennu).

- **Names.** A vehicle is called what its design is called, from the shelf
  to orbit, in every list, event and mission. Two Explorers on the Moon
  cannot be told apart anywhere.
- **They never go away.** Spent landers and landed capsules stay in the
  fleet for good, and in every list that picks from it.
- **Lists run off the screen.** The destination list of `[F]`ly does not
  scroll, nor do the lists that pick a spacecraft. Nor does the Launches
  tab itself: with a few rockets, missions and flights above them, the
  spacecraft at the bottom cannot be seen at all.
- **The cursor does not reach them.** On Launches it runs over ready
  rockets and missions, so every action on a spacecraft starts by picking
  it out of a list, and `[P]` cannot plan with one.

## 2. Numbers

Each vehicle gets a number when it launches, counted per design:
`Explorer 1`, `Explorer 2`. A vehicle carried by another gets its own.
It keeps the number for good: in flight, parked, docked and in the events.

- **Data.** `RocketProject.flights`, there but never counted for a rocket,
  counts, and the number goes
  into the vehicle's name when it launches. A vehicle's name is already a
  string that goes with it through flight, payload and spacecraft, so
  nothing else has to learn about numbers. Variants count for themselves.
- **When.** At launch and not when built: on the shelf any unit of a
  design will do, and the game picks one. A launch that stays on the pad
  uses no number up.
- **Old saves** (save version 13). Vehicles already out there are numbered
  in the order they launched, and the count goes on from there. Past
  events and launch history keep the names they had.

## 3. The cursor reaches spacecraft

The cursor on Launches runs over ready rockets, missions, then spacecraft,
and the tab scrolls to keep it on screen. With it on a spacecraft:

| Key | Does |
|---|---|
| `F` | fly this one: straight to the destinations |
| `D` | dock this one: straight to what it can dock with |
| `U` | undock something from this one |
| `C` `T` | collect or transfer, listing only what this one can do |
| `P` | plan a mission with it, already in space where it is |
| `X` | remove it (§4) |

With the cursor on anything else, the first five work as they do today
and ask which spacecraft. In-flight vehicles stay off the cursor, since
there is nothing to do to them.

## 4. Removing one

`[X]` on a spacecraft asks, naming it and what is aboard, and `[Y]` removes
it with everything docked to it. One that carries nothing and cannot reach
anywhere goes at once, without asking. No money either way. Refused while it is
on a running mission. A contract whose cargo was aboard stays open until
its deadline, as it does when cargo is lost. It is logged as an event.

`[N]` renames one (Q4). The new name replaces the whole of the old one,
number and all, and goes with the vehicle from then on.

## 4b. Back on Earth (Q2)

A vehicle that comes down on Earth in one piece goes back to the shelf the
way a booster does (25_3_REUSE.md §2.4): not as a whole, but as its
stages, each `flown` or, after a hard landing, `damaged`. `[F]` on
Manufacturing refurbishes them, auto-build does it by itself, and the next
rocket of that design is built from them.

- **What goes back.** Every stage still attached, and those of anything
  docked to it. A stage dropped on the way is gone. A vehicle on a running
  mission waits until the mission is over.
- **Which flights.** Every intact landing on Earth, whether or not the
  launch was to keep the vehicle (Q5).
- **Data.** A stage needs what it cost and how often it has flown, and a
  vehicle forgets both when it launches. They go on `StageState`
  (`build_cost`, `flights`), the per-stage record a vehicle already takes
  with it in flight, parked and docked, so there is no new thing to copy
  about. The flaws built into its engines travel with it already.
- **Costs.** The booster's figures for now: 30% of the build work, 10% of
  the parts, double work if damaged. The `Turnaround` improvement works on
  them as it does on boosters.
- **Balance.** The capsule bot lands on Earth, so its costs fall. Its band
  is measured before and after. It also bears on your TODO that the
  orbital foundry pays too little, so that is best judged after this.
- **Old saves.** Your three capsules go to the shelf when the save loads,
  at their share of the design's cost.

## 4c. Renaming a rocket design (Q4)

A variant is called `<parent> B` without asking, so a variant of a variant
is `Launcher B B`, and nothing can rename it. Two changes:

- `[Shift+V]` asks for the name first, with the next free letter filled
  in: `Launcher B`, then `Launcher C`, also from `Launcher B`.
- `[Shift+N]` on the Rockets tab renames any design, variant or not, at
  any time. Units on the shelf and orders in the queue follow; vehicles
  already launched, events and history keep the name they flew under. The
  count goes on, so the next launch after `Launcher B 7` is `Medium 8`.

Two designs cannot have the same name, or their numbers could not be told
apart. Engines and reactors keep the name they were designed with (Q6).

## 5. Lists that scroll

One helper keeps the selected row of a list on screen, used by the
destination list, the lists that pick a spacecraft, dock and undock, and
the cargo lists.

## 6. Steps

1. **Lists scroll**, and the Launches tab with them.
2. **Numbers**, with the save migration.
3. **The cursor and its keys**, removing and renaming a spacecraft.
4. **Renaming a rocket design**, and asking for a variant's name.
5. **Back on Earth**: stages to the shelf, with the capsule band measured.

One commit each, for you to try. The simulator behind the balance bands
pairs a launch with its result by the vehicle's name (`sim.rs`), so step 2
has to keep that pairing right. Numbers make it exact where it is now
"oldest flight of that name first", so the success rate by launch could
shift a little; the game itself plays the same. Step 2 reruns the bands.

## 7. Questions

1. **Which vehicles are numbered?** Everything launched, so also
   `Launcher B 14` in the history and events, or only what can stay in
   space? I'd number everything: one rule, and a launch count on your
   workhorse is nice to see.

   USER:  Yes, that's best.

2. **What becomes of a vehicle that is back on Earth?** Your three landed
   capsules sit in the fleet and cannot do anything. (a) They stay until
   removed with `[X]`; (b) they leave the fleet on their own once empty;
   (c) they go back to the shelf after a refurbishment, the way boosters
   do. I'd do (b) now. (c) is the best game, but it is a reuse feature
   with its own costs and balance, so a plan of its own.

   USER:  I think I'll go with (c) for consistency.
   CLAUDE: §4b. The booster's own machinery does it, so it fits here as
   the last step rather than needing a plan of its own.

3. **Is removing free?** I'd keep it free, and without a disposal burn or
   any effect on reputation: it is there to tidy the list.

   USER:  Yes.

4. **Naming them yourself?** `[N]` on a spacecraft could rename it. Easy
   once the cursor reaches them. In, or not worth a key?

   USER:  Yes, lets do that.  Also, we should have a way to rename rocket
   Varients.
   CLAUDE: Both in: §4 for a spacecraft, §4c for a design.

5. **Vehicles nobody asked to keep.** `[L]` launches a rocket that is
   discarded on arrival, `[K]` keeps it. A capsule launched with `[L]`
   that lands safely on Earth is thrown away today. A booster comes back
   whichever key was used, so I'd recover these too. Agree?

   USER:  Yup.

6. **Renaming rockets: is §4c what you meant?** Any design at any time, and
   a name asked for when a variant is made. And should engines and
   reactors get the same? I'd leave them out until you miss it.

   USER:  Yes, that looks great.
   CLAUDE: Renaming later was to be in only if it is easy. It is: the name
   is kept on the design, the units on the shelf and the orders.

## 8. Record

**Step 1 (lists scroll)** done. One helper, `render_list_modal`, keeps the
selected entry between a dialog's heading and its keys. The fly, dock,
undock and cargo lists use it, and so do the engine picker, the vendor
catalogue and the designer's location list. The Launches tab follows its
cursor, and `[PgDn]` and `[PgUp]` go through what is below it.

**Step 2 (numbers)** done. `launch_mission` is the one way off the pad, so
it numbers the vehicle and whatever it carries there, after a scrub has
been ruled out. The count is the project's `flights`, which already meant
this and was only counted for engines, so there is no new field. A vehicle
lost on the way up has used its number. A booster is named after its
rocket: `Launcher 3 booster`.

**Step 3 (the cursor, removing, renaming)** done. A key on a spacecraft
starts at the second question of the dialog it already had, so there is
one path for both ways in. If the key cannot do anything, the status line
says why, by name. `[P]` takes a spacecraft that carries nothing, as a
mission does. A spacecraft carrying one that is on a running mission is
refused by `[X]` too. The keys for a spacecraft that had no room in the
title, `[N]` and `[X]`, are in the section's heading.

**Step 4 (naming rocket designs)** done, as §4c has it. A new design's
name is checked too, so no two designs share one from here on; a save that
has two of a name keeps them. A mission's units waiting for their launch
are renamed with the rest. `[N]` on the Rockets tab is now the small
letter only.

**Step 5 (back on Earth)** done. One rule, `shelve_landed`, run twice a
day: what is on Earth's surface and on no running mission is taken apart
for the shelf. So it covers `[L]` and `[K]`, the end of a mission, and the
vehicles in old saves, on the first day after loading. Those have no cost
recorded, and take their stage's share of what the design costs by dry
mass. No new save version was needed.

- `StageState` also keeps whether the stage has been through a hard
  landing, anywhere, since a vehicle can come home long after one.
- Flown stages are called after their rocket on the shelf, `Capsule S1`,
  boosters too: they used to be a bare `S1`.
- Capsule bot, 200 seeds, before and after: bankrupt 30 and 31,
  profitable 109 and 109, launches a median 28 and 28. In 40 games it got
  44 capsules back and refurbished them all. It makes little difference
  because its capsule is about $0.5M of an $11M rocket; a refurbishment
  takes about $0.06M in parts. A dearer capsule gains more.
