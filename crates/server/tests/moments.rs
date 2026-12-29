//! Kills' links over a real match (`server::moments`): a person joins as a
//! page would, kills a bot, and what a stranger is answered at `/k/<id>` is
//! asked for over HTTP while the match runs, while it is cut and after.
//! The cutter here is a small one of the test's own, all but where the real
//! binary's child is tried.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering::Relaxed};
use std::time::{Duration, Instant};

use client_net::native::NativeClient;
use client_net::session::Session;
use proto::{moment, Msg};
use room::medals::Medals;
use room::moment::{enemys, seats, Info, Moment};
use room::replay::{Cursor, Next};
use serde_json::{json, Value};
use server::moments::Cutter;
use sim::events::Kind;
use sim::input::{Input, FIRE, JUMP};
use sim::world::Rules;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Fourteen characters that must come out as themselves everywhere.
const ODD: &str = "\"><img src=x>\\";

/// Each kill a person made of an enemy, by running the match again: what
/// `room::moment::cut` does, with no more in a file than its card needs.
fn small(replay: &[u8], log: &[u8], info: &Info, each: &mut dyn FnMut(Moment)) -> Result<u32, String> {
    let s = room::replay::verify(replay)?;
    let commit = proto::salt_commit([s.salt.0, s.salt.1]);
    let (told, mut n) = (seats(log), 0);
    let (mut c, mut w) = Cursor::open(replay)?;
    let mut medals = Medals::default();
    while let Next::Tick = c.next(&mut w)? {
        w.step_with(&c.inputs, &c.lag);
        let won: Vec<_> = medals.observe(&w).iter().map(|a| (a.slot, a.medal, a.victim)).collect();
        for e in w.events.as_slice().iter().filter(|e| e.kind == Kind::Kill) {
            let sat = told.iter().rev().find_map(|(at, m)| match m {
                Msg::Seat { slot, bot, name, .. } if *slot == e.a && *at <= w.tick => Some((*bot, *name)),
                _ => None,
            });
            let (Some(dist), Some((false, name))) = (enemys(&w, e), sat) else {
                continue;
            };
            let its = won.iter().filter(|m| (m.0, m.2) == (e.a, e.b));
            let words: Vec<_> = its.map(|m| proto::medal::info(m.1).name).collect();
            let sketch = json!({
                "v": 1, "at": info.day, "mode": info.mode, "mode_name": info.mode_name,
                "kill": { "killer": e.a, "victim": e.b, "cause": e.c, "dist": dist, "medals": words },
                "who": [{ "s": e.a, "name": name.as_str() }],
                "map": { "id": w.map.id, "name": w.map.name },
            });
            each(Moment {
                id: moment::id(&commit, w.tick, e.a, e.b),
                sketch: sketch.to_string().into_bytes(),
            });
            n += 1;
        }
    }
    Ok(n)
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("oneshot-links-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn config(dir: &Path, cutter: Cutter) -> server::Config {
    server::Config {
        bind: "127.0.0.1:0".parse().unwrap(),
        http: Some("127.0.0.1:0".parse().unwrap()),
        // Nothing to hide behind.
        maps: vec![4],
        passive_bots: true,
        linger: Duration::from_millis(300),
        moments: Some(dir.to_path_buf()),
        moments_caps: server::moments::Caps {
            free_bytes: 0,
            ..Default::default()
        },
        cutter,
        ffa: Rules {
            score_limit: 1000,
            time_limit_ms: 0,
            ..Rules::ffa()
        },
        ..server::Config::default()
    }
}

/// A person who goes after whoever stands there.
struct Hunter {
    c: NativeClient,
    /// Their kills' ids, and whether the match is over.
    kills: Vec<String>,
    over: bool,
    commit: [u8; 32],
}

impl Hunter {
    async fn join(h: &server::Handle) -> Hunter {
        let look = proto::Look::default();
        let hello = Session::hello(ODD, proto::Pass::NONE, proto::MODE_FFA, look, 0);
        let addr = format!("127.0.0.1:{}", h.addr.port());
        Hunter {
            c: NativeClient::connect(&addr, Some(h.cert_hash), hello).await.unwrap(),
            kills: Vec::new(),
            over: false,
            commit: [0; 32],
        }
    }

    async fn frame(&mut self) {
        tokio::time::sleep(Duration::from_millis(8)).await;
        let (us, eye) = self.c.session.core.own();
        let alive = us.alive;
        let now = self.c.now_ms() as u32;
        let mut i = Input::default();
        let turn = |a: f32| (a / std::f32::consts::TAU * 65536.0).round() as i32;
        let foe = self
            .c
            .session
            .core
            .latest()
            .remotes()
            .iter()
            .find(|r| r.alive)
            .map(|r| r.pos);
        if let (Some(at), true) = (foe, alive) {
            let to = at - eye;
            let flat = (to.x * to.x + to.z * to.z).sqrt();
            i.yaw = turn(to.z.atan2(to.x)) as u16;
            // From the eye down to the chest.
            i.pitch = turn((to.y - 0.4).atan2(flat)) as i16;
            i.mz = if flat > 6.0 { 127 } else { 0 };
            // Off whatever stands between them.
            i.mx = if (now / 700).is_multiple_of(3) && flat > 6.0 {
                127
            } else {
                0
            };
            i.buttons = if (now / 60).is_multiple_of(2) { FIRE } else { 0 };
            i.buttons |= if (now / 900).is_multiple_of(4) { JUMP } else { 0 };
        } else {
            // Nobody in sight: round the places a bot would look.
            let roam = sim::maps::ALL.iter().find(|d| d.id == 4).unwrap().roam;
            let to = roam[now as usize / 2500 % roam.len()];
            i.mz = 127;
            i.yaw = turn((to[2] - eye.z).atan2(to[0] - eye.x)) as u16;
        }
        self.c.update(i);
        self.c.session.loaded();
        let slot = self.c.session.core.slot;
        self.commit = self.c.session.core.salt_commit;
        for m in self.c.messages() {
            match m {
                Msg::Kill {
                    killer, victim, tick, ..
                } if killer == slot && victim != slot => {
                    self.kills
                        .push(moment::text(moment::id(&self.commit, tick, killer, victim)));
                }
                Msg::Reveal { .. } => self.over = true,
                _ => {}
            }
        }
    }

    /// Plays until `done`.
    async fn play(&mut self, done: impl Fn(&Hunter) -> bool) {
        let t = Instant::now();
        while !done(self) {
            assert!(
                t.elapsed() < Duration::from_secs(60),
                "{} kills in a minute",
                self.kills.len()
            );
            self.frame().await;
        }
    }
}

struct Got {
    code: u16,
    head: String,
    body: String,
}

async fn ask(h: &server::Handle, method: &str, path: &str) -> Got {
    let port = h.http.unwrap().port();
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    let got = Got {
        code: head.split_whitespace().nth(1).unwrap().parse().unwrap(),
        head: head.to_string(),
        body: body.to_string(),
    };
    if path.starts_with("/k/") {
        // Any page may read any of it, and only a file is ever kept.
        assert!(
            got.head.contains("Access-Control-Allow-Origin: *\r\n"),
            "{path}: {head}"
        );
        let file = got.code == 200 && path.contains(".json");
        let cache = if file { "public, max-age=86400" } else { "no-store" };
        assert!(
            got.head.contains(&format!("Cache-Control: {cache}\r\n")),
            "{path}: {head}"
        );
        assert_eq!(got.head.matches("Cache-Control").count(), 1);
    }
    got
}

async fn get(h: &server::Handle, path: &str) -> Got {
    ask(h, "GET", path).await
}

/// Asks for kill `id`'s file until it is there.
async fn ready(h: &server::Handle, id: &str) -> Got {
    for _ in 0..200 {
        let g = get(h, &format!("/k/{id}.json")).await;
        if g.code != 202 {
            return g;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{id} still waits");
}

static GATE: AtomicBool = AtomicBool::new(false);

fn gated(replay: &[u8], log: &[u8], info: &Info, each: &mut dyn FnMut(Moment)) -> Result<u32, String> {
    while !GATE.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
    }
    small(replay, log, info, each)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kill_has_its_link_from_the_moment_it_falls() {
    let d = dir("match");
    let mut cfg = config(&d, Cutter::Here(gated));
    cfg.ffa.score_limit = 2;
    let h = server::run(cfg).await.unwrap();
    let mut p = Hunter::join(&h).await;

    // Its match still plays: the card is there already, the kill isn't.
    p.play(|p| !p.kills.is_empty()).await;
    let (link, file) = (format!("/k/{}", p.kills[0]), format!("/k/{}.json", p.kills[0]));
    // The server has sent the kill before it notes it down.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let first = get(&h, &link).await;
    assert_eq!(first.code, 200);
    assert!(first.head.contains("Content-Type: text/html"), "{}", first.head);
    for said in [
        "\"og:title\" content=\"&quot;&gt;&lt;img src=x&gt;\\&#39;s ",
        "content=\"Free for all on The Range. Watch it from any side, then play. ",
        "\"og:image\" content=\"/share.jpg\"",
        "\"twitter:card\" content=\"summary_large_image\"",
        "name=\"robots\" content=\"noindex\"",
        &format!("location.replace(\"/?k={}\")", p.kills[0]),
        &format!("<a href=\"/?k={}\">", p.kills[0]),
    ] {
        assert!(first.body.contains(said), "{said}: {}", first.body);
    }
    assert!(!first.body.contains("<img"), "{}", first.body);
    let g = get(&h, &file).await;
    assert_eq!((g.code, g.body.as_str()), (202, r#"{"wait":"match"}"#));

    // Over, and being cut.
    p.play(|p| p.over).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(p.kills.len(), 2);
    let g = get(&h, &file).await;
    assert_eq!((g.code, g.body.as_str()), (202, r#"{"wait":"cut"}"#));
    // While it played the card said no more than the feed: how far off the
    // killer stood is for afterwards.
    let card = get(&h, &link).await.body;
    let (then, now) = (title(&first.body), title(&card));
    let far = |t: &str| t.split(' ').any(|w| w.trim_end_matches(',') == "m");
    assert!(!far(&then) && far(&now), "{then} / {now}");

    // Ready, and its card is the one the chats have.
    GATE.store(true, Relaxed);
    let sketch = ready(&h, &p.kills[0]).await;
    assert_eq!(sketch.code, 200);
    let v: Value = serde_json::from_str(&sketch.body).unwrap();
    assert_eq!(v["who"][0]["name"], ODD);
    assert_eq!(get(&h, &link).await.body, card);

    // The one whose link was opened is kept; the other is once it is.
    let at = |k: &str, i: usize| d.join(k).join(format!("{}.json", p.kills[i])).exists();
    assert_eq!((at("new", 0), at("kept", 0)), (false, true));
    assert_eq!(ready(&h, &p.kills[1]).await.code, 200);
    assert_eq!(
        (at("new", 1), at("kept", 1)),
        (true, false),
        "watched by its maker alone"
    );
    assert_eq!(get(&h, &format!("/k/{}.json?from=link", p.kills[1])).await.code, 200);
    assert_eq!((at("new", 1), at("kept", 1)), (false, true));
    assert_eq!(ready(&h, &p.kills[1]).await.code, 200);

    // Its head alone; and nothing but a look at it.
    let g = ask(&h, "HEAD", &link).await;
    assert_eq!((g.code, g.body.as_str()), (200, ""));
    assert!(g.head.contains(&format!("Content-Length: {}\r\n", card.len())));
    assert_eq!(ask(&h, "POST", &link).await.code, 405);
    assert_eq!(ask(&h, "OPTIONS", &link).await.code, 405);
    let g = get(&h, "/k/ok").await;
    assert_eq!((g.code, g.body.as_str()), (200, "moments"));

    // No such kill, and no such name.
    let other = moment::text(1);
    for bad in [
        &other,
        "none",
        "",
        "..%2f..%2fetc",
        "../server",
        "\"><b>",
        &p.kills[0].to_uppercase(),
    ] {
        let g = get(&h, &format!("/k/{bad}")).await;
        assert_eq!(g.code, 404, "{bad}");
        assert!(g.body.contains("This kill is gone.") && g.body.contains("<a href=\"/\">PLAY</a>"));
        assert!(!g.body.contains("<b>"));
        assert_eq!(get(&h, &format!("/k/{bad}.json")).await.code, 404, "{bad}");
    }

    // Nothing says which match it was.
    let commit = server::hex(&p.commit);
    for g in [&first, &sketch] {
        assert!(!g.head.contains(&commit) && !g.body.contains(&commit));
    }

    // The status counts it, and the offer goes with a file.
    let v: Value = serde_json::from_str(&get(&h, "/health.json").await.body).unwrap();
    let m = &v["moments"];
    assert_eq!(
        (&m["matches"], &m["kills"], &m["failed"]),
        (&1.into(), &2.into(), &0.into())
    );
    assert_eq!(m["offered"], true);
    let links = |b: &str| serde_json::from_str::<Value>(b).unwrap()["links"].clone();
    assert_eq!(links(&get(&h, "/server.json").await.body), "/k/");
    std::fs::write(d.join("off"), "").unwrap();
    assert_eq!(links(&get(&h, "/server.json").await.body), Value::Null);
    assert_eq!(get(&h, &file).await.code, 200, "the links there are still open");
    let _ = std::fs::remove_dir_all(&d);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_match_its_last_person_leaves_has_its_links() {
    let d = dir("left");
    let h = server::run(config(&d, Cutter::Here(small))).await.unwrap();
    let mut p = Hunter::join(&h).await;
    p.play(|p| !p.kills.is_empty()).await;
    let ids = p.kills.clone();
    drop(p);
    let g = ready(&h, &ids[0]).await;
    assert_eq!(g.code, 200, "{}", g.body);
    let _ = std::fs::remove_dir_all(&d);
}

fn slow(replay: &[u8], log: &[u8], info: &Info, each: &mut dyn FnMut(Moment)) -> Result<u32, String> {
    std::thread::sleep(Duration::from_secs(1));
    small(replay, log, info, each)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drain_waits_for_the_cut() {
    let d = dir("drain");
    let h = server::run(config(&d, Cutter::Here(slow))).await.unwrap();
    let mut p = Hunter::join(&h).await;
    p.play(|p| !p.kills.is_empty()).await;
    let ids = p.kills.clone();
    let left = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(p);
    };
    tokio::join!(h.drain(Duration::from_secs(30)), left);
    assert!(d.join("new").join(format!("{}.json", ids[0])).exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// A page's title, as a chat shows it.
fn title(page: &str) -> String {
    let t = page.split("\"og:title\" content=\"").nth(1).unwrap();
    t.split('"').next().unwrap().to_string()
}

/// The server's own binary cuts a real match in a child: what it makes of it
/// is `room::moment::cut`'s, and its tests'.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_binary_cuts_a_match_in_a_child() {
    let d = dir("child");
    let cutter = Cutter::Child {
        exe: env!("CARGO_BIN_EXE_oneshot-server").into(),
        max: server::moments::CUT_MAX,
    };
    let h = server::run(config(&d, cutter)).await.unwrap();
    let mut p = Hunter::join(&h).await;
    p.play(|p| !p.kills.is_empty()).await;
    let (ids, link) = (p.kills.clone(), format!("/k/{}", p.kills[0]));
    let card = get(&h, &link).await.body;
    drop(p);
    let code = ready(&h, &ids[0]).await.code;
    let n = h.ctx.moments.as_ref().unwrap().counts();
    assert_eq!((n.matches, n.failed, n.refused), (1, 0, 0));
    assert_eq!(code == 200, n.kills > 0);
    if code == 200 {
        // Now with how far it was, and every medal: `room::moment`'s own
        // tests hold those to what the room gave out.
        let now = get(&h, &link).await.body;
        let who = |b: &str| title(b).split_once("&#39;s ").unwrap().0.to_string();
        let place = |b: &str| b.lines().filter(|l| l.contains("og:description")).collect::<String>();
        assert_eq!((who(&now), place(&now)), (who(&card), place(&card)));
    }
    let _ = std::fs::remove_dir_all(&d);
}

static SAYS: AtomicU16 = AtomicU16::new(404);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn links_are_offered_once_their_address_answers() {
    let d = dir("offer");
    // nginx, before and after it is told of `/k/`.
    let front = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let links = format!("http://{}/oneshot/k", front.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = front.accept().await {
            let mut b = [0u8; 2048];
            let n = s.read(&mut b).await.unwrap_or(0);
            assert!(b[..n].starts_with(b"GET /oneshot/k/ok "));
            // One that answers everything with a page isn't us.
            let (code, said) = match SAYS.load(Relaxed) {
                1 => (200, "<html>"),
                code => (code, "moments"),
            };
            let len = said.len();
            let a = format!("HTTP/1.1 {code} X\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{said}");
            let _ = s.write_all(a.as_bytes()).await;
        }
    });
    let cfg = server::Config {
        links: Some(links.clone()),
        page: Some("https://page.example/play".into()),
        ..config(&d, Cutter::Here(small))
    };
    let h = server::run(cfg.clone()).await.unwrap();
    let m = h.ctx.moments.clone().unwrap();
    let http = load::http_client();
    let offered = || async {
        let g = get(&h, "/server.json").await;
        serde_json::from_str::<Value>(&g.body).unwrap()["links"].clone()
    };
    for (code, up) in [(404, false), (1, false), (200, true), (502, false), (200, true)] {
        SAYS.store(code, Relaxed);
        assert_eq!(m.ask(&http).await, up, "{code}");
        let want = if up { json!(format!("{links}/")) } else { Value::Null };
        assert_eq!(offered().await, want);
        assert_eq!(m.counts().offered, up);
    }
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("off"), "").unwrap();
    assert_eq!(offered().await, Value::Null);
    std::fs::remove_file(d.join("off")).unwrap();
    assert_ne!(offered().await, Value::Null);
    // The page a link leads on to is the one we were given.
    let g = get(&h, "/k/none").await;
    assert!(
        g.body.contains("<a href=\"https://page.example/play/\">PLAY"),
        "{}",
        g.body
    );

    // One that isn't an address doesn't start.
    let bad = server::Config {
        page: Some("elopros.com\"><b>".into()),
        ..cfg
    };
    assert!(server::run(bad).await.is_err());
    // And with nowhere to keep them there are none.
    let off = server::Config {
        moments: None,
        ..config(&d, Cutter::Here(small))
    };
    let h = server::run(off).await.unwrap();
    assert_eq!(get(&h, "/k/ok").await.code, 404);
    let v: Value = serde_json::from_str(&get(&h, "/server.json").await.body).unwrap();
    assert!(v.get("links").is_none());
    let _ = std::fs::remove_dir_all(&d);
}
