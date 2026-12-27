#!/usr/bin/env bash
# Match night (ops/README.md): the hour the title counts down to, and the bell
# in Discord. Run it on the game box. Nothing is deployed or restarted: the
# slots read both files again as they change (crates/server/src/night.rs,
# bell.rs).
#
#   ops/night.sh                                 # what is set now
#   ops/night.sh "2027-01-09 15:00" America/New_York          # a dry run: when that is, and what to post
#   ops/night.sh "sat 15:00" America/New_York --go            # set it
#       [--mode siege|big|slayer|ffa|ctf|gun]   what is played (siege)
#       [--hours 2]                             how long it runs
#       [--clock 12]                            how many minutes its matches run (as long as the mode's do)
#       [--event <id>]                          its event in Discord: the title's DISCORD button opens it
#   ops/night.sh --off                           # call it off
#   ops/night.sh --webhook [--role <id>]         # where the bell rings: asks for the address, never shows it
#   ops/night.sh --role <id>                     # whom it pings on a match night (none: nobody)
#   ops/night.sh --ring                          # a word through it, to hear that it works
set -uo pipefail
cd "$(dirname "$0")/.."

DATA=${DATA:-/home/master/oneshot-data}
SERVER=${SERVER:-https://game.elopros.com/oneshot/}
PLAY=https://elopros.com/games/oneshot/play/
NIGHT="$DATA/night.json"
DISCORD="$DATA/discord.json"

die() { echo "ops/night.sh: $*" >&2; exit 2; }
# put <file> <text>: written whole (a temp file, then a rename), the slots' alone.
put() { (umask 077 && printf '%s\n' "$2" > "$1.new") && mv -f "$1.new" "$1" || die "can't write $1"; }
field() { python3 -c 'import json,sys
try: v = json.load(open(sys.argv[1])).get(sys.argv[2])
except Exception: v = None
print("" if v is None else v)' "$1" "$2"; }
# clock <zone> <unix s>: "Sat 3 PM", as people there say it.
clock() { TZ="$1" date -d "@$2" '+%a %-I:%M %p' | sed 's/:00 / /'; }
span() { # seconds, in words
  local s=$1
  if [ "$s" -ge 86400 ]; then echo "$((s / 86400)) d $((s % 86400 / 3600)) h"
  else echo "$((s / 3600)) h $((s % 3600 / 60)) min"; fi
}
name_of() { case "$1" in
  siege) echo Siege ;; big) echo "Big Team" ;; slayer) echo "Team Slayer" ;;
  ffa) echo "Free for all" ;; ctf) echo "Capture the Flag" ;; gun) echo "Gun Game" ;;
  *) return 1 ;; esac; }
id_of() { case "$1" in siege) echo 10 ;; big) echo 6 ;; slayer) echo 11 ;; ffa) echo 3 ;; ctf) echo 8 ;; gun) echo 4 ;; esac; }
about() { case "$1" in
  siege) echo "Eight a side: break their generators, then the core" ;;
  big) echo "Eight a side on terrain, with vehicles" ;;
  slayer) echo "Four a side on the arenas" ;;
  ffa) echo "Everyone for themselves" ;;
  ctf) echo "Four a side, two flags" ;;
  gun) echo "A new gun with every kill" ;;
esac; }
pings() { local r; r=$(field "$DISCORD" role); if [ -n "$r" ]; then echo "pings role $r on a match night"; else echo "pings nobody on a match night (--role <id>)"; fi; }
# keep <webhook> <role>: the bell's file.
keep() { put "$DISCORD" "$(URL="$1" ROLE="$2" python3 -c 'import json,os
d = {"webhook": os.environ["URL"]}
if os.environ["ROLE"]: d["role"] = os.environ["ROLE"]
print(json.dumps(d))')"; }
# hook <address> <curl args…>: Discord's webhook, its address by stdin so
# that no process list shows it. Prints the answer, then its status on a line.
hook() { local url=$1; shift; printf 'url = "%s"\n' "$url" |
  curl -sS -m 15 -A 'DiscordBot (https://github.com/AnthonE/oneshot, 1)' -K - -w '\n%{http_code}\n' "$@"; }

WHEN=; ZONE=; MODE=siege; HOURS=2; CLOCK=; EVENT=; ROLE=; DO=show; GO=0
while [ $# -gt 0 ]; do
  case "$1" in
    --go) GO=1 ;;
    --off) DO=off ;;
    --webhook) DO=webhook ;;
    --ring) DO=ring ;;
    --mode) MODE=${2:-}; shift ;;
    --hours) HOURS=${2:-}; shift ;;
    --clock) CLOCK=${2:-}; shift ;;
    --event) EVENT=${2:-}; shift ;;
    --role) ROLE=${2:-}; shift; [[ "$ROLE" =~ ^[0-9]+$ ]] || die "--role is the role's id, digits (Discord: Developer Mode, right-click it, Copy Role ID)"
      [ "$DO" = show ] && DO=role ;;
    -*) die "unknown flag: $1" ;;
    *) if [ -z "$WHEN" ]; then WHEN=$1; DO=set; elif [ -z "$ZONE" ]; then ZONE=$1; else die "too much: $1"; fi ;;
  esac
  shift || die "a flag needs its value"
done
[ -d "$DATA" ] || die "no $DATA: run it on the game box (or DATA=<dir> for a look)"

case "$DO" in
show)
  at=$(field "$NIGHT" at)
  if [ -z "$at" ]; then echo "no match night is set (ops/night.sh \"sat 15:00\" America/New_York)"
  elif ! [[ "$at" =~ ^[0-9]+$ ]]; then echo "$NIGHT isn't one this wrote: the server says why it won't have it (journalctl -u 'oneshot@*' | grep night)"
  else
    mins=$(field "$NIGHT" mins); [[ "$mins" =~ ^[0-9]+$ ]] || mins=120
    left=$((at - $(date +%s)))
    when="in $(span $((left > 0 ? left : 0)))"
    [ "$left" -le 0 ] && when="on now"
    [ "$((left + mins * 60))" -le 0 ] && when="over"
    echo "$(name_of "$(field "$NIGHT" mode)") night: $(date -u -d "@$at" '+%a %-d %b %Y %H:%M') UTC, $mins min, $when"
  fi
  if [ -n "$(field "$DISCORD" webhook)" ]; then echo "the bell rings in Discord, and $(pings)"
  else echo "no bell: ops/night.sh --webhook"; fi
  ;;
off)
  rm -f "$NIGHT" && echo "no match night: the titles stop counting within seconds"
  ;;
role)
  hook=$(field "$DISCORD" webhook)
  [ -n "$hook" ] || die "no webhook yet: ops/night.sh --webhook --role $ROLE"
  keep "$hook" "$ROLE"; echo "the bell $(pings)"
  ;;
webhook)
  echo "In Discord: the channel's settings, Integrations, Webhooks, New Webhook, Copy Webhook URL."
  read -rsp "Paste it here (it isn't shown): " url || die "nothing pasted"; echo
  url=${url%%\?*}; url=${url%/}
  [[ "$url" =~ ^https://(canary\.|ptb\.)?discord(app)?\.com/api/(v[0-9]+/)?webhooks/[0-9]+/[A-Za-z0-9_-]+$ ]] || die "that isn't a webhook's address"
  # Asked first: the bell reads the file every other second.
  out=$(hook "$url"); code=${out##*$'\n'}
  [ "$code" = 200 ] || die "Discord doesn't know it (HTTP $code): nothing is changed"
  keep "$url" "${ROLE:-$(field "$DISCORD" role)}"
  echo "kept in $DISCORD: Discord is told of whoever plays from now on, and the bell $(pings). Hear it: ops/night.sh --ring"
  ;;
ring)
  url=$(field "$DISCORD" webhook)
  [ -n "$url" ] || die "no webhook yet: ops/night.sh --webhook"
  out=$(hook "$url?wait=true" -H 'Content-Type: application/json' \
    -d "{\"content\": \"oneshot's bell works. It rings here when somebody is playing: $PLAY\", \"flags\": 4, \"allowed_mentions\": {\"parse\": []}}")
  [ "${out##*$'\n'}" = 200 ] && echo "rung: look in the channel" || die "Discord didn't take it (HTTP ${out##*$'\n'})"
  ;;
set)
  [ -n "$ZONE" ] || die "whose clock? A zone after the time: America/New_York, Europe/Berlin, UTC"
  # An unknown zone would be read as UTC without a word.
  [ -f "/usr/share/zoneinfo/$ZONE" ] || die "no zone $ZONE (timedatectl list-timezones)"
  at=$(TZ="$ZONE" date -d "$WHEN" +%s 2>/dev/null) || die "\"$WHEN\" is no time I can read: \"2027-01-09 15:00\", \"sat 15:00\""
  name=$(name_of "$MODE") || die "--mode is siege, big, slayer, ffa, ctf or gun"
  mins=$(python3 -c 'import sys
try: print(round(float(sys.argv[1]) * 60))
except ValueError: print(0)' "$HOURS")
  [ "$mins" -ge 15 ] && [ "$mins" -le 720 ] || die "--hours is a quarter of one to twelve"
  [[ "$CLOCK" =~ ^[0-9]*$ ]] && { [ -z "$CLOCK" ] || { [ "$CLOCK" -ge 3 ] && [ "$CLOCK" -le 60 ]; }; } || die "--clock is 3 to 60, in minutes"
  # From a link to the event, its id: the last number in it.
  [ -n "$EVENT" ] && { EVENT=$(grep -oE '[0-9]{15,20}' <<<"$EVENT" | tail -1); [ -n "$EVENT" ] || die "--event is its id, or its link"; }
  now=$(date +%s); left=$((at - now))
  [ "$left" -gt 0 ] || die "$(TZ="$ZONE" date -d "@$at" '+%a %-d %b %Y %H:%M %Z') has been"
  [ "$left" -lt $((400 * 86400)) ] || die "that is more than a year off"

  echo "$name night: $(TZ="$ZONE" date -d "@$at" '+%A %-d %B %Y, %H:%M %Z'), for $mins min, in $(span "$left")"
  ny=$(clock America/New_York "$at"); la=$(clock America/Los_Angeles "$at")
  uk=$(clock Europe/London "$at"); de=$(clock Europe/Berlin "$at")
  echo "  which is $ny in New York, $la in Los Angeles, $uk in London, $de in Berlin"
  doors=$(($(grep -oP 'NIGHT_DOORS_S: u32 = \K[0-9 *]+' crates/proto/src/lib.rs)))
  echo "  $name opens to everyone at $(TZ="$ZONE" date -d "@$((at - doors))" '+%H:%M'), however few are on"
  if [ -n "$CLOCK" ]; then echo "  its matches run $CLOCK min"
  elif [ "$MODE" = siege ]; then echo "  its matches run Siege's own 25 min, about four in two hours (--clock 12 makes them shorter)"; fi
  case "$MODE" in slayer|ctf) echo "  a party of more than four can't play it together" ;; esac
  # The one being played isn't taken from under its people.
  was=$(field "$NIGHT" at); ran=$(field "$NIGHT" mins); BUSY=
  [[ "$ran" =~ ^[0-9]+$ ]] || ran=120
  if [[ "$was" =~ ^[0-9]+$ ]] && [ "$was" != "$at" ] && [ "$now" -ge $((was - doors)) ]; then
    end=$((was + ran * 60))
    [ "$now" -lt "$end" ] && BUSY="a match night is on till $(TZ="$ZONE" date -d "@$end" '+%H:%M %Z'): set the next one after it, or call this one off first (--off)"
  fi
  [ -n "$BUSY" ] && echo "  !! $BUSY"
  hung=$(field "$DISCORD" webhook)
  [ -z "$ROLE" ] || [ -n "$hung" ] || die "no webhook yet to ping role $ROLE by: ops/night.sh --webhook --role $ROLE"
  link="$PLAY?mode=$(id_of "$MODE")"
  echo
  echo "== for Discord (everyone reads it in their own time):"
  echo
  echo "**$name night: <t:$at:F>** (<t:$at:R>)"
  echo "$(about "$MODE"). Bots fill the empty seats. Free, in your browser, nothing to install:"
  echo "$link"
  echo "Coming? Say so here."
  echo
  echo "== for everywhere else:"
  echo
  # A night there may be the next day here.
  [ "${uk%% *}" = "${ny%% *}" ] && uk=${uk#* }
  echo "$name night on oneshot, $(TZ=America/New_York date -d "@$at" '+%A %-d %B'): ${ny#* } New York, $uk London. $(about "$MODE"). Free, in your browser: $link"
  echo
  if [ "$GO" != 1 ]; then echo "dry run: nothing is set (--go sets it)"; exit 0; fi
  [ -z "$BUSY" ] || die "$BUSY"
  [ -z "$ROLE" ] || { keep "$hung" "$ROLE"; echo "the bell $(pings)"; }
  put "$NIGHT" "$(AT=$at MINS=$mins MODE=$MODE CLOCK=$CLOCK EVENT=$EVENT python3 -c 'import json,os
e = os.environ
d = {"at": int(e["AT"]), "mins": int(e["MINS"]), "mode": e["MODE"]}
if e["CLOCK"]: d["clock"] = int(e["CLOCK"])
if e["EVENT"]: d["event"] = e["EVENT"]
print(json.dumps(d))')"
  # The live slot says it once it has read it.
  for _ in 1 2 3 4 5 6 7 8; do
    got=$(curl -fsS -m 5 "${SERVER}server.json" 2>/dev/null | python3 -c 'import json,sys
try: print((json.load(sys.stdin).get("night") or {}).get("at", ""))
except Exception: print("")')
    [ "$got" = "$at" ] && { echo "set: the server has it, and every title counts down to it"; exit 0; }
    sleep 2
  done
  echo "written to $NIGHT, but ${SERVER}server.json doesn't say it yet: is a build with match nights live? (journalctl -u 'oneshot@*' | grep 'match night')" >&2
  exit 1
  ;;
esac
