#!/usr/bin/env python3
"""What waits on us: pull requests from outside, what the merged ones are owed,
what our games' store pages need signed, and how far the live game is behind main.

    python3 ops/desk.py              all of it
    python3 ops/desk.py --today      only what is worth a message today: work sent or
                                     a change to sign for since yesterday, money due
                                     in two days, an elo.json Elo Pros can't take, or
                                     a page it can't read; on a Friday, all of it.
                                     Nothing to say: no output
    python3 ops/desk.py --map 150    that pull request's map, and nothing else of it,
                                     on this checkout: compiled and checked
                                     (tools/maps/try.sh)

It reads git, Elo Pros' public pages and the live page's build, with no login, so
whoever runs it needs no rights to anything. It can't see a comment, or a pull
request's own words (its `Wallet:` line). An author is a git name, which anybody can
set: enough for a message, never a reason to pay.
"""
import bisect
import datetime as dt
import json
import re
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BOARD = "https://elopros.com/api/munus?game=oneshot"
STORE = "https://elopros.com/api/store/repo"  # each game's elo.json as the store took it
LIVE = "https://elopros.com/games/oneshot/play/build.json"
# What shows a waiting change and signs for it, on the machine that holds our key.
SIGN_WITH = "python3 /data/apps/scry-deploy/deploy/publish_game_manifest.py --game"
# Main as it was before the first pull request from outside: whoever had written
# any of it is us.
OURS_TO = "c4f8880"
PAY_DAYS = 7  # CONTRIBUTING.md: paid within 7 days of the merge
NEW_H = 26  # a day, and some for a run that starts late
MAP_MAX = 128 * 1024  # ours are 65 KB at most
NOW = dt.datetime.now(dt.timezone.utc)
NOTES = []  # what it could not tell, said with the rest
DOWN = []  # a page it could not read, said on any day


def git(*a, ok=False):
    p = subprocess.run(["git", "-C", str(ROOT), *a], capture_output=True, text=True)
    if p.returncode and not ok:
        sys.exit(f"desk: git {' '.join(a)}: {p.stderr.strip()}")
    return p.stdout.strip() if not p.returncode else ""


def when(iso):
    return dt.datetime.fromisoformat(iso).astimezone(dt.timezone.utc)


def get(url):
    """A public page's JSON, or None and a word on it."""
    for pause in (10, 20, None):
        try:
            with urllib.request.urlopen(url, timeout=30) as r:
                return json.load(r)
        except Exception as e:  # noqa: BLE001
            if pause is None:
                DOWN.append(f"could not read {url} ({type(e).__name__})")
                return None
            time.sleep(pause)


def word(s):
    """A stranger's word, safe to print: letters, digits and a little more."""
    return re.sub(r"[^\w .,'()&-]", "", str(s))[:40] or "?"


def public(rev, path):
    """Whether the map at `path` is in public matches as of `rev`; None: no such map."""
    text = git("show", f"{rev}:{path}", ok=True)
    return None if not text else json.loads(text).get("community") is not True


def outside():
    """Every pull request from outside: its number, author, maps, when it was sent
    and, once merged, when that was and what it is owed for."""
    git("fetch", "-q", "origin", "+refs/heads/main:refs/remotes/origin/main", "+refs/pull/*/head:refs/desk/*")
    ours = set(git("log", "--format=%an", OURS_TO).splitlines())
    opened = set(re.findall(r"refs/pull/(\d+)/merge", git("ls-remote", "origin", "refs/pull/*/merge")))
    main = git("rev-list", "--first-parent", "--reverse", "origin/main").split()
    rows, before = [], None  # before: the newest merged work with a lower number
    heads = git("for-each-ref", "refs/desk", "--format=%(refname:lstrip=2)%09%(objectname)%09%(authorname)%09%(committerdate:iso-strict)")
    for n, sha, who, at in sorted((x.split("\t") for x in heads.splitlines()), key=lambda x: int(x[0])):
        at, merged = when(at), not git("rev-list", "-n1", sha, "--not", "origin/main")
        if who not in ours:
            # Sent when its last commit was made, or after the merged one before it.
            r = {"n": int(n), "who": word(who), "sent": max(at, before or at), "open": n in opened, "landed": None}
            onto = "origin/main"
            if merged:
                # The first of main's own commits that has it.
                r["landed"] = main[bisect.bisect_left(main, True, key=lambda c: not git("rev-list", "-n1", sha, "--not", c))]
                r["merged"] = when(git("log", "-1", "--format=%cI", r["landed"]))
                onto = f"{r['landed']}^1"
            r["files"] = git("diff", "--name-only", f"{onto}...{sha}", ok=True).splitlines()
            r["maps"] = [f for f in r["files"] if re.fullmatch(r"maps/[a-z0-9_]+/map\.json", f)]
            rows.append(r)
        if merged:
            before = max(at, before or at)
    return rows


def owed(rows, board):
    """(row, dollars, due) for every bounty of a merged one that the board shows no
    payment for. A map's own is owed once, from the day it is in public matches, to
    the pull request that put it there: the map's, or a later one that moved it up."""
    price = {q["id"]: float(q["bounty_usd"]) for q in board["quests"] if q.get("bounty_usd")}
    some = lambda v: v if isinstance(v, list) else [v]  # noqa: E731
    paid = {(q, int(m[1])) for p in board["paid"] if p.get("verified_onchain") is not False
            for q in some(p.get("quest")) for l in some(p.get("pr")) if (m := re.search(r"/pull/(\d+)", str(l)))}
    if any(p.get("quiet") for p in board["paid"]):
        NOTES.append("the board has quiet payments, which name no pull request: some of this may be paid")
    merged = [r for r in rows if r["landed"]]
    due = [(r, "oneshot-pr", r["merged"]) for r in merged]
    up = {}  # map -> (the commit it went public in, whose)
    for r in merged:
        for path in r["maps"]:
            if path in up:
                up[path] = (up[path][0], r if up[path][0] == r["landed"] else up[path][1])
            elif not public(f"{r['landed']}^1", path):
                later = git("log", "--first-parent", "--reverse", "--format=%H", f"{r['landed']}..origin/main", "--", path)
                c = next((c for c in [r["landed"], *later.split()] if public(c, path)), None)
                up.update({path: (c, r)} if c else {})
    due += [(r, "oneshot-map", when(git("log", "-1", "--format=%cI", c))) for c, r in up.values()]
    return [(r, price[q], at + dt.timedelta(days=PAY_DAYS)) for r, q, at in due if q in price and (q, r["n"]) not in paid]


def ours(store):
    """The store's rows of our own games that it has read a file of."""
    return [t for t in store["titles"] if t.get("applied_at") and str(t.get("repo")).startswith("https://github.com/AnthonE/")]


def unsigned(store):
    """(game, what waits, since when) for each game whose elo.json says something on
    main that the store holds for a signature."""
    part = lambda w: w if re.fullmatch(r"[\w.-]{1,60}(\[\d+\])?", w) else "a part with an odd name"  # noqa: E731
    return [(word(t["game"]), [part(w) for w in t["waits"]], when(t["applied_at"])) for t in ours(store) if t.get("waits")]


def stuck(store):
    """(game, every day) for each file of ours that Elo Pros can't take. Said every day for
    a game whose merges land by themselves, as they don't until it is mended. Why is the
    command's to say: the store's reason can hold words out of the file."""
    return [(word(t["game"]), t["game"] == "oneshot" or bool(t.get("takes_commits"))) for t in ours(store)
            if t.get("last_error") and not re.match(r"could not fetch|http \d|404|art ", t["last_error"])]


def say(rows, debts, held, broken, live, today):
    day = lambda t: t.astimezone().strftime("%a %-d %b")  # noqa: E731
    nums = lambda ns: ", ".join(f"#{n}" for n in sorted(set(ns)))  # noqa: E731
    all_of_it = not today or NOW.astimezone().weekday() == 4
    new = [r for r in rows if not r["landed"] and NOW - r["sent"] < dt.timedelta(hours=NEW_H)]
    soon = [d for d in debts if d[2] - NOW < dt.timedelta(days=2)]
    sign = [h for h in held if all_of_it or NOW - h[2] < dt.timedelta(hours=NEW_H)]
    broken = [game for game, daily in broken if all_of_it or daily]
    if today and not (all_of_it or new or soon or sign or broken or DOWN):
        return
    for game in broken:
        print(f"STUCK    {game}: Elo Pros can't take its file. See why with {SIGN_WITH} {game}")
    for r in new:
        maps = ", ".join(m.split("/")[1] for m in r["maps"]) or "no map"
        print(f"NEW      #{r['n']} by {r['who']}: {maps}, {len(r['files'])} files")
    wait = [r for r in rows if r["open"] and r not in new]
    for who in sorted({r["who"] for r in wait}) if all_of_it else []:
        print(f"OPEN     {who}: {nums(r['n'] for r in wait if r['who'] == who)}")
    for who in sorted({d[0]["who"] for d in debts}):
        for due in sorted({day(d[2]) for d in debts if d[0]["who"] == who}, key=lambda x: min(d[2] for d in debts if day(d[2]) == x)):
            part = [d for d in (debts if all_of_it else soon) if d[0]["who"] == who and day(d[2]) == due]
            if part:
                late = ", LATE" if min(d[2] for d in part) < NOW else ""
                print(f"OWED     {who}: ${sum(d[1] for d in part):g} by {due}{late}, for {nums(d[0]['n'] for d in part)}")
    for game, what, _ in sign:
        print(f"SIGN     {game}: {', '.join(what[:6])}{f' and {len(what) - 6} more' if len(what) > 6 else ''}"
              f" needs you: {SIGN_WITH} {game}")
    if live and all_of_it:
        behind = int(git("rev-list", "--count", f"{live}..origin/main"))
        old = (NOW - when(git("log", "-1", "--format=%cI", live))).days
        shut = [r for r in rows if r["landed"] and git("rev-list", "-n1", r["landed"], "--not", live)]
        if behind:
            print(f"NOT LIVE the game is {old} days old, {behind} commits behind" + (f"; from outside: {nums(r['n'] for r in shut)}" if shut else ""))
    for x in DOWN + NOTES:
        print(f"({x})")


def check_map(n):
    """Its map alone: a map is a page of numbers, its other files are code."""
    sha = f"refs/desk/{n}"
    git("fetch", "-q", "origin", f"+refs/pull/{n}/head:{sha}", "+refs/heads/main:refs/remotes/origin/main")
    if not git("rev-list", "-n1", sha, "--not", "origin/main"):
        sys.exit(f"desk: #{n} is merged already")
    files = git("diff", "--name-only", f"origin/main...{sha}").splitlines()
    maps = [f for f in files if re.fullmatch(r"maps/[a-z0-9_]+/map\.json", f)]
    for f in files:
        print(("taken      " if f in maps else "not taken  ") + word(f.replace("/", " ")))
    if len(maps) != 1:
        sys.exit(f"desk: #{n} has {len(maps)} maps, not one")
    if int(git("cat-file", "-s", f"{sha}:{maps[0]}")) > MAP_MAX:
        sys.exit(f"desk: #{n}'s map is over {MAP_MAX // 1024} KB")
    at = ROOT / maps[0]
    at.parent.mkdir(exist_ok=True)
    at.write_text(git("show", f"{sha}:{maps[0]}") + "\n")
    return subprocess.run(["tools/maps/try.sh", at.parent.name], cwd=ROOT).returncode


def main(argv):
    if argv[:1] == ["--map"] and len(argv) == 2 and argv[1].isdigit():
        return check_map(argv[1])
    if argv not in ([], ["--today"]):
        print(__doc__)
        return 2
    rows, board, store, build = outside(), get(BOARD), get(STORE), get(LIVE)
    live = (build or {}).get("commit", "")
    live = live if re.fullmatch(r"[0-9a-f]{7,40}", live) and git("rev-parse", "-q", "--verify", f"{live}^{{commit}}", ok=True) else None
    say(rows, owed(rows, board) if board else [], unsigned(store) if store else [], stuck(store) if store else [],
        live, argv == ["--today"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
