//! The concert hall separates the opening spawns and stacks two prizes
//! on different floors without closing the aisle under the gallery.
use sim::consts::{BODY_H, BODY_R, EYE, STEP};
use sim::geom::V3;
use sim::map::by_id;

#[test]
fn the_side_boxes_break_opening_sightlines() {
    let m = by_id(12).unwrap();
    let eye = |p: V3| V3::new(p.x, p.y + EYE, p.z);
    for red in m.spawns.iter().filter(|s| s.team == 0) {
        for blue in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(
                !m.clear(eye(red.pos), eye(blue.pos)),
                "{:?} sees {:?}",
                red.pos,
                blue.pos
            );
        }
    }
}

#[test]
fn gallery_and_stalls_have_separate_pickups_and_a_clear_crossing() {
    let m = by_id(12).unwrap();
    for y in [0.0, 5.0] {
        let spot = V3::new(0.0, y, 15.0);
        assert_eq!(m.pads.iter().filter(|p| (p.pos - spot).len() < 0.1).count(), 1);
        for x in -8..=8 {
            let x = x as f32;
            assert_eq!(m.floor(x, 15.0, BODY_R, y + STEP), y);
            assert!(!m.occupied(x, 15.0, BODY_R, y, y + BODY_H));
        }
    }
}
