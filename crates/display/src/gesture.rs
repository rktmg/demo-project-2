// SPDX-License-Identifier: GPL-3.0-only
//! Finger gestures to pointer, wheel and touch events.
//!
//! The behaviour follows Termux:X11's input classes (GPL-3.0; its tap and swipe detectors
//! derive from Chromium's, BSD-licensed), restated as one state machine without timers: the
//! owner asks for [`Gestures::deadline`] and calls [`Gestures::tick`].
use crate::{pt, Point, Viewport};
pub use droiddesk_config::InputMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left = 1,
    Middle = 2,
    Right = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Begin,
    Update,
    End,
}

/// What the X server should be told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Move {
        x: f32,
        y: f32,
        relative: bool,
    },
    /// `relative` buttons click at the current cursor position.
    Button {
        button: Button,
        down: bool,
        relative: bool,
    },
    Wheel {
        dx: f32,
        dy: f32,
    },
    Touch {
        phase: TouchPhase,
        id: i32,
        x: i32,
        y: i32,
    },
    /// Three-finger tap.
    ToggleKeyboard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    PointerDown,
    Move,
    PointerUp,
    Up,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finger {
    pub id: i32,
    pub at: Point,
}

/// One touch event, coordinates in surface pixels.
#[derive(Clone, Debug)]
pub struct TouchEvent<'a> {
    pub phase: Phase,
    /// Index into `fingers` of the finger that changed.
    pub index: usize,
    pub fingers: &'a [Finger],
    pub time_ms: u64,
}

/// Device-dependent thresholds.
#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub touch_slop: f32,
    pub long_press_ms: u64,
}

impl Tuning {
    pub fn for_density(density: f32) -> Self {
        Self {
            touch_slop: 8.0 * density,
            long_press_ms: 400,
        }
    }
}

pub struct Gestures {
    mode: InputMode,
    tuning: Tuning,
    viewport: Viewport,
    desktop: (u32, u32),
    cursor: Point,
    held: Option<Button>,

    // Tap detection
    initial: Vec<Finger>,
    first: Point,
    max_fingers: usize,
    tap_cancelled: bool,
    long_press_at: Option<u64>,

    // Scroll detection
    focus: Point,
    scrolling: bool,
    suppress_cursor: bool,
    pair: Option<[Point; 2]>,
    swiping: bool,
}

impl Gestures {
    pub fn new(mode: InputMode, tuning: Tuning) -> Self {
        Self {
            mode,
            tuning,
            viewport: Viewport::default(),
            desktop: (0, 0),
            cursor: Point::default(),
            held: None,
            initial: vec![],
            first: Point::default(),
            max_fingers: 0,
            tap_cancelled: false,
            long_press_at: None,
            focus: Point::default(),
            scrolling: false,
            suppress_cursor: false,
            pair: None,
            swiping: false,
        }
    }

    pub fn set_viewport(&mut self, viewport: Viewport, desktop: (u32, u32)) {
        self.viewport = viewport;
        self.desktop = desktop;
    }

    pub fn mode(&self) -> InputMode {
        self.mode
    }

    /// Switches modes, letting go of anything still pressed.
    pub fn set_mode(&mut self, mode: InputMode) -> Vec<Action> {
        let out = self.release();
        self.mode = mode;
        self.long_press_at = None;
        self.tap_cancelled = true;
        out
    }

    /// When [`tick`](Self::tick) must be called next.
    pub fn deadline(&self) -> Option<u64> {
        self.long_press_at
    }

    fn release(&mut self) -> Vec<Action> {
        let relative = self.mode == InputMode::Trackpad;
        self.held
            .take()
            .map(|button| Action::Button {
                button,
                down: false,
                relative,
            })
            .into_iter()
            .collect()
    }

    fn button(fingers: usize) -> Option<Button> {
        match fingers {
            1 => Some(Button::Left),
            2 => Some(Button::Right),
            3 => Some(Button::Middle),
            _ => None,
        }
    }

    fn inside(&self, p: Point) -> bool {
        const E: f32 = 0.001;
        p.x >= -E
            && p.y >= -E
            && p.x <= self.desktop.0 as f32 + E
            && p.y <= self.desktop.1 as f32 + E
    }

    /// Moves the cursor to a surface position in the modes where the finger points at things.
    fn point_at(&mut self, surface: Point, out: &mut Vec<Action>) {
        if self.mode != InputMode::Touchscreen {
            return;
        }
        let p = self.viewport.to_desktop(surface);
        if p != self.cursor {
            self.cursor = p;
            out.push(Action::Move {
                x: p.x.trunc(),
                y: p.y.trunc(),
                relative: false,
            });
        }
    }

    pub fn touch(&mut self, e: &TouchEvent) -> Vec<Action> {
        let mut out = vec![];
        if self.mode == InputMode::Direct {
            self.forward(e, &mut out);
        } else if matches!(e.phase, Phase::Up | Phase::Cancel) {
            out = self.release();
        }
        self.scroll(e, &mut out);
        self.tap(e, &mut out);
        self.track_pair(e);
        out
    }

    /// Fires a long press whose time has come.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Action> {
        let mut out = vec![];
        if self.long_press_at.is_none_or(|t| now_ms < t) {
            return out;
        }
        self.long_press_at = None;
        self.tap_cancelled = true;
        let Some(button) = Self::button(self.max_fingers) else {
            return out;
        };
        match self.mode {
            InputMode::Direct => return out,
            InputMode::Touchscreen => {
                if !self.inside(self.viewport.to_desktop(self.first)) {
                    return out;
                }
                self.point_at(self.first, &mut out);
            }
            InputMode::Trackpad => {}
        }
        self.held = Some(button);
        out.push(Action::Button {
            button,
            down: true,
            relative: self.mode == InputMode::Trackpad,
        });
        out
    }

    fn tap(&mut self, e: &TouchEvent, out: &mut Vec<Action>) {
        match e.phase {
            Phase::Down | Phase::PointerDown => {
                let Some(finger) = e.fingers.get(e.index).copied() else {
                    return;
                };
                if e.phase == Phase::Down {
                    self.initial.clear();
                    self.first = finger.at;
                    self.max_fingers = 0;
                    self.tap_cancelled = false;
                    self.long_press_at = Some(e.time_ms + self.tuning.long_press_ms);
                }
                self.initial.push(finger);
                self.max_fingers = self.max_fingers.max(e.fingers.len());
            }
            Phase::Move => {
                let slop = self.tuning.touch_slop;
                let moved = e.fingers.iter().any(|f| {
                    self.initial
                        .iter()
                        .any(|i| i.id == f.id && dist2(i.at, f.at) > slop * slop)
                });
                if moved {
                    self.tap_cancelled = true;
                    self.long_press_at = None;
                }
            }
            Phase::PointerUp => {
                self.long_press_at = None;
                if let Some(finger) = e.fingers.get(e.index) {
                    self.initial.retain(|i| i.id != finger.id);
                }
            }
            Phase::Up => {
                self.long_press_at = None;
                if !self.tap_cancelled {
                    self.on_tap(out);
                }
                self.tap_cancelled = true;
            }
            Phase::Cancel => {
                self.long_press_at = None;
                self.tap_cancelled = true;
            }
        }
    }

    fn on_tap(&mut self, out: &mut Vec<Action>) {
        if self.max_fingers == 3 {
            out.push(Action::ToggleKeyboard);
            return;
        }
        let Some(button) = Self::button(self.max_fingers) else {
            return;
        };
        let relative = match self.mode {
            InputMode::Direct => return,
            InputMode::Touchscreen => {
                if !self.inside(self.viewport.to_desktop(self.first)) {
                    return;
                }
                self.point_at(self.first, out);
                false
            }
            InputMode::Trackpad => true,
        };
        out.push(Action::Button {
            button,
            down: true,
            relative,
        });
        out.push(Action::Button {
            button,
            down: false,
            relative,
        });
    }

    fn scroll(&mut self, e: &TouchEvent, out: &mut Vec<Action>) {
        // On pointer-up the leaving finger is still listed; it must not shift the focus.
        let skip = (e.phase == Phase::PointerUp).then_some(e.index);
        let focus = centroid(
            e.fingers
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != skip)
                .map(|(_, f)| f.at),
        );
        if e.phase == Phase::Down {
            self.suppress_cursor = false;
            self.scrolling = false;
        }
        if e.phase != Phase::Move {
            self.focus = focus;
            return;
        }
        let (dx, dy) = (self.focus.x - focus.x, self.focus.y - focus.y);
        if !self.scrolling {
            // `held` means a long press already started a drag; follow it from the first pixel.
            if dx * dx + dy * dy <= self.tuning.touch_slop.powi(2) && self.held.is_none() {
                return;
            }
            self.scrolling = true;
        } else if dx.abs() < 1.0 && dy.abs() < 1.0 {
            return;
        }
        self.focus = focus;
        match e.fingers.len() {
            2 if self.swiping => {
                self.point_at(self.first, out);
                if self.mode != InputMode::Direct {
                    out.push(Action::Wheel { dx, dy });
                }
                self.suppress_cursor = true;
            }
            1 if !self.suppress_cursor => match self.mode {
                InputMode::Trackpad => {
                    let s = self.viewport.scale();
                    out.push(Action::Move {
                        x: -dx * s.x,
                        y: -dy * s.y,
                        relative: true,
                    });
                }
                InputMode::Touchscreen if self.held.is_some() => self.point_at(focus, out),
                _ => {}
            },
            _ => {}
        }
    }

    /// Two fingers moving the same way are a swipe; anything else might be a pinch.
    fn track_pair(&mut self, e: &TouchEvent) {
        let [a, b] = e.fingers else {
            self.pair = None;
            self.swiping = false;
            return;
        };
        match (e.phase, self.pair) {
            (Phase::PointerDown, _) => {
                self.pair = Some([a.at, b.at]);
                self.swiping = false;
            }
            (Phase::Move, Some([a0, b0])) if !self.swiping => {
                let slop = self.tuning.touch_slop.powi(2);
                if dist2(a0, a.at) > slop && dist2(b0, b.at) > slop {
                    let dot = (a.at.x - a0.x) * (b.at.x - b0.x) + (a.at.y - a0.y) * (b.at.y - b0.y);
                    self.swiping = dot > 0.0;
                }
            }
            (Phase::Move, None) => self.pair = Some([a.at, b.at]),
            (Phase::Move, _) => {}
            _ => {
                self.pair = None;
                self.swiping = false;
            }
        }
    }

    fn forward(&self, e: &TouchEvent, out: &mut Vec<Action>) {
        let mut send = |phase, f: &Finger| {
            let p = self.viewport.to_desktop(f.at);
            let (x, y) = (
                p.x.clamp(0.0, self.desktop.0 as f32) as i32,
                p.y.clamp(0.0, self.desktop.1 as f32) as i32,
            );
            out.push(Action::Touch {
                phase,
                id: f.id,
                x,
                y,
            });
        };
        match e.phase {
            Phase::Move => e.fingers.iter().for_each(|f| send(TouchPhase::Update, f)),
            Phase::Cancel => e.fingers.iter().for_each(|f| send(TouchPhase::End, f)),
            Phase::Down | Phase::PointerDown => e
                .fingers
                .get(e.index)
                .into_iter()
                .for_each(|f| send(TouchPhase::Begin, f)),
            Phase::Up | Phase::PointerUp => {
                if let Some(f) = e.fingers.get(e.index) {
                    send(TouchPhase::Update, f);
                    send(TouchPhase::End, f);
                }
            }
        }
    }

    // ── Hardware mouse and stylus ──

    pub fn mouse_move(&mut self, surface: Point) -> Vec<Action> {
        let p = self.viewport.to_desktop(surface);
        if p == self.cursor {
            return vec![];
        }
        self.cursor = p;
        vec![Action::Move {
            x: p.x,
            y: p.y,
            relative: false,
        }]
    }
}

/// Button edges between two Android `buttonState` masks.
pub fn mouse_buttons(before: i32, now: i32) -> Vec<Action> {
    [(1, Button::Left), (4, Button::Middle), (2, Button::Right)]
        .into_iter()
        .filter(|(mask, _)| (before ^ now) & mask != 0)
        .map(|(mask, button)| Action::Button {
            button,
            down: now & mask != 0,
            relative: true,
        })
        .collect()
}

/// Wheel event for Android's `AXIS_HSCROLL`/`AXIS_VSCROLL`.
pub fn mouse_wheel(h: f32, v: f32) -> Action {
    Action::Wheel {
        dx: -100.0 * h,
        dy: -100.0 * v,
    }
}

/// Tilt in X11 units from Android's orientation and tilt angles (radians).
pub fn stylus_tilt(orientation: f32, tilt: f32) -> (i32, i32) {
    let t = |v: f32| (v.asin() * 63.5 - 0.5).round() as i32;
    (
        t(-orientation.sin() * tilt.sin()),
        t(orientation.cos() * tilt.sin()),
    )
}

/// Stylus buttons: tip, secondary (bit 1), primary (bit 2).
pub fn stylus_buttons(pressure: f32, button_state: i32) -> i32 {
    i32::from(pressure > 0.0)
        | if button_state & 0x40 != 0 { 2 } else { 0 }
        | if button_state & 0x20 != 0 { 4 } else { 0 }
}

fn dist2(a: Point, b: Point) -> f32 {
    (a.x - b.x).powi(2) + (a.y - b.y).powi(2)
}

fn centroid(points: impl Iterator<Item = Point>) -> Point {
    let (mut sum, mut n) = (Point::default(), 0.0);
    for p in points {
        sum = pt(sum.x + p.x, sum.y + p.y);
        n += 1.0;
    }
    if n == 0.0 {
        sum
    } else {
        pt(sum.x / n, sum.y / n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_size;

    struct Rig {
        g: Gestures,
        fingers: Vec<Finger>,
        now: u64,
    }

    impl Rig {
        fn new(mode: InputMode) -> Self {
            let surface = (900, 1800);
            let desktop = desktop_size(900, 1800, 150);
            let mut g = Gestures::new(
                mode,
                Tuning {
                    touch_slop: 10.0,
                    long_press_ms: 400,
                },
            );
            g.set_viewport(Viewport::full(surface, desktop), desktop);
            Rig {
                g,
                fingers: vec![],
                now: 1000,
            }
        }
        fn send(&mut self, phase: Phase, index: usize) -> Vec<Action> {
            self.now += 10;
            self.g.touch(&TouchEvent {
                phase,
                index,
                fingers: &self.fingers,
                time_ms: self.now,
            })
        }
        fn down(&mut self, x: f32, y: f32) -> Vec<Action> {
            let phase = if self.fingers.is_empty() {
                Phase::Down
            } else {
                Phase::PointerDown
            };
            self.fingers.push(Finger {
                id: self.fingers.len() as i32,
                at: pt(x, y),
            });
            self.send(phase, self.fingers.len() - 1)
        }
        fn shift(&mut self, dx: f32, dy: f32) -> Vec<Action> {
            self.fingers
                .iter_mut()
                .for_each(|f| f.at = pt(f.at.x + dx, f.at.y + dy));
            self.send(Phase::Move, 0)
        }
        fn up(&mut self) -> Vec<Action> {
            let index = self.fingers.len() - 1;
            let phase = if index == 0 {
                Phase::Up
            } else {
                Phase::PointerUp
            };
            let out = self.send(phase, index);
            self.fingers.pop();
            out
        }
        fn wait(&mut self, ms: u64) -> Vec<Action> {
            self.now += ms;
            self.g.tick(self.now)
        }
    }

    fn click(button: Button, relative: bool) -> Vec<Action> {
        vec![
            Action::Button {
                button,
                down: true,
                relative,
            },
            Action::Button {
                button,
                down: false,
                relative,
            },
        ]
    }

    #[test]
    fn trackpad_taps() {
        let mut r = Rig::new(InputMode::Trackpad);
        assert!(r.down(100.0, 100.0).is_empty());
        assert_eq!(r.up(), click(Button::Left, true));
        r.down(100.0, 100.0);
        r.down(200.0, 100.0);
        assert!(r.up().is_empty());
        assert_eq!(r.up(), click(Button::Right, true));
        for _ in 0..3 {
            r.down(100.0, 100.0);
        }
        r.up();
        r.up();
        assert_eq!(r.up(), [Action::ToggleKeyboard]);
        assert_eq!(r.g.deadline(), None);
    }

    #[test]
    fn trackpad_moves_by_scaled_distance() {
        let mut r = Rig::new(InputMode::Trackpad);
        r.down(100.0, 100.0);
        assert!(r.shift(5.0, 0.0).is_empty(), "within slop");
        let moved = r.shift(25.0, 15.0);
        assert_eq!(moved.len(), 1);
        let Action::Move {
            x,
            y,
            relative: true,
        } = moved[0]
        else {
            panic!("{moved:?}")
        };
        assert!(
            (x - 20.0).abs() < 0.01 && (y - 10.0).abs() < 0.01,
            "{x} {y}"
        );
        assert!(r.up().is_empty(), "a move is not a tap");
    }

    #[test]
    fn long_press_drags_until_release() {
        let mut r = Rig::new(InputMode::Trackpad);
        r.down(100.0, 100.0);
        assert!(r.wait(100).is_empty());
        assert_eq!(
            r.wait(400),
            [Action::Button {
                button: Button::Left,
                down: true,
                relative: true
            }]
        );
        assert!(matches!(
            r.shift(3.0, 0.0)[..],
            [Action::Move { relative: true, .. }]
        ));
        assert_eq!(
            r.up(),
            [Action::Button {
                button: Button::Left,
                down: false,
                relative: true
            }]
        );
        assert!(r.wait(1000).is_empty());
    }

    #[test]
    fn two_finger_scroll_never_clicks_or_moves() {
        let mut r = Rig::new(InputMode::Trackpad);
        r.down(100.0, 500.0);
        r.down(200.0, 500.0);
        let mut wheel = 0.0;
        for _ in 0..10 {
            for a in r.shift(0.0, -20.0) {
                let Action::Wheel { dy, .. } = a else {
                    panic!("{a:?}")
                };
                wheel += dy;
            }
        }
        assert!(wheel > 100.0, "{wheel}");
        assert!(r.up().is_empty());
        assert!(
            r.shift(0.0, 50.0).is_empty(),
            "the remaining finger does not move the cursor"
        );
        assert!(r.up().is_empty());
    }

    #[test]
    fn pinch_is_not_a_scroll() {
        let mut r = Rig::new(InputMode::Trackpad);
        r.down(400.0, 500.0);
        r.down(500.0, 500.0);
        for _ in 0..5 {
            r.fingers[0].at.x -= 30.0;
            r.fingers[1].at.x += 31.0;
            assert!(r.send(Phase::Move, 0).is_empty());
        }
    }

    #[test]
    fn touchscreen_mode_points_and_clicks() {
        let mut r = Rig::new(InputMode::Touchscreen);
        r.down(300.0, 600.0);
        let mut want = vec![Action::Move {
            x: 200.0,
            y: 400.0,
            relative: false,
        }];
        want.extend(click(Button::Left, false));
        assert_eq!(r.up(), want);
        // A plain swipe does nothing; a long press starts a drag that follows the finger.
        r.down(300.0, 600.0);
        assert!(r.shift(50.0, 0.0).is_empty());
        r.up();
        r.down(300.0, 600.0);
        r.wait(500);
        assert_eq!(
            r.shift(30.0, 0.0),
            [Action::Move {
                x: 220.0,
                y: 400.0,
                relative: false
            }]
        );
        assert_eq!(
            r.up(),
            [Action::Button {
                button: Button::Left,
                down: false,
                relative: false
            }]
        );
    }

    #[test]
    fn direct_mode_forwards_every_finger() {
        let mut r = Rig::new(InputMode::Direct);
        assert_eq!(
            r.down(300.0, 600.0),
            [Action::Touch {
                phase: TouchPhase::Begin,
                id: 0,
                x: 200,
                y: 400
            }]
        );
        assert_eq!(
            r.down(9000.0, -5.0),
            [Action::Touch {
                phase: TouchPhase::Begin,
                id: 1,
                x: 600,
                y: 0
            }]
        );
        assert_eq!(r.shift(0.0, 30.0).len(), 2);
        let up = r.up();
        assert_eq!(up.len(), 2);
        assert!(matches!(
            up[1],
            Action::Touch {
                phase: TouchPhase::End,
                id: 1,
                ..
            }
        ));
        assert!(r.wait(2000).is_empty(), "no synthetic clicks");
    }

    #[test]
    fn cancel_and_mode_change_release_buttons() {
        let mut r = Rig::new(InputMode::Trackpad);
        r.down(1.0, 1.0);
        r.wait(500);
        assert!(matches!(
            r.send(Phase::Cancel, 0)[..],
            [Action::Button { down: false, .. }]
        ));
        r.fingers.clear();
        r.down(1.0, 1.0);
        r.wait(500);
        assert!(matches!(
            r.g.set_mode(InputMode::Direct)[..],
            [Action::Button {
                down: false,
                relative: true,
                ..
            }]
        ));
    }

    #[test]
    fn hardware_pointer_helpers() {
        assert_eq!(
            mouse_buttons(0, 2),
            [Action::Button {
                button: Button::Right,
                down: true,
                relative: true
            }]
        );
        assert_eq!(
            mouse_buttons(3, 1),
            [Action::Button {
                button: Button::Right,
                down: false,
                relative: true
            }]
        );
        assert_eq!(
            mouse_wheel(0.0, 1.0),
            Action::Wheel {
                dx: 0.0,
                dy: -100.0
            }
        );
        assert_eq!(stylus_buttons(0.5, 0x20), 5);
        let (x, y) = stylus_tilt(0.0, 0.5);
        assert!(x.abs() <= 1 && y > 20);
    }
}
