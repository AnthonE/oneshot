//! A match as the live mixer plays it, off a tape and with no sound card: how
//! a box that has none judges a mix (by its log, its spectrogram, its level).
//!
//! ```sh
//! ci/film.sh record traces/film/siege.tape 340 10 3
//! HEAR=../../traces/film/siege.tape cargo test hear -- --ignored --nocapture
//! ```
//!
//! Writes the tape's name with `.wav` and `.log` (each cue: seconds, its cut,
//! its level and pitch, metres from us; and each of the announcer's lines
//! about the match, as he says it. His medals are the HUD's to ask for, and
//! there is none here).

use std::io::Write;
use std::sync::Arc;

use bevy::prelude::*;
use mix::{Clip, Cmd, Shared, Stream};

use super::{decide, file, names, speak, voices, Cues, Ear, Heard};
use crate::look::rig::EyeCam;

const HZ: u32 = 60;

#[test]
#[ignore = "wants a tape: HEAR=<tape>"]
fn hear() {
    let Ok(path) = std::env::var("HEAR") else {
        return;
    };
    let tape = client_net::tape::read(&std::fs::read(&path).unwrap()).unwrap();
    let end = tape.end_ms();
    let mut app = App::new();
    app.insert_non_send_resource(crate::LinkRes(Box::new(crate::link::Tape::new(tape))))
        .insert_resource(Ear::new())
        .insert_resource(crate::loading::Cover { up: false })
        .init_resource::<Heard>()
        .init_resource::<Cues>()
        .init_resource::<Time>()
        .init_resource::<crate::Seen>()
        .init_resource::<crate::Look>()
        .init_resource::<crate::siege::Siege>()
        .init_resource::<crate::settings::Settings>()
        .init_resource::<crate::look::truck::HullSound>()
        .add_systems(Update, (crate::siege::read, decide).chain());
    let eye = app
        .world_mut()
        .spawn((EyeCam, Transform::default(), GlobalTransform::default()))
        .id();
    let shared = Arc::new(Shared::default());
    let mut out = Stream::new(shared.clone());
    {
        let mut ear = app.world_mut().resource_mut::<Ear>();
        for n in names().into_iter().chain(voices()) {
            let ogg = std::fs::read(std::path::Path::new("assets").join(file(&n))).expect(&n);
            let pcm = crate::film::mix::decode(&ogg).unwrap();
            let mono: Vec<f32> = pcm.chunks_exact(2).map(|f| f[0]).collect();
            let secs = mono.len() as f32 / mix::RATE as f32;
            let id = ear.handed(&n, secs).unwrap();
            let clip = Clip::from_f32(&mono, mix::RATE);
            ear.cmds.push(Cmd::Install { id, clip });
        }
        ear.mixer = Some(shared);
    }
    let base = std::path::Path::new(&path);
    let mut log = std::io::BufWriter::new(std::fs::File::create(base.with_extension("log")).unwrap());
    let mut pcm: Vec<u8> = Vec::new();
    let dt = 1.0 / HZ as f64;
    // Till when he is speaking, seconds.
    let mut until = 0.0;
    for frame in 0..(end / 1000.0 * HZ as f64) as u64 {
        let w = app.world_mut();
        let at = {
            let mut link = w.non_send_resource_mut::<crate::LinkRes>();
            link.0.tape().unwrap().replay.clock_ms += dt * 1000.0;
            link.0.update(Default::default());
            let now = link.0.now_ms();
            let core = &mut link.0.session_mut().core;
            let (mut heard, mut seen) = (Vec::new(), crate::Seen::default());
            core.drain_events_into(now, &mut heard);
            core.others_into(now, &mut seen.others);
            core.vehicles_into(now, &mut seen.vehicles);
            let (f, p) = core.own();
            let turn = core::f32::consts::TAU / 65536.0;
            let (yaw, pitch) = (f.yaw as f32 * turn, f.pitch as f32 * turn);
            let look = Vec3::new(pitch.cos() * yaw.cos(), pitch.sin(), pitch.cos() * yaw.sin());
            let at = Transform::from_xyz(p.x, p.y + f.body.eye_h(), p.z).looking_to(look, Vec3::Y);
            w.resource_mut::<Heard>().0 = heard;
            *w.resource_mut::<crate::Seen>() = seen;
            at
        };
        w.entity_mut(eye).insert((at, GlobalTransform::from(at)));
        w.resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f64(dt));
        app.update();
        let now = frame as f64 * dt;
        let mut ear = app.world_mut().resource_mut::<Ear>();
        if let Some(line) = speak(&mut ear, &mut Vec::new(), &mut until, now as f32) {
            writeln!(log, "{now:7.2} voice/{line}").unwrap();
        }
        for c in &app.world().resource::<Cues>().0 {
            let far = c.at.map_or(0.0, |p| p.distance(at.translation));
            writeln!(log, "{now:7.2} {:20} {:.2} x{:.2} {far:5.0} m", c.name, c.gain, c.speed).unwrap();
        }
        for _ in 0..mix::RATE / HZ * 2 {
            let s = (out.next().unwrap() * 32767.0) as i16;
            pcm.extend(s.to_le_bytes());
        }
    }
    let mut ff = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "s16le", "-ar", &mix::RATE.to_string()])
        .args(["-ac", "2", "-i", "pipe:0"])
        .arg(base.with_extension("wav"))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    ff.stdin.take().unwrap().write_all(&pcm).unwrap();
    assert!(ff.wait().unwrap().success());
}
