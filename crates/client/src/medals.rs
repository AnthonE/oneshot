//! Medals on screen, and the carnage report. Our latest medals sit in a row
//! low on the left, small: each a name on a faint ground with a bar of its
//! colour at its left, popping in a little and fading out, coloured by its
//! kind:
//! the multi-kill rungs amber growing to red, sprees violet, the rare kills
//! gold, the rest ice, assists grey. Once the match is over, everyone's
//! report: kills, deaths, assists, KDA (kills + assists / 3 − deaths),
//! accuracy, damage dealt, best spree and their medals; ours spelled out
//! below. Read from `HudState`; nothing is decided here.

use bevy::prelude::*;
use proto::medal as md;
use proto::Msg;

use crate::hud::{HudState, MEDAL_S};
use crate::ui;

/// A new medal comes in this much bigger and settles in this long.
const POP_SCALE: f32 = 1.15;
const POP_S: f32 = 0.14;
/// The last this-long of a medal's time on screen, it fades.
const FADE_S: f32 = 0.6;
/// Just over the shield; over the net graph too while it is up.
const ROW_BOTTOM: f32 = 74.0;
const ROW_BOTTOM_NET: f32 = 160.0;

/// A badge's ground, at its most.
const GROUND: Color = Color::srgba(0.02, 0.04, 0.07, 0.42);

#[derive(Component)]
pub struct MedalRow;

#[derive(Component)]
pub struct Badge {
    at: f32,
    colour: Color,
}

#[derive(Component)]
pub struct CarnagePanel;

/// A medal's colour: what kind it is, and for a multi-kill how far up.
pub fn colour(id: u8) -> Color {
    let gold = ui::GOLD;
    match md::info(id).family {
        md::Family::Multi => {
            let rung = md::MULTI.iter().position(|&m| m == id).unwrap_or(0) as f32;
            let u = rung / (md::MULTI.len() - 1) as f32;
            Color::srgb(1.0, 0.78 - 0.52 * u, 0.22 + 0.16 * u)
        }
        md::Family::Spree => Color::srgb(0.78, 0.55, 1.0),
        md::Family::Assist => Color::srgb(0.75, 0.78, 0.82),
        md::Family::Style => match id {
            md::PERFECT | md::PERFECTION | md::EXTERMINATION | md::KILLJOY | md::GAME_WINNER => gold,
            _ => Color::srgb(0.55, 0.86, 1.0),
        },
    }
}

pub fn setup(mut commands: Commands) {
    commands.spawn((
        MedalRow,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(22.0),
            bottom: Val::Px(ROW_BOTTOM),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(6.0),
            ..default()
        },
    ));
}

fn badge(id: u8, at: f32) -> impl Bundle {
    let c = colour(id);
    (
        Badge { at, colour: c },
        Node {
            padding: UiRect {
                left: Val::Px(7.0),
                right: Val::Px(9.0),
                top: Val::Px(3.0),
                bottom: Val::Px(3.0),
            },
            border: UiRect::left(Val::Px(2.0)),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(GROUND),
        BorderColor::all(c),
        UiTransform::default(),
        children![(
            Text::new(md::info(id).name.to_uppercase()),
            ui::display(14.0),
            TextColor(c),
            crate::hud::SHADOW,
        )],
    )
}

/// The row: rebuilt when a medal comes or goes, each badge's pop and fade
/// every frame.
#[allow(clippy::type_complexity)]
pub fn row(
    mut commands: Commands,
    time: Res<Time>,
    st: Res<HudState>,
    mut row: Query<(Entity, &mut Node), With<MedalRow>>,
    mut badges: Query<(
        &Badge,
        &mut UiTransform,
        &mut BackgroundColor,
        &mut BorderColor,
        &Children,
    )>,
    mut texts: Query<&mut TextColor>,
    mut built: Local<(u32, usize)>,
) {
    let Ok((r, mut node)) = row.single_mut() else {
        return;
    };
    let bottom = Val::Px(if st.net { ROW_BOTTOM_NET } else { ROW_BOTTOM });
    if node.bottom != bottom {
        node.bottom = bottom;
    }
    let now = time.elapsed_secs();
    if *built != (st.medals_gen, st.medals.len()) {
        *built = (st.medals_gen, st.medals.len());
        commands.entity(r).despawn_related::<Children>();
        commands.entity(r).with_children(|c| {
            for &(id, at) in &st.medals {
                c.spawn(badge(id, at));
            }
        });
        return;
    }
    for (b, mut xf, mut bg, mut border, kids) in &mut badges {
        let age = now - b.at;
        let scale = if age < POP_S {
            POP_SCALE - (POP_SCALE - 1.0) * age / POP_S
        } else {
            1.0
        };
        if xf.scale.x != scale {
            xf.scale = Vec2::splat(scale);
        }
        let a = ((MEDAL_S - age) / FADE_S).clamp(0.0, 1.0);
        bg.set_if_neq(BackgroundColor(GROUND.with_alpha(GROUND.alpha() * a)));
        border.set_if_neq(BorderColor::all(b.colour.with_alpha(a)));
        for k in kids {
            if let Ok(mut t) = texts.get_mut(*k) {
                t.set_if_neq(TextColor(b.colour.with_alpha(a)));
            }
        }
    }
}

/// One seat's line of the report.
struct Line {
    slot: u8,
    kills: u16,
    deaths: u16,
    assists: u16,
    betrayals: u16,
    shots: u16,
    hits: u16,
    heads: u16,
    damage: u16,
    taken: u16,
    best_spree: u16,
    gens: u16,
    ring_s: u16,
    cards: u16,
    best_multi: u8,
    medals: Vec<(u8, u8)>,
}

impl Line {
    /// What Siege's play was worth, as it earns cards (`sim::consts::MERIT_KILL`
    /// and the rest): what its report is in the order of.
    fn worth(&self) -> u32 {
        use sim::consts::{MERIT_BREAK, MERIT_KILL, MERIT_RING_MS};
        self.kills as u32 * MERIT_KILL as u32
            + self.gens as u32 * MERIT_BREAK as u32
            + self.ring_s as u32 / (MERIT_RING_MS / 1000)
    }
}

fn line(m: &Msg) -> Option<Line> {
    let &Msg::Carnage {
        slot,
        kills,
        deaths,
        assists,
        betrayals,
        shots,
        hits,
        heads,
        damage,
        taken,
        best_spree,
        gens,
        ring_s,
        cards,
        best_multi,
        medals,
    } = m
    else {
        return None;
    };
    // The rare first, then the most.
    let mut ms: Vec<(u8, u8)> = (1..md::COUNT as u8)
        .filter(|&id| medals[id as usize] > 0)
        .map(|id| (id, medals[id as usize]))
        .collect();
    ms.sort_by_key(|&(id, n)| (!md::rare(id), std::cmp::Reverse(n), id));
    Some(Line {
        slot,
        kills,
        deaths,
        assists,
        betrayals,
        shots,
        hits,
        heads,
        damage,
        taken,
        best_spree,
        gens,
        ring_s,
        cards,
        best_multi,
        medals: ms,
    })
}

fn listed(ms: &[(u8, u8)], n: usize) -> String {
    let each: Vec<String> = ms
        .iter()
        .take(n)
        .map(|&(id, k)| {
            let name = md::info(id).name;
            if k > 1 {
                format!("{name} x{k}")
            } else {
                name.to_string()
            }
        })
        .collect();
    let more = ms.len().saturating_sub(n);
    let mut s = each.join(" · ");
    if more > 0 {
        s.push_str(&format!(" +{more}"));
    }
    s
}

/// Widths of the report's columns, px: the name, the numbers, the medals.
/// B is betrayals (our own side killed), HEADS the rounds that hit a
/// head, TAKEN the damage taken, MULTI the best multikill.
const COLS: [(&str, f32); 13] = [
    ("PLAYER", 160.0),
    ("K", 36.0),
    ("D", 36.0),
    ("A", 36.0),
    ("B", 36.0),
    ("KDA", 52.0),
    ("ACC", 52.0),
    ("HEADS", 56.0),
    ("DMG", 56.0),
    ("TAKEN", 60.0),
    ("SPREE", 56.0),
    ("MULTI", 52.0),
    ("MEDALS", 230.0),
];
/// Siege's: GENS the enemy generators and cores broken with them in the ring,
/// RING the time in rings being fought for, CARDS those played, in place of
/// the finer points of shooting.
const SIEGE_COLS: [(&str, f32); 12] = [
    ("PLAYER", 160.0),
    ("K", 36.0),
    ("D", 36.0),
    ("A", 36.0),
    ("GENS", 52.0),
    ("RING", 56.0),
    ("CARDS", 56.0),
    ("KDA", 52.0),
    ("ACC", 52.0),
    ("DMG", 56.0),
    ("TAKEN", 60.0),
    ("MEDALS", 230.0),
];

fn cell(s: String, w: f32, font: TextFont, c: Color) -> impl Bundle {
    // An empty text is as tall as a line of the default type, half as tall
    // again as the row: sixteen of them ran off the top of the screen.
    let s = if s.is_empty() { " ".into() } else { s };
    (
        Node {
            width: Val::Px(w),
            ..default()
        },
        children![(Text::new(s), font, TextColor(c))],
    )
}

/// The report, once the match is over and the rows have come: rebuilt when
/// a row comes, gone when the next match starts.
pub fn carnage(
    mut commands: Commands,
    link: NonSend<crate::LinkRes>,
    st: Res<HudState>,
    panel: Query<Entity, With<CarnagePanel>>,
    (touch, kills): (Res<crate::touch::Touch>, Res<crate::moments::Kills>),
    mut shown: Local<usize>,
) {
    let s = link.0.session();
    let over = s.ready && s.core.phase() == sim::world::Phase::Over;
    let n = if over { st.carnage.len() } else { 0 };
    if n == *shown {
        return;
    }
    *shown = n;
    for e in &panel {
        commands.entity(e).despawn();
    }
    if n == 0 {
        return;
    }
    let me = s.core.slot;
    let teams = s.core.rules.teams;
    let siege = s.core.rules.siege;
    let cols: &[(&str, f32)] = if siege { &SIEGE_COLS } else { &COLS };
    let mut lines: Vec<Line> = st.carnage.values().filter_map(line).collect();
    lines.sort_by_key(|l| {
        let side = if teams { l.slot & 1 } else { 0 };
        let worth = if siege { l.worth() } else { l.kills as u32 };
        (side, std::cmp::Reverse(worth), l.deaths, l.slot)
    });
    let width: f32 = cols.iter().map(|c| c.1).sum();
    // Sixteen seats over a finger's boxes fill a phone from edge to edge: the
    // table stays, what heads it and repeats it goes.
    let tight = touch.on && lines.len() > 8 && kills.on_report(&s.core.salt_commit);
    let mine = lines
        .iter()
        .find(|l| l.slot == me && !tight)
        .map(|l| listed(&l.medals, usize::MAX));
    commands
        .spawn((
            CarnagePanel,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                bottom: Val::Percent(12.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(3.0),
                    padding: UiRect::all(Val::Px(14.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(ui::SHADE),
            ))
            .with_children(|p| {
                p.spawn((
                    crate::hud::ReportText,
                    // A finger on what comes next goes to it.
                    crate::touch::Tap(crate::touch::Pad::NextMatch),
                    Text::default(),
                    ui::display(24.0),
                    TextColor(ui::TITLE),
                    TextLayout::new_with_justify(Justify::Center),
                    Node {
                        align_self: AlignSelf::Center,
                        margin: UiRect::bottom(Val::Px(10.0)),
                        ..default()
                    },
                ));
                p.spawn(crate::moments::line(width));
                if !tight {
                    p.spawn((Text::new("CARNAGE REPORT"), ui::display(20.0), TextColor(ui::TITLE)));
                }
                p.spawn(Node::default()).with_children(|r| {
                    for (h, w) in cols {
                        r.spawn(cell(h.to_string(), *w, ui::semibold(12.0), ui::DIM));
                    }
                });
                for l in &lines {
                    let c = if l.slot == me {
                        ui::ACCENT
                    } else if teams {
                        crate::look::bodies::team_color(l.slot & 1)
                    } else {
                        ui::TEXT_COLOR
                    };
                    let kda = l.kills as f32 + l.assists as f32 / 3.0 - l.deaths as f32;
                    let acc = if l.shots == 0 {
                        "-".to_string()
                    } else {
                        format!("{}%", l.hits as u32 * 100 / l.shots as u32)
                    };
                    let medal_count: u32 = l.medals.iter().map(|&(_, k)| k as u32).sum();
                    let medals = if l.medals.is_empty() {
                        String::new()
                    } else {
                        format!("{medal_count}: {}", listed(&l.medals, 2))
                    };
                    let val = |head: &str| match head {
                        "PLAYER" => st.name(l.slot),
                        "K" => l.kills.to_string(),
                        "D" => l.deaths.to_string(),
                        "A" => l.assists.to_string(),
                        "B" => l.betrayals.to_string(),
                        "KDA" => format!("{kda:.1}"),
                        "ACC" => acc.clone(),
                        "HEADS" => l.heads.to_string(),
                        "DMG" => l.damage.to_string(),
                        "TAKEN" => l.taken.to_string(),
                        "SPREE" => l.best_spree.to_string(),
                        "MULTI" => l.best_multi.to_string(),
                        "GENS" => l.gens.to_string(),
                        "RING" => format!("{}:{:02}", l.ring_s / 60, l.ring_s % 60),
                        "CARDS" => l.cards.to_string(),
                        _ => medals.clone(),
                    };
                    p.spawn(Node::default()).with_children(|r| {
                        for (h, w) in cols {
                            r.spawn(cell(val(h), *w, ui::semibold(14.0), c));
                        }
                    });
                }
                if let Some(m) = mine.filter(|m| !m.is_empty()) {
                    p.spawn((
                        Node {
                            max_width: Val::Px(width),
                            margin: UiRect::top(Val::Px(6.0)),
                            ..default()
                        },
                        children![(
                            Text::new(format!("Your medals: {m}")),
                            ui::text(14.0),
                            TextColor(ui::TEXT_COLOR)
                        )],
                    ));
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_line_lists_the_rare_medals_first() {
        let mut medals = [0u8; md::COUNT];
        medals[md::HEADSHOT as usize] = 9;
        medals[md::DOUBLE_KILL as usize] = 2;
        medals[md::PERFECT as usize] = 1;
        let m = Msg::Carnage {
            slot: 1,
            kills: 12,
            deaths: 3,
            assists: 4,
            betrayals: 0,
            shots: 200,
            hits: 120,
            heads: 30,
            damage: 2400,
            taken: 900,
            best_spree: 7,
            gens: 2,
            ring_s: 95,
            cards: 11,
            best_multi: 2,
            medals,
        };
        let l = line(&m).unwrap();
        assert_eq!(listed(&l.medals, 2), "Double Kill x2 · Perfect +1");
        assert_eq!(listed(&l.medals, 9), "Double Kill x2 · Perfect · Headshot x9");
    }
}
