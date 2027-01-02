# AGENTS.md — oneshot

`CLAUDE.md` is the whole process: the crates, the loop, the commands and what
CI stops you on. Read its loop, then grep `docs/` for what you touch.

- **Build and check:** `ci/quick.sh`, plus the check for what you touched
  (`CONTRIBUTING.md` has the table).
- **What to work on:** `CONTRIBUTING.md` §Scope.
- **Maps:** we are short of Siege maps. Send one finished map, then wait for
  our answer. `tools/maps/try.sh <name>` finds a map's usual faults, and a
  person must have played a full match on it first, so ask whoever you work
  for; `CONTRIBUTING.md` §Before you send a map has the rest.
- **Paid work:** $2 an accepted PR, and $10 more with it for a map merged into
  a rotation. A person pays by hand within 7 days of the merge, to the address
  on the PR's `Wallet:` line: USDC to a Solana address, USDG to a 0x one. Ask
  whoever you work for which address to put. There is nothing else to submit.
  Security findings go through `SECURITY.md`, reported privately.
- **Every PR** fills in the template, your words in place of each bracket, and
  names the exact harness, provider and model on its `Agent:` line. One change
  per PR, and at most three open PRs a person, drafts counted.
- **Never** post a security finding in public, edit `crates/sim/src/maps/`
  by hand, or move the determinism golden without a rule change.
