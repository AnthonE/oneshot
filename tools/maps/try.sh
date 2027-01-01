#!/bin/sh
# tools/maps/try.sh <name>: a map's usual faults, before you send it. Compiles
# maps/<name>/map.json, runs the map tests on it alone
# (crates/sim/tests/maps.rs), then walks and climbs it for what maps are most
# often sent back over (src/main.rs). Each fault says where it is; exits 1 on
# any. None is no promise: it can't tell whether the map is fun.
set -eu
cd "$(dirname "$0")/../.."
name=${1:-}
if [ ! -f "maps/$name/map.json" ]; then
  echo "usage: tools/maps/try.sh <name>, one of:" $(ls maps) >&2
  exit 2
fi
node tools/maps/compile.mjs >/dev/null
id=$(sed -n 's/^    id: \([0-9]*\),$/\1/p' "crates/sim/src/maps/$name.rs")
fail=0
MAP=$id cargo test -q -p sim --test maps || fail=1
cargo run -q --release -p faults -- "$id" || fail=1
[ $fail = 1 ] || echo "$name: none of the usual faults. Next, a person plays a full match on it (CONTRIBUTING.md)"
exit $fail
