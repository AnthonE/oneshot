//! The keys, rebindable, after Gates' `client/src/render/binds.rs` (MIT):
//! two binds per action, a primary and an alternate. Every control is a
//! bind, the mouse's buttons and its wheel too (either way it turns is one
//! bind, WHEEL). Left and right modifiers are one key, so CTRL is either
//! Ctrl.
//!
//! The defaults are Halo 2's on a PC (the Master Chief Collection's: Q
//! melees, F throws, 1 and 2 change the gun and the grenade, E is the
//! action, Tab the board; Shift boosts a craft), and Mouse 2 is the scope or, with a gun in each
//! hand, the left one's trigger, as in Halo 2: ZOOM and FIRE LEFT are the
//! one pair of actions that may share a bind, since only one of them can
//! act at a time.

use bevy::prelude::*;

/// One key, one mouse button, or the wheel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Bind {
    Key(KeyCode),
    Mouse(MouseButton),
    /// The wheel turned, either way: a press for the frame it moves.
    Wheel,
}

/// What a bind is read from this frame.
#[derive(Clone, Copy)]
pub struct Controls<'a> {
    pub keys: &'a ButtonInput<KeyCode>,
    pub mouse: &'a ButtonInput<MouseButton>,
    /// The wheel moved this frame.
    pub wheel: bool,
    /// The touch controls' buttons and the pad's, held and pressed this
    /// frame, by `Action` bit (`touch.rs`): a bind every action has.
    pub touch: (u32, u32),
}

impl<'a> Controls<'a> {
    pub fn new(keys: &'a ButtonInput<KeyCode>, mouse: &'a ButtonInput<MouseButton>, wheel: f32) -> Self {
        Self {
            keys,
            mouse,
            wheel: wheel != 0.0,
            touch: (0, 0),
        }
    }

    /// And what a finger or the pad holds.
    pub fn with_touch(self, t: &crate::touch::Touch) -> Self {
        Self {
            touch: (t.held(), t.just()),
            ..self
        }
    }
}

/// The right-hand twin a left modifier also answers to.
fn twin(k: KeyCode) -> Option<KeyCode> {
    match k {
        KeyCode::ShiftLeft => Some(KeyCode::ShiftRight),
        KeyCode::ControlLeft => Some(KeyCode::ControlRight),
        KeyCode::AltLeft => Some(KeyCode::AltRight),
        _ => None,
    }
}

/// What a capture stores for a pressed key: right modifiers fold into left.
pub fn normalize(k: KeyCode) -> KeyCode {
    match k {
        KeyCode::ShiftRight => KeyCode::ShiftLeft,
        KeyCode::ControlRight => KeyCode::ControlLeft,
        KeyCode::AltRight => KeyCode::AltLeft,
        k => k,
    }
}

/// Keys a player may not bind: Esc (the menu), F9 (the clip, `clip.rs`),
/// and F11 and F12 (fullscreen and the screenshot).
pub const RESERVED: [KeyCode; 4] = [KeyCode::Escape, KeyCode::F9, KeyCode::F11, KeyCode::F12];

/// The wheel's token and label.
const WHEEL: (&str, &str) = ("Wheel", "WHEEL");

/// The mouse buttons a bind may use. The tokens are `Mouse1` to `Mouse5`,
/// as Halo's own menus number them (and `web/voice.js` reads them).
pub const MOUSE: [(MouseButton, &str, &str); 5] = [
    (MouseButton::Left, "Mouse1", "MOUSE 1"),
    (MouseButton::Right, "Mouse2", "MOUSE 2"),
    (MouseButton::Middle, "Mouse3", "MOUSE 3"),
    (MouseButton::Back, "Mouse4", "MOUSE 4"),
    (MouseButton::Forward, "Mouse5", "MOUSE 5"),
];

/// Every key a bind may use: the key, its token in the settings file, and
/// the label the screen and the prompts show. The token is the `KeyCode`
/// variant's own name, so a hand-edited file reads like the code.
pub const KEYS: [(KeyCode, &str, &str); 93] = [
    (KeyCode::KeyA, "KeyA", "A"),
    (KeyCode::KeyB, "KeyB", "B"),
    (KeyCode::KeyC, "KeyC", "C"),
    (KeyCode::KeyD, "KeyD", "D"),
    (KeyCode::KeyE, "KeyE", "E"),
    (KeyCode::KeyF, "KeyF", "F"),
    (KeyCode::KeyG, "KeyG", "G"),
    (KeyCode::KeyH, "KeyH", "H"),
    (KeyCode::KeyI, "KeyI", "I"),
    (KeyCode::KeyJ, "KeyJ", "J"),
    (KeyCode::KeyK, "KeyK", "K"),
    (KeyCode::KeyL, "KeyL", "L"),
    (KeyCode::KeyM, "KeyM", "M"),
    (KeyCode::KeyN, "KeyN", "N"),
    (KeyCode::KeyO, "KeyO", "O"),
    (KeyCode::KeyP, "KeyP", "P"),
    (KeyCode::KeyQ, "KeyQ", "Q"),
    (KeyCode::KeyR, "KeyR", "R"),
    (KeyCode::KeyS, "KeyS", "S"),
    (KeyCode::KeyT, "KeyT", "T"),
    (KeyCode::KeyU, "KeyU", "U"),
    (KeyCode::KeyV, "KeyV", "V"),
    (KeyCode::KeyW, "KeyW", "W"),
    (KeyCode::KeyX, "KeyX", "X"),
    (KeyCode::KeyY, "KeyY", "Y"),
    (KeyCode::KeyZ, "KeyZ", "Z"),
    (KeyCode::Digit0, "Digit0", "0"),
    (KeyCode::Digit1, "Digit1", "1"),
    (KeyCode::Digit2, "Digit2", "2"),
    (KeyCode::Digit3, "Digit3", "3"),
    (KeyCode::Digit4, "Digit4", "4"),
    (KeyCode::Digit5, "Digit5", "5"),
    (KeyCode::Digit6, "Digit6", "6"),
    (KeyCode::Digit7, "Digit7", "7"),
    (KeyCode::Digit8, "Digit8", "8"),
    (KeyCode::Digit9, "Digit9", "9"),
    (KeyCode::F1, "F1", "F1"),
    (KeyCode::F2, "F2", "F2"),
    (KeyCode::F3, "F3", "F3"),
    (KeyCode::F4, "F4", "F4"),
    (KeyCode::F5, "F5", "F5"),
    (KeyCode::F6, "F6", "F6"),
    (KeyCode::F7, "F7", "F7"),
    (KeyCode::F8, "F8", "F8"),
    (KeyCode::F9, "F9", "F9"),
    (KeyCode::F10, "F10", "F10"),
    (KeyCode::F11, "F11", "F11"),
    (KeyCode::F12, "F12", "F12"),
    (KeyCode::Space, "Space", "SPACE"),
    (KeyCode::Tab, "Tab", "TAB"),
    (KeyCode::Enter, "Enter", "ENTER"),
    (KeyCode::Backspace, "Backspace", "BACKSPACE"),
    (KeyCode::ShiftLeft, "ShiftLeft", "SHIFT"),
    (KeyCode::ControlLeft, "ControlLeft", "CTRL"),
    (KeyCode::AltLeft, "AltLeft", "ALT"),
    (KeyCode::CapsLock, "CapsLock", "CAPS LOCK"),
    (KeyCode::Backquote, "Backquote", "`"),
    (KeyCode::Minus, "Minus", "-"),
    (KeyCode::Equal, "Equal", "="),
    (KeyCode::BracketLeft, "BracketLeft", "L BRACKET"),
    (KeyCode::BracketRight, "BracketRight", "R BRACKET"),
    (KeyCode::Backslash, "Backslash", "\\"),
    (KeyCode::Semicolon, "Semicolon", ";"),
    (KeyCode::Quote, "Quote", "'"),
    (KeyCode::Comma, "Comma", ","),
    (KeyCode::Period, "Period", "."),
    (KeyCode::Slash, "Slash", "/"),
    (KeyCode::ArrowUp, "ArrowUp", "UP"),
    (KeyCode::ArrowDown, "ArrowDown", "DOWN"),
    (KeyCode::ArrowLeft, "ArrowLeft", "LEFT"),
    (KeyCode::ArrowRight, "ArrowRight", "RIGHT"),
    (KeyCode::Insert, "Insert", "INSERT"),
    (KeyCode::Delete, "Delete", "DELETE"),
    (KeyCode::Home, "Home", "HOME"),
    (KeyCode::End, "End", "END"),
    (KeyCode::PageUp, "PageUp", "PAGE UP"),
    (KeyCode::PageDown, "PageDown", "PAGE DOWN"),
    (KeyCode::Numpad0, "Numpad0", "NUM 0"),
    (KeyCode::Numpad1, "Numpad1", "NUM 1"),
    (KeyCode::Numpad2, "Numpad2", "NUM 2"),
    (KeyCode::Numpad3, "Numpad3", "NUM 3"),
    (KeyCode::Numpad4, "Numpad4", "NUM 4"),
    (KeyCode::Numpad5, "Numpad5", "NUM 5"),
    (KeyCode::Numpad6, "Numpad6", "NUM 6"),
    (KeyCode::Numpad7, "Numpad7", "NUM 7"),
    (KeyCode::Numpad8, "Numpad8", "NUM 8"),
    (KeyCode::Numpad9, "Numpad9", "NUM 9"),
    (KeyCode::NumpadAdd, "NumpadAdd", "NUM +"),
    (KeyCode::NumpadSubtract, "NumpadSubtract", "NUM -"),
    (KeyCode::NumpadMultiply, "NumpadMultiply", "NUM *"),
    (KeyCode::NumpadDivide, "NumpadDivide", "NUM /"),
    (KeyCode::NumpadDecimal, "NumpadDecimal", "NUM ."),
    (KeyCode::NumpadEnter, "NumpadEnter", "NUM ENTER"),
];

impl Bind {
    /// Held this frame. The wheel is held for the frame it moves.
    pub fn pressed(self, c: &Controls) -> bool {
        match self {
            Bind::Key(k) => c.keys.pressed(k) || twin(k).is_some_and(|t| c.keys.pressed(t)),
            Bind::Mouse(b) => c.mouse.pressed(b),
            Bind::Wheel => c.wheel,
        }
    }

    pub fn just_pressed(self, c: &Controls) -> bool {
        match self {
            Bind::Key(k) => c.keys.just_pressed(k) || twin(k).is_some_and(|t| c.keys.just_pressed(t)),
            Bind::Mouse(b) => c.mouse.just_pressed(b),
            Bind::Wheel => c.wheel,
        }
    }

    /// The settings file's word for this bind, if it is one a bind may use.
    pub fn token(self) -> Option<&'static str> {
        match self {
            Bind::Key(k) => KEYS.iter().find(|e| e.0 == k).map(|e| e.1),
            Bind::Mouse(b) => MOUSE.iter().find(|e| e.0 == b).map(|e| e.1),
            Bind::Wheel => Some(WHEEL.0),
        }
    }

    pub fn from_token(t: &str) -> Option<Bind> {
        if t == WHEEL.0 {
            return Some(Bind::Wheel);
        }
        KEYS.iter()
            .find(|e| e.1 == t)
            .map(|e| Bind::Key(e.0))
            .or_else(|| MOUSE.iter().find(|e| e.1 == t).map(|e| Bind::Mouse(e.0)))
    }

    /// What the screen and the prompts call it.
    pub fn label(self) -> &'static str {
        match self {
            Bind::Key(k) => KEYS.iter().find(|e| e.0 == k).map_or("?", |e| e.2),
            Bind::Mouse(b) => MOUSE.iter().find(|e| e.0 == b).map_or("?", |e| e.2),
            Bind::Wheel => WHEEL.1,
        }
    }

    /// May a player bind this at all?
    pub fn bindable(self) -> bool {
        match self {
            Bind::Key(k) => !RESERVED.contains(&k) && self.token().is_some(),
            Bind::Mouse(_) | Bind::Wheel => self.token().is_some(),
        }
    }
}

/// What a key does, in the order the settings list them. Each variant's
/// index is its row in [`SPECS`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Action {
    Fire,
    /// The scope: a press steps it, a hold lets it go on release.
    Zoom,
    /// The left gun's trigger, with one in each hand.
    FireLeft,
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Crouch,
    /// A one-seater's boost, at its controls (`Fighter::step_local` reads
    /// it as CROUCH there); nothing on foot.
    Boost,
    Melee,
    Grenade,
    GrenSwitch,
    Reload,
    Swap,
    Use,
    /// Siege's cards (`sim::card`): play the first hand's, the second's;
    /// take an offer's first card, its second.
    CardA,
    CardB,
    PickA,
    PickB,
    NetGraph,
    Scores,
    /// The party's push-to-talk: the page reads it (`party.rs`,
    /// `web/voice.js`), the game sends nothing for it.
    Talk,
    /// A decided match's report (`moments.rs`): our kill's link copied, and
    /// the kill watched, which only a page can. Nothing is sent for either.
    CopyLink,
    WatchKill,
}

pub const COUNT: usize = 25;

pub struct Spec {
    pub action: Action,
    /// Its word in the settings file.
    pub token: &'static str,
    /// What the settings screen calls it.
    pub name: &'static str,
    pub default: [Option<Bind>; 2],
}

const fn k(k: KeyCode) -> Option<Bind> {
    Some(Bind::Key(k))
}

const fn m(b: MouseButton) -> Option<Bind> {
    Some(Bind::Mouse(b))
}

/// Crouch: Ctrl, Halo 2's; on the page C alone. There Ctrl with W, a
/// crouched walk ahead, closes the tab, and no page can stop it.
const fn crouch(web: bool) -> [Option<Bind>; 2] {
    if web {
        [k(KeyCode::KeyC), None]
    } else {
        [k(KeyCode::ControlLeft), k(KeyCode::KeyC)]
    }
}

/// Every action, its file word, its name and its defaults: Halo 2's on a
/// PC (the module header), the arrows and a few old keys as alternates.
pub static SPECS: [Spec; COUNT] = [
    Spec {
        action: Action::Fire,
        token: "fire",
        name: "Fire",
        default: [m(MouseButton::Left), None],
    },
    Spec {
        action: Action::Zoom,
        token: "zoom",
        name: "Zoom (tap steps, hold lets go)",
        default: [m(MouseButton::Right), k(KeyCode::KeyZ)],
    },
    Spec {
        action: Action::FireLeft,
        token: "fire_left",
        name: "Fire left gun (two guns)",
        default: [m(MouseButton::Right), None],
    },
    Spec {
        action: Action::Forward,
        token: "forward",
        name: "Forward",
        default: [k(KeyCode::KeyW), k(KeyCode::ArrowUp)],
    },
    Spec {
        action: Action::Back,
        token: "back",
        name: "Back",
        default: [k(KeyCode::KeyS), k(KeyCode::ArrowDown)],
    },
    Spec {
        action: Action::Left,
        token: "left",
        name: "Left",
        default: [k(KeyCode::KeyA), k(KeyCode::ArrowLeft)],
    },
    Spec {
        action: Action::Right,
        token: "right",
        name: "Right",
        default: [k(KeyCode::KeyD), k(KeyCode::ArrowRight)],
    },
    Spec {
        action: Action::Jump,
        token: "jump",
        name: "Jump",
        default: [k(KeyCode::Space), None],
    },
    Spec {
        action: Action::Crouch,
        token: "crouch",
        name: "Crouch",
        default: crouch(cfg!(target_arch = "wasm32")),
    },
    Spec {
        action: Action::Boost,
        token: "boost",
        name: "Boost (skimmer, flier)",
        default: [k(KeyCode::ShiftLeft), None],
    },
    Spec {
        action: Action::Melee,
        token: "melee",
        name: "Melee",
        default: [k(KeyCode::KeyQ), k(KeyCode::KeyV)],
    },
    Spec {
        action: Action::Grenade,
        token: "grenade",
        name: "Throw grenade",
        default: [k(KeyCode::KeyF), k(KeyCode::KeyG)],
    },
    Spec {
        action: Action::GrenSwitch,
        token: "grenade_switch",
        name: "Switch grenades",
        default: [k(KeyCode::Digit2), k(KeyCode::KeyT)],
    },
    Spec {
        action: Action::Reload,
        token: "reload",
        name: "Reload",
        default: [k(KeyCode::KeyR), None],
    },
    Spec {
        action: Action::Swap,
        token: "swap",
        name: "Change weapon, drop flag",
        default: [k(KeyCode::Digit1), Some(Bind::Wheel)],
    },
    Spec {
        action: Action::Use,
        token: "use",
        name: "Action: pick up, take flag, get in",
        default: [k(KeyCode::KeyE), None],
    },
    Spec {
        action: Action::CardA,
        token: "card_a",
        name: "Play first card (Siege)",
        default: [k(KeyCode::KeyX), m(MouseButton::Back)],
    },
    Spec {
        action: Action::CardB,
        token: "card_b",
        name: "Play second card (Siege)",
        default: [k(KeyCode::Digit3), m(MouseButton::Forward)],
    },
    Spec {
        action: Action::PickA,
        token: "pick_a",
        name: "Take the left card (Siege)",
        default: [k(KeyCode::Digit4), None],
    },
    Spec {
        action: Action::PickB,
        token: "pick_b",
        name: "Take the right card (Siege)",
        default: [k(KeyCode::Digit5), None],
    },
    Spec {
        action: Action::NetGraph,
        token: "net_graph",
        name: "Net graph",
        default: [k(KeyCode::KeyN), None],
    },
    Spec {
        action: Action::Scores,
        token: "scoreboard",
        name: "Scoreboard (hold)",
        default: [k(KeyCode::Tab), None],
    },
    Spec {
        action: Action::Talk,
        token: "talk",
        name: "Talk to your party (hold)",
        default: [k(KeyCode::KeyB), None],
    },
    Spec {
        action: Action::CopyLink,
        token: "copy_link",
        name: "Copy your kill's link (match report)",
        default: [k(KeyCode::KeyL), None],
    },
    Spec {
        action: Action::WatchKill,
        token: "watch_kill",
        name: "Watch your kill (match report)",
        default: [k(KeyCode::KeyK), None],
    },
];

impl Action {
    pub fn spec(self) -> &'static Spec {
        &SPECS[self as usize]
    }

    pub fn from_token(t: &str) -> Option<Action> {
        SPECS.iter().find(|s| s.token == t).map(|s| s.action)
    }

    /// May `self` and `other` hold the same bind? Only the scope and the
    /// left gun's trigger: with a gun in each hand there is no scope, and
    /// with one gun no left trigger, so a shared button does one thing.
    pub fn shares_with(self, other: Action) -> bool {
        matches!(
            (self, other),
            (Action::Zoom, Action::FireLeft) | (Action::FireLeft, Action::Zoom)
        )
    }
}

/// The player's binds: two slots per action, primary and alternate.
#[derive(Resource, Clone, PartialEq, Debug)]
pub struct Binds {
    slots: [[Option<Bind>; 2]; COUNT],
}

impl Default for Binds {
    fn default() -> Self {
        let mut slots = [[None; 2]; COUNT];
        for (i, s) in SPECS.iter().enumerate() {
            slots[i] = s.default;
        }
        Self { slots }
    }
}

impl Binds {
    pub fn slots(&self, a: Action) -> [Option<Bind>; 2] {
        self.slots[a as usize]
    }

    fn each(&self, a: Action) -> impl Iterator<Item = Bind> {
        self.slots[a as usize].into_iter().flatten()
    }

    pub fn pressed(&self, a: Action, c: &Controls) -> bool {
        c.touch.0 & 1 << a as u32 != 0 || self.each(a).any(|b| b.pressed(c))
    }

    pub fn just_pressed(&self, a: Action, c: &Controls) -> bool {
        c.touch.1 & 1 << a as u32 != 0 || self.each(a).any(|b| b.just_pressed(c))
    }

    /// Put `bind` in `a`'s `slot`. A bind does one thing: if another action
    /// (or `a`'s other slot) had it, it is taken from there, and the action
    /// that lost it is returned so the screen can say so. The scope and the
    /// left trigger may share one ([`Action::shares_with`]).
    pub fn set(&mut self, a: Action, slot: usize, bind: Option<Bind>) -> Option<Action> {
        let mut lost = None;
        if let Some(b) = bind {
            for (i, slots) in self.slots.iter_mut().enumerate() {
                if a.shares_with(SPECS[i].action) {
                    continue;
                }
                for (j, s) in slots.iter_mut().enumerate() {
                    if *s == Some(b) && !(i == a as usize && j == slot) {
                        *s = None;
                        if i != a as usize {
                            lost = Some(SPECS[i].action);
                        }
                    }
                }
            }
        }
        self.slots[a as usize][slot] = bind;
        lost
    }

    /// `a`'s binds by their settings-file words (`KeyB Mouse4`), which are
    /// a browser's `KeyboardEvent.code`s: what the page's voice listens
    /// for.
    pub fn tokens(&self, a: Action) -> String {
        let words: Vec<&str> = self.each(a).filter_map(Bind::token).collect();
        words.join(" ")
    }

    /// What a prompt calls `a`'s key: its primary, else its alternate.
    pub fn key(&self, a: Action) -> &'static str {
        self.each(a).next().map_or("UNBOUND", Bind::label)
    }

    /// The settings file's `bind.*` lines: only actions that differ from
    /// their defaults, as (action, "primary alt"), `none` for an empty slot.
    pub fn to_lines(&self) -> Vec<(String, String)> {
        SPECS
            .iter()
            .filter(|s| self.slots(s.action) != s.default)
            .map(|s| {
                let words: Vec<&str> = self
                    .slots(s.action)
                    .iter()
                    .map(|b| b.and_then(Bind::token).unwrap_or("none"))
                    .collect();
                (s.token.to_string(), words.join(" "))
            })
            .collect()
    }

    /// Binds from the file's lines over the defaults. An unknown or
    /// reserved key keeps that action's default; lines for actions this
    /// build doesn't know come back as they were, so a save keeps them.
    pub fn from_lines(lines: &[(String, String)]) -> (Self, Vec<(String, String)>) {
        let mut binds = Self::default();
        let mut other = Vec::new();
        for (action, value) in lines {
            let Some(a) = Action::from_token(action) else {
                other.push((action.clone(), value.clone()));
                continue;
            };
            let mut slots = [None; 2];
            let mut ok = true;
            for (i, word) in value.split_whitespace().take(2).enumerate() {
                if word == "none" {
                    continue;
                }
                match Bind::from_token(word).filter(|b| b.bindable()) {
                    Some(b) => slots[i] = Some(b),
                    None => ok = false,
                }
            }
            if !ok {
                // A key this build doesn't know (a newer one's): the default
                // here, and the line kept as it came until it's rebound.
                other.push((action.clone(), value.clone()));
            } else {
                // Through `set`, so a file naming one key twice can't make
                // it do two things.
                for (i, b) in slots.into_iter().enumerate() {
                    binds.set(a, i, b);
                }
            }
        }
        (binds, other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spec_is_in_its_row() {
        for (i, s) in SPECS.iter().enumerate() {
            assert_eq!(s.action as usize, i, "{}", s.token);
        }
    }

    #[test]
    fn no_key_does_two_things_by_default() {
        let mut seen: Vec<(Bind, Action)> = Vec::new();
        for s in &SPECS {
            for b in s.default.into_iter().flatten() {
                assert!(b.bindable(), "{} {:?}", s.token, b);
                let clash = seen.iter().any(|(o, a)| *o == b && !s.action.shares_with(*a));
                assert!(!clash, "{:?} twice", b);
                seen.push((b, s.action));
            }
        }
    }

    /// Halo 2's PC layout (the Master Chief Collection's keyboard defaults).
    #[test]
    fn the_defaults_are_halo_2s() {
        let b = Binds::default();
        let first = |a: Action| b.slots(a)[0];
        assert_eq!(first(Action::Fire), Some(Bind::Mouse(MouseButton::Left)));
        assert_eq!(first(Action::Zoom), Some(Bind::Mouse(MouseButton::Right)));
        assert_eq!(first(Action::FireLeft), Some(Bind::Mouse(MouseButton::Right)));
        assert_eq!(b.key(Action::Melee), "Q");
        assert_eq!(b.key(Action::Grenade), "F");
        assert_eq!(b.key(Action::GrenSwitch), "2");
        assert_eq!(b.key(Action::Reload), "R");
        assert_eq!(b.key(Action::Use), "E");
        assert_eq!(b.key(Action::Swap), "1");
        assert_eq!(b.key(Action::Crouch), "CTRL");
        assert_eq!(crouch(true), [k(KeyCode::KeyC), None], "never Ctrl in a browser");
        assert_eq!(b.key(Action::Boost), "SHIFT");
        assert_eq!(b.key(Action::Jump), "SPACE");
        assert_eq!(b.key(Action::Scores), "TAB");
    }

    /// The scope and the left trigger share Mouse 2; anything else that
    /// takes it takes it from both.
    #[test]
    fn the_scope_and_the_left_trigger_share_a_button() {
        let mut b = Binds::default();
        let m2 = Some(Bind::Mouse(MouseButton::Right));
        assert_eq!(b.set(Action::Zoom, 0, m2), None);
        assert_eq!(b.slots(Action::FireLeft)[0], m2, "kept");
        b.set(Action::Grenade, 0, m2);
        assert_eq!(b.slots(Action::Zoom)[0], None);
        assert_eq!(b.slots(Action::FireLeft)[0], None);
    }

    #[test]
    fn the_mouse_and_the_wheel_bind_and_round_trip() {
        for (button, token, _) in MOUSE {
            assert_eq!(Bind::from_token(token), Some(Bind::Mouse(button)));
            assert!(Bind::Mouse(button).bindable());
        }
        assert_eq!(Bind::from_token("Wheel"), Some(Bind::Wheel));
        let mut b = Binds::default();
        b.set(Action::GrenSwitch, 1, Some(Bind::Wheel));
        assert_eq!(b.slots(Action::Swap)[1], None, "the wheel moved");
        let (back, other) = Binds::from_lines(&b.to_lines());
        assert_eq!(back, b);
        assert!(other.is_empty());
    }

    #[test]
    fn every_token_round_trips() {
        for (key, token, _) in KEYS {
            assert_eq!(Bind::from_token(token), Some(Bind::Key(key)));
            assert_eq!(Bind::Key(key).token(), Some(token));
        }
    }

    #[test]
    fn a_rebind_takes_the_key_from_where_it_was() {
        let mut b = Binds::default();
        let lost = b.set(Action::Reload, 0, Some(Bind::Key(KeyCode::KeyE)));
        assert_eq!(lost, Some(Action::Use));
        assert_eq!(b.slots(Action::Use)[0], None);
        assert_eq!(b.key(Action::Reload), "E");
    }

    #[test]
    fn the_file_lines_round_trip_and_defaults_write_nothing() {
        assert!(Binds::default().to_lines().is_empty());
        let mut b = Binds::default();
        b.set(Action::Jump, 1, Some(Bind::Mouse(MouseButton::Back)));
        b.set(Action::Melee, 1, None);
        let lines = b.to_lines();
        let (back, other) = Binds::from_lines(&lines);
        assert_eq!(back, b);
        assert!(other.is_empty());
    }

    #[test]
    fn a_bad_or_reserved_key_keeps_the_default_and_an_unknown_action_is_kept() {
        let lines = vec![
            ("jump".to_string(), "Escape none".to_string()),
            ("reload".to_string(), "NotAKey".to_string()),
            ("dance".to_string(), "KeyB".to_string()),
        ];
        let (b, other) = Binds::from_lines(&lines);
        assert_eq!(b.slots(Action::Jump), Action::Jump.spec().default);
        assert_eq!(b.slots(Action::Reload), Action::Reload.spec().default);
        let kept: Vec<&str> = other.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(kept, ["jump", "reload", "dance"], "kept to be written back");
    }
}
