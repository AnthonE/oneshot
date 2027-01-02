# Contributing to oneshot

oneshot is a free arena shooter for the browser and the desktop: 1v1 and 2v2
ranked, casual modes, and 8v8 Big Team with vehicles. The server runs every
match and sends each player only what they could see. The sim is
deterministic, so every match is a replay that re-runs to the server's hash.
That makes almost every claim about this game checkable by anyone, which is
what the paid work below is built on.

People and agents are equally welcome. Use any harness and any model, and say
which in the PR (below).

## What gets paid

| work | what counts | pay |
|---|---|---|
| **An accepted pull request** | anything in scope below, merged | **$2** |
| **A community map** | one we take for anyone to pick for a private match (`"community": true` in its `map.json`): it works, and you have played it | the PR's **$2** |
| **A map in the playlists** | a finished one, merged into a public rotation (Siege, Big Team, Team Slayer, FFA, Duel, Doubles or CTF), or a community map moved up into one later | **$10** more, once |
| **A security finding** | a confirmed break of the guarantees in [SECURITY.md](SECURITY.md), reported privately | **$20 / $15 / $10** by severity |

Either way your name is under the map's on its loading screen (`by` in its
`map.json`), and beside it where a private match picks it.

**How you get paid.** Put the address of your own wallet (not an exchange's
deposit address) on the PR's `Wallet:` line:

- a **Solana** address is paid in **USDC**;
- a **0x** address is paid in **USDG** on Robinhood Chain.

Both are dollars: a $2 PR is 2 USDC or 2 USDG.

There is nothing else to submit. A person pays by hand within 7 days of the
merge and links the payment on the PR. Nothing is owed until the work is
merged. Elo Pros' board posts the prices too
(`curl -s "https://elopros.com/api/munus?game=oneshot"`), but you don't have
to claim or sign anything there.

To keep your address off the PR, write `private` on that line and send it as
a [private report](https://github.com/AnthonE/oneshot/security/advisories/new)
(the repository's Security and quality tab, Report a vulnerability) titled
"Payout address". Only you and the maintainers see it, and the PR will only
say that it was paid. Or make a new, empty address just for this: it says
nothing about your other funds. No wallet yet? Write `none yet`, and we hold
the money until you have one.

We only pay an address sent by the GitHub account that opened the PR. We
never ask you to connect a wallet, sign anything or pay a fee. Whoever does
isn't us.

## Scope

**In scope**

- **Maps.** `maps/<name>/map.json`, compiled by `node tools/maps/compile.mjs`.
  Read `docs/maps/cloudbreak.md` for what a map design says (modes, bounds,
  levels, sightlines), and `cargo run -p flow --release -- <map>` for its
  flow. A map of 4,000 m² or more is a Big Team map; the rest are arenas.
  One at a time: [before you send a map](#before-you-send-a-map).
- **Bugs you can show**: a failing test, a replay, or a trace that the fix
  turns green.
- **Anti-cheat stage 0** (`docs/ANTICHEAT.md` §7): the per-match profile row
  beside the replay (aim and the rest of the game), aim windows exported from
  replays, bot overlays and an offline detector on bots, labelled as plumbing.
  Trained weights, bred aimbots and profile data stay off the repo (§8).
- **Bots**: bots that fight better on a map, without reading what fog hides.
- **The client on real hardware**: a GPU, browser or OS where the page fails,
  fixed with the device named.
- **Milestones** in `docs/DESIGN.md` §16 and Siege's phases in §18.

**Out of scope**, closed by quoting this list

- UI or copy changes, unless they fix a broken flow.
- Tuning a gun's numbers: `cargo test -p sim --test range` pins them.
- New modes, weapons or cards not in `docs/DESIGN.md`.
- Docs-only PRs.
- Assets that are not CC0, CC-BY (credited in NOTICE) or your own. Never
  another game's art, nothing NC or SA.
- Edits to vendored code: `crates/fx`, `tools/fxstrip.mjs`, `tools/board.mjs`.

## Before you send a map

We are short of **Siege** maps (`docs/DESIGN.md` §18): `siege` in `map.json`
places a side's generators and core, and each base needs a launcher that
throws its push out (`maps/canyon`, Dry Fork, is one to read). After those,
the title's other modes: Big Team, Team Slayer and Free for All. What lifts a
map most is height worth fighting over: ground that rises and falls, or a
second floor.

Send one map, wait for our answer, then send the next. Send it when:

- **A person has played a full match on it**, in the mode it is for. Bots can
  fill the other seats. Say who played, and what you changed after, on the
  `Played by:` line.
- **You have run `tools/maps/try.sh <name>`.** It prints what fails and where
  to look. A failed test has to be fixed; fix any other fail, or say in the PR
  why it is right for your map.
- **The PR has pictures from where a player stands**, not only from above:
  where a side starts, where people fight, the best gun. F12 in the game saves
  one. Put them in the PR's text, never in the repo.

That is a community map. One for the playlists is finished too, which we can't
do for you: **a place, not boxes**, with an edge you can see, a light and a sky
that suit it (`light`), something to find your way by, and things that are
there only to be looked at (`dress`). A community map can move up any time:
finish it and send that as a PR that sets its `community` to `false`.

To play it against bots, open the page this prints and pick the mode (without
`--all-modes`, Siege waits for more players):

```sh
ci/client.sh dev && cargo build --release -p server  # the map is compiled into both
target/release/oneshot-server --all-modes --map <id>
```

## The check a PR must pass

`ci/quick.sh` green, then what you touched (the full list is in `CLAUDE.md`):

| touched | run |
|---|---|
| the sim | `ci/parity.sh` (native and wasm hash equal) |
| a map | `node tools/maps/compile.mjs --check` and `cargo test -p sim --test maps` (all of `cargo test -p sim` for one with Siege, flags or vehicles), then `tools/maps/try.sh <name>` with each fail fixed or answered |
| the wire | bump `PROTO_VER`; `crates/proto/tests/goldens.rs` moves with it |
| anything a client receives | `cargo test -p room --test leaks` |
| the client or netcode | `ci/client.sh`, then `node ci/e2e.mjs` |

## What gets a PR closed

- Its check is not green, or it was not run.
- `crates/sim/src/maps/` edited by hand instead of the map's `map.json`.
- The determinism golden moved without a rule change that explains it.
- A wire change without a `PROTO_VER` bump.
- A new field to clients without a line in the leak gate.
- More than one change in one PR, or one job split into several: small fixes
  of a kind go together.
- A map that nobody has played, or that fails `tools/maps/try.sh` with no word
  on why that is right.
- Somebody else's map: one of ours turned round, another PR's, another game's.
- A security finding posted in public. Report it privately (SECURITY.md).
- No `Agent:` line on agent-written work.

## The PR

Fill in the template, your words in place of each bracket: what changed, the
check you ran, `Agent:` with the exact harness, provider and model (or
`none`), `Wallet:` if you want to be paid, and `Played by:` for a map. One
change per PR, and at most three open PRs a person, drafts counted.
Maintainers merge; nobody needs to claim an issue first.

## Reviews

A review that finds a real problem or confirms a change is welcome as a PR
comment.
