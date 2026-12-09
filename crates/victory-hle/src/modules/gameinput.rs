//! `gameinput.dll`: input devices from the host. Gamepads come from XInput
//! (host slots 0-3); while none is connected, the keyboard drives one
//! stand-in gamepad. Its keys start at `FALLBACK_BUTTONS`, and a
//! `keybinds.conf` (see `keybinds.example.conf`) rebinds them, hot reloaded
//! while the title runs. The keyboard is a device of its own too. A poll
//! thread turns host state into readings (a new one per change) and runs
//! device callbacks on connect and disconnect.
#![allow(non_snake_case)]
// Title code calls these through the objects, passing pointers the real API
// would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant, SystemTime};

use super::xasync::{E_INVALIDARG, E_NOTIMPL};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule};

/// The documented errors.
pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;
pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;
pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

/// Input kinds (bits) our devices have.
const KEYBOARD_KIND: u32 = 0x10;
const GAMEPAD_KIND: u32 = 0x4_0000;
/// Device status of a connected device: connected, input enabled.
const STATUS_CONNECTED: u32 = 0x3;
const ASYNC_ENUMERATION: u32 = 1;

/// Gamepad buttons; the title maps each bit to one of its pad buttons.
const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const B: u32 = 0x8;
const X: u32 = 0x10;
const Y: u32 = 0x20;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LEFT_SHOULDER: u32 = 0x400;
const RIGHT_SHOULDER: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;

/// Devices: host pad slots, the keyboard's stand-in pad, the keyboard.
const PADS: usize = 4;
const FALLBACK: usize = PADS;
const KEYBOARD: usize = PADS + 1;
const DEVICES: usize = PADS + 2;

/// Readings kept per device for next/previous lookups.
const HISTORY: usize = 32;
const POLL: Duration = Duration::from_millis(8);

/// The default stand-in pad (virtual key, button); README lists it.
/// Sticks: W/A/S/D left, I/J/K/L right; triggers Z and C. `keybinds.conf`
/// overrides these; see `Mapping`.
const FALLBACK_BUTTONS: [(u8, u32); 14] = [
    (0x1B, MENU), // Esc
    (0x09, VIEW), // Tab
    (0x0D, A),    // Enter
    (0x08, B),    // Backspace
    (b'X', X),
    (b'Y', Y),
    (0x26, UP), // arrows
    (0x28, DOWN),
    (0x25, LEFT),
    (0x27, RIGHT),
    (b'Q', LEFT_SHOULDER),
    (b'E', RIGHT_SHOULDER),
    (b'F', LEFT_STICK),
    (b'H', RIGHT_STICK),
];

/// The print layout `keybinds.conf`'s `Layout =` names its keys in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Layout {
    /// A letter names the key at the US place of that letter, upstream's
    /// own way (`VICTORY_PAD_KEYS`, `FALLBACK_BUTTONS`).
    #[default]
    Us,
    /// A letter names the key MARKED with it, however the pad's tables
    /// would say the key sits: the marked-Z key forward on an AZERTY
    /// board. The two spellings part ways at exactly four letters.
    Azerty,
}

/// The US place of the marked letter `letter` on an AZERTY board (and its
    /// own inverse: marked A sits where US prints Q, and the other way).
fn azerty_place(letter: u8) -> u8 {
    match letter {
        b'A' => b'Q',
        b'Q' => b'A',
        b'W' => b'Z',
        b'Z' => b'W',
        other => other,
    }
}

/// A keyboard key or mouse button by name, as `keybinds.conf` and
/// `VICTORY_KEYS` spell it: a letter or digit, or `Enter`, `Esc`, `Tab`,
/// `Backspace`, `Space`, an arrow, `Shift`, `Ctrl`, `Alt` — which bind both
/// hands — their `L`/`R` prefixes for one hand alone, `Home`, `End`,
/// `PageUp`, `PageDown`, `Insert`, `Delete`, `Menu`, `F1` to `F12`, or a
/// mouse button (`MouseLeft` `MouseRight` `MouseMiddle` `MouseButton4`
/// `MouseButton5`). Mouse buttons take Windows virtual-key codes 0x01-0x06,
/// below the keyboard range the scan reads, so they live only in the
/// mapping.
fn key_vk(name: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    if lower.len() == 1 && lower.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(lower.as_bytes()[0].to_ascii_uppercase());
    }
    if let Some(f) = lower.strip_prefix('f')
        && let Ok(n) = f.parse::<u32>()
        && (1..=12).contains(&n)
    {
        return Some(0x70 + n as u8 - 1);
    }
    let vk = match lower.as_str() {
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "tab" => 0x09,
        "backspace" | "back" => 0x08,
        "space" => 0x20,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "shift" => 0x10,
        "lshift" => 0xA0,
        "rshift" => 0xA1,
        "ctrl" => 0x11,
        "lctrl" => 0xA2,
        "rctrl" => 0xA3,
        "alt" => 0x12,
        "lalt" => 0xA4,
        "ralt" => 0xA5,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        "menu" => 0x5D,
        "mouseleft" | "mbutton1" | "mb1" => 0x01,
        "mouseright" | "mbutton2" | "mb2" => 0x02,
        "mousemiddle" | "mbutton3" | "mb3" => 0x04,
        "mousebutton4" | "mouseback" | "mb4" => 0x05,
        "mousebutton5" | "mouseforward" | "mb5" => 0x06,
        _ => return None,
    };
    Some(vk)
}

/// The stand-in pad's keyboard and mouse mapping: which key presses which
/// button, and which keys drive each analog action. A zero virtual key
/// means the action is unbound. Mouse buttons are virtual keys 0x01-0x06,
/// below the keyboard range; a held one lights every button bound to it,
/// just like a key. Several keys may share a button and one input may
/// serve several buttons; analog actions take one or more keys each.
#[derive(Clone, Debug, PartialEq)]
struct Mapping {
    /// (virtual key, button bit); a button may appear once per bound key.
    buttons: Vec<(u8, u32)>,
    left_trigger: Vec<u8>,
    right_trigger: Vec<u8>,
    left_up: Vec<u8>,
    left_down: Vec<u8>,
    left_left: Vec<u8>,
    left_right: Vec<u8>,
    right_up: Vec<u8>,
    right_down: Vec<u8>,
    right_left: Vec<u8>,
    right_right: Vec<u8>,
    /// Mouse motion rides on top of the right stick (aim).
    mouse_aim: bool,
    /// Stick deflection per pixel of cursor movement between two polls.
    mouse_sensitivity: f32,
    /// Mouse motion's smoothing: milliseconds of chase on the delivered
    /// counts, the rest carried to the next poll. 0: motion raw.
    mouse_smoothing: f32,
    /// The layout the file's key names follow (`Layout =`).
    layout: Layout,
    /// Trigger smoothing: the exponential chase of a tapped key, so a
    /// partially pressed trigger reads as a partial pull. `rise` and
    /// `fall` are time constants in seconds, and `snap` a margin
    /// clamped off both ends as a fraction: the chase completes to
    /// full past 1-snap, the decay floors to zero at snap; zero
    /// clamps neither end beyond the raw byte. Zeros for rise and
    /// fall keep the raw binary key.
    left_smooth: Smoothing,
    right_smooth: Smoothing,
}

impl Default for Mapping {
    /// The README table: `FALLBACK_BUTTONS` for the buttons, W/A/S/D and
    /// I/J/K/L for the sticks, Z and C for the triggers; mouse aim on.
    fn default() -> Self {
        let one = |vk: u8| vec![vk];
        Mapping {
            buttons: FALLBACK_BUTTONS.to_vec(),
            left_trigger: one(b'Z'),
            right_trigger: one(b'C'),
            left_up: one(b'W'),
            left_down: one(b'S'),
            left_left: one(b'A'),
            left_right: one(b'D'),
            right_up: one(b'I'),
            right_down: one(b'K'),
            right_left: one(b'J'),
            right_right: one(b'L'),
            mouse_aim: true,
            mouse_sensitivity: 0.1,
            mouse_smoothing: 0.0,
            layout: Layout::Us,
            left_smooth: Smoothing::default(),
            right_smooth: Smoothing::default(),
        }
    }
}

/// Mouse motion's trail, `MouseSmoothing`'s half: delivered counts chase
/// the raw ones at the file's milliseconds, what is left over rides to the
/// next poll so the motion is spread across frames and never lost.
#[derive(Default)]
struct MouseDrain {
    rest_x: f32,
    rest_y: f32,
    last: u64,
    primed: bool,
}

impl MouseDrain {
    /// `dt` microseconds since the last call, `tau` the chase in ms.
    fn step(&mut self, dx: f32, dy: f32, now: u64, tau: f32) -> (f32, f32) {
        let dt = if self.primed { now.saturating_sub(self.last).min(200_000) } else { 0 };
        self.last = now;
        self.primed = true;
        if tau <= 0.0 {
            self.rest_x = 0.0;
            self.rest_y = 0.0;
            return (dx, dy);
        }
        self.rest_x += dx;
        self.rest_y += dy;
        if dt == 0 {
            return (0.0, 0.0); // the first poll, or two callers in one instant
        }
        let k = 1.0 - (-(dt as f32 / 1000.0 / tau)).exp();
        // The chase delivers whole counts; a remainder that no longer makes
        // one is flushed, so the trail ends and nothing is hoarded.
        let chase = |rest: f32| -> f32 {
            let d = rest * k;
            if d.abs() < 1.0 { rest.round() } else { d.round() }
        };
        let out_x = chase(self.rest_x);
        let out_y = chase(self.rest_y);
        self.rest_x -= out_x;
        self.rest_y -= out_y;
        (out_x, out_y)
    }
}

/// One trigger's smoothing numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Smoothing {
    /// Chase seconds.
    rise: f32,
    fall: f32,
    /// Value fraction clamped off both ends; 0 clamps neither.
    snap: f32,
}

/// One trigger's running smoothed value, stepped from the poll thread.
#[derive(Default)]
struct Smoother {
    value: f32,
    last: u64,
    primed: bool,
}

impl Smoother {
    /// Chases the key: up with `rise` while lit, completing to full
    /// past the top clamp, down with `fall` on release, floored to
    /// zero at the bottom clamp. `now` is microseconds. A zero rise
    /// or fall means the raw key for that edge, so the all zero
    /// default reproduces the binary keyboard exactly.
    fn step(&mut self, lit: bool, now: u64, sm: &Smoothing) -> f32 {
        let dt = if self.primed {
            now.saturating_sub(self.last).min(200_000)
        } else {
            0
        };
        self.last = now;
        self.primed = true;
        if lit {
            self.value = if sm.rise <= 0.0 {
                1.0
            } else {
                let k = 1.0 - (-(dt as f32 / 1.0e6 / sm.rise)).exp();
                let v = self.value + (1.0 - self.value) * k;
                if sm.snap > 0.0 && v >= 1.0 - sm.snap {
                    1.0
                } else {
                    v
                }
            };
        } else {
            self.value = if sm.fall <= 0.0 {
                0.0
            } else {
                let k = 1.0 - (-(dt as f32 / 1.0e6 / sm.fall)).exp();
                let v = self.value - self.value * k;
                if v <= sm.snap.max(0.5 / 255.0) {
                    0.0
                } else {
                    v
                }
            };
        }
        self.value
    }
}

impl Mapping {
    /// Reads `keybinds.conf` text: one `Action = Key...` per line, `#`
    /// starts a comment, several keys may share a button, and an empty
    /// value unbinds. A line overrides its action's default; an unknown
    /// name warns and leaves that action alone (so a line whose keys are
    /// all nonsense keeps the default rather than silently unbinding).
    /// `MouseAim` (on/off) and `MouseSensitivity` (deflection per pixel)
    /// are options, not actions.
    fn load(text: &str) -> (Self, Vec<String>) {
        let mut map = Self::default();
        let mut warns = Vec::new();
        // The layout is read first, wherever its line sits: a file may say
        // `Layout = azerty` at the end and still name keys by their marks.
        for (at, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((action, keys)) = line.split_once('=') else { continue };
            if !action.trim().eq_ignore_ascii_case("layout") {
                continue;
            }
            match keys.trim().to_ascii_lowercase().as_str() {
                "" | "us" | "qwerty" | "en" => map.layout = Layout::Us,
                "azerty" | "fr" | "be" => map.layout = Layout::Azerty,
                _ => warns.push(format!("line {}: not a known layout", at + 1)),
            }
        }
        for (at, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((action, keys)) = line.split_once('=') else {
                warns.push(format!("line {}: not an assignment", at + 1));
                continue;
            };
            match action.trim().to_ascii_lowercase().as_str() {
                "mouse" | "mouseaim" => {
                    map.mouse_aim = match keys.trim().to_ascii_lowercase().as_str() {
                        "" | "off" | "false" | "0" | "no" => false,
                        "on" | "true" | "1" | "yes" => true,
                        _ => {
                            warns.push(format!("line {}: not on or off", at + 1));
                            continue;
                        }
                    };
                    continue;
                }
                "mousesensitivity" => {
                    match keys.trim().parse::<f32>() {
                        Ok(v) if (0.01..=2.0).contains(&v) => map.mouse_sensitivity = v,
                        Ok(v) => {
                            warns.push(format!("line {}: {v} out of 0.01..=2", at + 1));
                        }
                        Err(_) => {
                            warns.push(format!("line {}: not a number", at + 1));
                        }
                    }
                    continue;
                }
                "mousesmoothing" => {
                    match keys.trim().parse::<f32>() {
                        Ok(v) if (0.0..=1000.0).contains(&v) => map.mouse_smoothing = v,
                        Ok(v) => warns.push(format!("line {}: {v} out of 0..=1000 ms", at + 1)),
                        Err(_) => warns.push(format!("line {}: not a number", at + 1)),
                    }
                    continue;
                }
                "layout" => continue, // read before the loop
                "ltsmoothing" | "rtsmoothing" => {
                    let slot = if action.trim().eq_ignore_ascii_case("ltsmoothing") {
                        &mut map.left_smooth
                    } else {
                        &mut map.right_smooth
                    };
                    match parse_smoothing(keys.trim()) {
                        Ok(sm) => *slot = sm,
                        Err(what) => warns.push(format!("line {}: {what}", at + 1)),
                    }
                    continue;
                }
                _ => {}
            }
            let mut bound = Vec::new();
            for name in keys.split([' ', ',']).filter(|k| !k.trim().is_empty()) {
                match key_vk(name.trim()) {
                    Some(vk) => {
                        let vk = match map.layout {
                            Layout::Us => vk,
                            Layout::Azerty if vk.is_ascii_alphabetic() => azerty_place(vk),
                            Layout::Azerty => vk,
                        };
                        // The scan sees modifiers per device; the generic
                        // Windows codes name the pair and never arrive, so
                        // a bare `Shift` binds both hands.
                        match vk {
                            0x10 => bound.extend([0xA0, 0xA1]),
                            0x11 => bound.extend([0xA2, 0xA3]),
                            0x12 => bound.extend([0xA4, 0xA5]),
                            other => bound.push(other),
                        }
                    }
                    None => warns.push(format!("line {}: unknown key {}", at + 1, name.trim())),
                }
            }
            let named = !keys.trim().is_empty();
            if named && bound.is_empty() {
                continue; // every key was nonsense; the default stands
            }
            let bind = |map: &mut Self, bit: u32| {
                map.buttons.retain(|(_, b)| *b != bit);
                map.buttons.extend(bound.iter().map(|vk| (*vk, bit)));
            };
            let analog = |slot: &mut Vec<u8>| {
                *slot = bound.clone();
            };
            match action.trim() {
                "A" => bind(&mut map, A),
                "B" => bind(&mut map, B),
                "X" => bind(&mut map, X),
                "Y" => bind(&mut map, Y),
                "LB" => bind(&mut map, LEFT_SHOULDER),
                "RB" => bind(&mut map, RIGHT_SHOULDER),
                "LS" | "LeftStick" | "LeftStickClick" => bind(&mut map, LEFT_STICK),
                "RS" | "RightStick" | "RightStickClick" => bind(&mut map, RIGHT_STICK),
                "Start" | "Menu" => bind(&mut map, MENU),
                "View" | "Back" => bind(&mut map, VIEW),
                "Up" | "DPadUp" => bind(&mut map, UP),
                "Down" | "DPadDown" => bind(&mut map, DOWN),
                "Left" | "DPadLeft" => bind(&mut map, LEFT),
                "Right" | "DPadRight" => bind(&mut map, RIGHT),
                "LT" | "LeftTrigger" => analog(&mut map.left_trigger),
                "RT" | "RightTrigger" => analog(&mut map.right_trigger),
                "LeftStickUp" => analog(&mut map.left_up),
                "LeftStickDown" => analog(&mut map.left_down),
                "LeftStickLeft" => analog(&mut map.left_left),
                "LeftStickRight" => analog(&mut map.left_right),
                "RightStickUp" => analog(&mut map.right_up),
                "RightStickDown" => analog(&mut map.right_down),
                "RightStickLeft" => analog(&mut map.right_left),
                "RightStickRight" => analog(&mut map.right_right),
                other => warns.push(format!("line {}: unknown action {other}", at + 1)),
            }
        }
        (map, warns)
    }
}

/// `Smoothing` from a conf value: `off` or empty for the raw key, `on`
/// for the shipped defaults, or three numbers: rise and fall in
/// milliseconds, and snap as the percent clamped off both ends - the
/// top snap percent floors to full, the bottom snap percent floors
/// to zero (0 clamps neither).
fn parse_smoothing(value: &str) -> Result<Smoothing, &'static str> {
    let words: Vec<&str> = value.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let ms = |w: &str| w.parse::<f32>().ok().filter(|v| (0.0..=5000.0).contains(v));
    let pct = |w: &str| w.parse::<f32>().ok().filter(|v| (0.0..=100.0).contains(v));
    match words.as_slice() {
        [] | ["off"] => Ok(Smoothing::default()),
        ["on"] => Ok(Smoothing {
            rise: 0.25,
            fall: 0.4,
            snap: 0.05,
        }),
        [r, f, s] => match (ms(r), ms(f), pct(s)) {
            (Some(r), Some(f), Some(s)) => Ok(Smoothing {
                rise: r / 1000.0,
                fall: f / 1000.0,
                snap: s / 100.0,
            }),
            _ => Err("want rise fall in ms and snap in percent (or on/off)"),
        },
        _ => Err("want off, on, or rise fall snap"),
    }
}

/// A gamepad reading: triggers 0 to 1, sticks -1 to 1 (up positive).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

/// One key held down: scan code (0xE0xx when extended), character, key.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyState {
    scan_code: u32,
    code_point: u32,
    virtual_key: u8,
    dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

/// A mouse reading for one poll: the buttons held down (virtual keys
/// 0x01-0x06, below the keyboard scan's range) and the cursor's movement
/// since the previous poll, pixels, right and down positive.
#[derive(Clone, Debug, Default, PartialEq)]
struct MouseState {
    buttons: Vec<u8>,
    dx: f32,
    dy: f32,
}

/// Host input, or a fake in tests.
trait Source: Send {
    /// The pad in host slot `slot`, `None` when the slot is empty.
    fn pad(&mut self, slot: usize) -> Option<PadState>;
    /// Keys held down; none while the title's window lacks focus.
    fn keys(&mut self) -> Vec<KeyState>;
    /// Mouse buttons held and cursor movement since the last call. Buttons
    /// read while the window has focus; the position is tracked (and the
    /// cursor sprung back to the window's centre) only while mouse aim is
    /// enabled, so a disabled aim never fights the desktop for the cursor.
    fn mouse(&mut self, aim: bool) -> MouseState {
        let _ = aim;
        MouseState::default()
    }
    /// Scripted diagnostic keys (`VICTORY_KEYS`), independent of focus.
    #[cfg(any(test, feature = "diagnostics"))]
    fn scripted_keys(&mut self) -> Vec<KeyState> {
        Vec::new()
    }
    /// Motor speeds: low frequency (left), high frequency (right).
    fn rumble(&mut self, slot: usize, low: u16, high: u16);
}

#[cfg(any(test, feature = "diagnostics"))]
fn fallback(keys: &[KeyState]) -> PadState {
    fallback_with(&mapping(), keys, &MouseState::default())
}

/// The stand-in pad as one mapping sees it: a held key or mouse button
/// lights every button bound to it (so one input may serve several
/// actions); opposing stick keys cancel; mouse motion rides on top of the
/// right stick when aim is on.
fn fallback_with(map: &Mapping, keys: &[KeyState], mouse: &MouseState) -> PadState {
    let lit = |vk: u8| {
        vk != 0 && (keys.iter().any(|k| k.virtual_key == vk) || mouse.buttons.contains(&vk))
    };
    let on = |list: &[u8]| -> f32 { f32::from(list.iter().any(|&vk| lit(vk))) };
    let aim = |delta: f32| (delta * map.mouse_sensitivity).clamp(-1.0, 1.0);
    let mut right_x = on(&map.right_right) - on(&map.right_left);
    let mut right_y = on(&map.right_up) - on(&map.right_down);
    if map.mouse_aim {
        right_x = (right_x + aim(mouse.dx)).clamp(-1.0, 1.0);
        // Down on the desktop is down on the stick; the pad's y grows up.
        right_y = (right_y + aim(-mouse.dy)).clamp(-1.0, 1.0);
    }
    PadState {
        buttons: map
            .buttons
            .iter()
            .filter(|(vk, _)| lit(*vk))
            .fold(0, |all, (_, bit)| all | bit),
        left_trigger: on(&map.left_trigger),
        right_trigger: on(&map.right_trigger),
        left_x: on(&map.left_right) - on(&map.left_left),
        left_y: on(&map.left_up) - on(&map.left_down),
        right_x,
        right_y,
    }
}

/// How often the poll thread looks at the conf file's time again.
const RECHECK: Duration = Duration::from_secs(1);

/// The mapping in effect, with its file: read once at startup, then again
/// whenever the file's time changes, so editing it takes hold while the
/// title runs. Checks happen on the poll thread; the mutex is only there
/// for the `static`.
struct Live {
    path: Option<PathBuf>,
    mapping: Mapping,
    mtime: Option<SystemTime>,
    checked: Option<Instant>,
}

impl Live {
    /// Resolves the file and reads it, or settles on the defaults.
    fn start() -> Live {
        let mut live = Live {
            path: resolve_conf(),
            mapping: Mapping::default(),
            mtime: None,
            checked: Some(Instant::now()),
        };
        if live.path.is_some() {
            live.reload();
        }
        live
    }

    /// The current mapping; checks the file at most once a second.
    fn get(&mut self, now: Instant) -> &Mapping {
        if self.checked.is_some_and(|at| now - at < RECHECK) {
            return &self.mapping;
        }
        self.checked = Some(now);
        if let Some(path) = &self.path
            && let Ok(mtime) = std::fs::metadata(path).and_then(|m| m.modified())
            && Some(mtime) != self.mtime
        {
            self.reload();
        }
        &self.mapping
    }

    /// Re-reads the file: a bad line warns and keeps its default; a file
    /// that cannot be read keeps the mapping as it was.
    fn reload(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            if self.mtime.is_some() {
                tracing::warn!(file = %path.display(), "keybinds unreadable, keeping the mapping");
            }
            self.mtime = None;
            return;
        };
        let (mapping, warns) = Mapping::load(&text);
        for w in &warns {
            tracing::warn!(file = %path.display(), "keybinds: {w}");
        }
        self.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        tracing::info!(file = %path.display(), keys = mapping.buttons.len(), "keybinds loaded");
        self.mapping = mapping;
    }
}

/// The conf path: `VICTORY_KEYBINDS` first, else a `keybinds.conf` next
/// to the executable, else nothing, and the defaults stand.
fn resolve_conf() -> Option<PathBuf> {
    if let Some(list) = std::env::var_os("VICTORY_KEYBINDS") {
        let path = PathBuf::from(list);
        if !path.is_file() {
            tracing::warn!(file = %path.display(), "VICTORY_KEYBINDS points at no file; the defaults stand");
        }
        return Some(path);
    }
    let beside = std::env::current_exe()
        .ok()?
        .parent()?
        .join("keybinds.conf");
    beside.is_file().then_some(beside)
}

static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(|| Mutex::new(Live::start()));

/// The keyboard mapping the stand-in pad uses right now.
fn mapping() -> Mapping {
    lock(&LIVE).get(Instant::now()).clone()
}

/// Combines `extra` (from `VICTORY_KEYS`) onto `base` (a physical host pad).
#[cfg(any(test, feature = "diagnostics"))]
fn merge_pad(base: PadState, extra: PadState) -> PadState {
    PadState {
        buttons: base.buttons | extra.buttons,
        left_trigger: base.left_trigger.max(extra.left_trigger),
        right_trigger: base.right_trigger.max(extra.right_trigger),
        left_x: (base.left_x + extra.left_x).clamp(-1.0, 1.0),
        left_y: (base.left_y + extra.left_y).clamp(-1.0, 1.0),
        right_x: (base.right_x + extra.right_x).clamp(-1.0, 1.0),
        right_y: (base.right_y + extra.right_y).clamp(-1.0, 1.0),
    }
}

/// Applies `scripted` keys to the first connected host pad, so `VICTORY_KEYS`
/// works even when an XInput or virtual controller disables `FALLBACK`.
#[cfg(any(test, feature = "diagnostics"))]
fn merge_scripted(pads: &mut [Option<PadState>; PADS], scripted: &[KeyState]) {
    if scripted.is_empty() {
        return;
    }
    let extra = fallback(scripted);
    if let Some(pad) = pads.iter_mut().flatten().next() {
        *pad = merge_pad(*pad, extra);
    }
}

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
// SAFETY: function addresses only.
unsafe impl<const N: usize> Sync for Table<N> {}

/// The input object; one per hub.
#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
    hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    hub: *const Hub,
    index: usize,
    info: DeviceInfo,
}

/// What a device says about itself. The title reads `id` (+0x20); the rest
/// follows the public layout and is zero where we have nothing to say.
#[repr(C)]
#[derive(Default)]
#[allow(dead_code)] // read by title code
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    /// Counts and optional detail pointers.
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    fn new(index: usize) -> Device {
        let mut id = [0; 32];
        id[..7].copy_from_slice(b"victory");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),
            // Low and high frequency.
            rumble_motors: if index < PADS { 0x3 } else { 0 },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    fn hub(&self) -> &'static Hub {
        // SAFETY: set by `Hub::new`; hubs are never freed.
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: Value,
}

impl Reading {
    fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

/// A counted reference to a reading.
struct Ref(NonNull<Reading>);

impl Ref {
    fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    /// Another reference, for the title.
    fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        // SAFETY: we hold a reference, so it is alive.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
struct Registration {
    token: u64,
    /// One device's address, or 0 for any.
    device: usize,
    kind: u32,
    status: u32,
    context: usize,
    callback: DeviceCallback,
}

impl Registration {
    fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

struct Event {
    registration: Registration,
    device: usize,
    timestamp: u64,
    current: u32,
    previous: u32,
}

#[derive(Default)]
struct Slot {
    connected: bool,
    sequence: u64,
    history: VecDeque<Ref>,
}

struct State {
    slots: [Slot; DEVICES],
    /// Host slots that have reported non-rest input on their current connection.
    seen_input: [bool; PADS],
    callbacks: Vec<Registration>,
    /// Asynchronous enumerations, delivered by the next poll.
    pending: Vec<Event>,
    /// Device callbacks running now: token and thread.
    running: Vec<(u64, ThreadId)>,
    /// The keyboard stand-in's smoothed triggers, carried poll to poll.
    sm_left: Smoother,
    sm_right: Smoother,
    /// And its smoothed mouse motion, likewise.
    sm_mouse: MouseDrain,
}

pub struct Hub {
    object: Object,
    devices: [Device; DEVICES],
    /// Apart from the state: XInput can be slow, and the title reads
    /// readings every frame.
    source: Mutex<Box<dyn Source>>,
    state: Mutex<State>,
    /// A device callback returned.
    returned: Condvar,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// SAFETY: the back pointers are set before the hub is shared and never
// change; what changes sits behind the mutex or is atomic.
unsafe impl Send for Hub {}
// SAFETY: as above.
unsafe impl Sync for Hub {}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Microseconds, the clock of every timestamp we hand out.
fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

impl Hub {
    fn new(source: Box<dyn Source>) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            source: Mutex::new(source),
            state: Mutex::new(State {
                slots: Default::default(),
                seen_input: [false; PADS],
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
                sm_left: Smoother::default(),
                sm_right: Smoother::default(),
                sm_mouse: MouseDrain::default(),
            }),
            returned: Condvar::new(),
        }));
        // SAFETY: just allocated and never freed; nothing else sees it yet.
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    /// A hub over the host's input, polled from now on.
    fn start(source: Box<dyn Source>) -> &'static Hub {
        let hub = Hub::new(source);
        hub.poll();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(POLL);
                hub.poll();
            }
        });
        hub
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Reads the host once; device callbacks run on the calling thread.
    fn poll(&self) {
        let (pads, keys, mouse, scripted) = {
            let mut source = lock(&self.source);
            let pads: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));
            #[cfg(any(test, feature = "diagnostics"))]
            let scripted = source.scripted_keys();
            #[cfg(not(any(test, feature = "diagnostics")))]
            let scripted: [KeyState; 0] = [];
            let aim = mapping().mouse_aim;
            (pads, source.keys(), source.mouse(aim), scripted)
        };
        let events = self
            .state()
            .poll(&self.devices, pads, keys, &mouse, &scripted);
        self.deliver(events);
    }

    /// Runs callbacks, never under our lock: they call back into us. One
    /// unregistered since the event was taken does not run, and
    /// `UnregisterCallback` waits for one that runs.
    fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    fn poll(
        &mut self,
        devices: &[Device; DEVICES],
        pads: [Option<PadState>; PADS],
        keys: Vec<KeyState>,
        mouse: &MouseState,
        scripted: &[KeyState],
    ) -> Vec<Event> {
        let now = now();
        let mut events = std::mem::take(&mut self.pending);
        // A wireless receiver answers for a switched-off pad with an all-zero
        // report; ignore a slot until its current connection reports input.
        let mut pads: [Option<PadState>; PADS] = std::array::from_fn(|slot| {
            let Some(pad) = pads[slot] else {
                self.seen_input[slot] = false;
                return None;
            };
            if pad != PadState::default() {
                self.seen_input[slot] = true;
            }
            self.seen_input[slot].then_some(pad)
        });
        #[cfg(any(test, feature = "diagnostics"))]
        merge_scripted(&mut pads, scripted);
        #[cfg(not(any(test, feature = "diagnostics")))]
        let _ = (&mut pads, scripted);
        let any_pad = pads.iter().any(Option::is_some);
        for (slot, pad) in pads.into_iter().enumerate() {
            self.update(devices, slot, pad.map(Value::Pad), now, &mut events);
        }
        let fallback = (!any_pad).then(|| {
            let map = mapping();
            let smoothed;
            let mouse = if map.mouse_smoothing > 0.0 {
                let (dx, dy) = self.sm_mouse.step(mouse.dx, mouse.dy, now, map.mouse_smoothing);
                smoothed = MouseState { dx, dy, buttons: mouse.buttons.clone() };
                &smoothed
            } else {
                self.sm_mouse = MouseDrain::default();
                mouse
            };
            let mut base = fallback_with(&map, &keys, mouse);
            base.left_trigger = self
                .sm_left
                .step(base.left_trigger > 0.5, now, &map.left_smooth);
            base.right_trigger =
                self.sm_right
                    .step(base.right_trigger > 0.5, now, &map.right_smooth);
            #[cfg(any(test, feature = "diagnostics"))]
            if !scripted.is_empty() {
                return Value::Pad(merge_pad(base, fallback(scripted)));
            }
            Value::Pad(base)
        });
        self.update(devices, FALLBACK, fallback, now, &mut events);
        self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
        events
    }

    /// Records a device's state: a reading when it changed, callbacks when
    /// the device came or went.
    fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        let was = slot.connected;
        slot.connected = value.is_some();
        if let Some(value) = value
            && (!was || slot.history.back().is_none_or(|r| r.value != value))
        {
            slot.sequence += 1;
            if slot.history.len() == HISTORY {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::info!(device = index, connected = !was, "input device");
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

#[cfg(windows)]
fn host() -> Box<dyn Source> {
    Box::new(host::Host::default())
}

#[cfg(not(windows))]
fn host() -> Box<dyn Source> {
    struct Nothing;
    impl Source for Nothing {
        fn pad(&mut self, _: usize) -> Option<PadState> {
            None
        }
        fn keys(&mut self) -> Vec<KeyState> {
            Vec::new()
        }
        fn rumble(&mut self, _: usize, _: u16, _: u16) {}
    }
    Box::new(Nothing)
}

static HUB: LazyLock<&'static Hub> = LazyLock::new(|| Hub::start(host()));

type This = *const Object;
type Out = *mut *const c_void;

/// The DLL's only export (ordinal 1): the input object, static and shared.
pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::info!("GameInputCreate");
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes room for a pointer.
    unsafe { out.write(&HUB.object) };
    S_OK
}

fn hub(this: This) -> &'static Hub {
    // SAFETY: `this` is a hub's object; hubs are never freed.
    unsafe { &*(*this).hub }
}

/// Clears a COM out pointer and returns `hr`.
fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a pointer.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

/// Gives the title a reference to `reading`, or fails as with none.
fn hand(out: Out, reading: Option<&Ref>) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            // SAFETY: checked non-null; the title passes room for a pointer.
            unsafe { out.write(reading.share().cast()) };
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}
/// The input object and devices live as long as the process.
extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn timestamp(_: This) -> u64 {
    now()
}

extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    let state = hub.state();
    let newest = |i: usize| {
        state.slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        (0..DEVICES)
            .filter(|&i| state.slots[i].connected)
            .filter_map(newest)
            .max_by_key(|r| r.timestamp)
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !state.slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "current reading"
    );
    hand(out, found)
}

/// The reading after (`forward`) or before `reference`: on `device`, or with
/// none given on any device, in time order (ties by device, then sequence).
fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    // SAFETY: a reading we handed out and the title still holds.
    let reference = unsafe { &*reference };
    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let state = hub.state();
    if state.slots[index]
        .history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        return fail(out, REFERENCE_TOO_OLD);
    }
    // On one device this order is its sequence order.
    let at = (reference.timestamp, index, reference.sequence);
    let devices = if device.is_null() {
        0..DEVICES
    } else {
        index..index + 1
    };
    let candidates = devices
        .flat_map(|i| {
            let history = &state.slots[i].history;
            history
                .iter()
                .map(move |r| ((r.timestamp, i, r.sequence), r))
        })
        .filter(|(_, r)| r.kind() & kind != 0);
    let found = if forward {
        candidates
            .filter(|(key, _)| *key > at)
            .min_by_key(|(key, _)| *key)
    } else {
        candidates
            .filter(|(key, _)| *key < at)
            .max_by_key(|(key, _)| *key)
    };
    hand(out, found.map(|(_, r)| r))
}
extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}
extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}
/// The device's reading at `time`, among those still kept.
extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    hand(out, history.iter().rev().find(|r| r.timestamp <= time))
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

// shortcut: reading callbacks never run; Grand Theft Auto VI registers none
// (it polls).
extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input reading callbacks are never called");
    token(out)
}

/// Device callbacks run on our poll thread when a device comes or goes.
/// Enumeration reports the devices already there: blocking on the caller's
/// thread before we return (the title registers holding a lock its callback
/// takes again), asynchronous on the next poll.
extern "system" fn register_device(
    this: This,
    device: *const Device,
    kind: u32,
    status: u32,
    enumeration: u32,
    context: *mut c_void,
    callback: Option<DeviceCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return E_INVALIDARG;
    };
    let hub = hub(this);
    let registration = Registration {
        token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
        device: device as usize,
        kind,
        status,
        context: context as usize,
        callback,
    };
    let mut found = Vec::new();
    {
        let mut state = hub.state();
        if enumeration != 0 && status & STATUS_CONNECTED != 0 {
            let now = now();
            found = (0..DEVICES)
                .filter(|&i| state.slots[i].connected && registration.matches(&hub.devices, i))
                .map(|i| registration.event(i, now, STATUS_CONNECTED, 0))
                .collect();
        }
        tracing::info!(
            kind = format_args!("{kind:#x}"),
            enumeration,
            devices = found.len(),
            "input device callback"
        );
        state.callbacks.push(registration);
        if enumeration == ASYNC_ENUMERATION {
            state.pending.append(&mut found);
        }
    }
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(registration.token) };
    }
    hub.deliver(found);
    S_OK
}
/// Guide button and keyboard layout callbacks: neither ever changes here.
extern "system" fn register_other(
    _: This,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    token(out)
}

fn forget(this: This, token: u64) {
    let mut state = hub(this).state();
    state.callbacks.retain(|r| r.token != token);
    state.pending.retain(|e| e.registration.token != token);
}
extern "system" fn stop_callback(this: This, token: u64) {
    forget(this, token);
}
/// Stops the callback, then waits up to `timeout` µs for a call of it that
/// is running; false on time-out, or from inside that callback (it cannot
/// wait for itself), as documented. Either way it is never called again.
extern "system" fn unregister_callback(this: This, token: u64, timeout: u64) -> bool {
    forget(this, token);
    let hub = hub(this);
    let me = std::thread::current().id();
    let deadline = Instant::now().checked_add(Duration::from_micros(timeout));
    let mut state = hub.state();
    loop {
        let running = state.running.iter().filter(|r| r.0 == token);
        if running.clone().any(|r| r.1 == me) {
            return false;
        }
        if running.count() == 0 {
            return true;
        }
        state = match deadline {
            None => hub
                .returned
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner),
            Some(deadline) => {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = hub.returned.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
    }
}

/// Dispatcher and aggregate device: no title of ours asks for them.
extern "system" fn create_dispatcher(_: This, out: Out) -> HRESULT {
    tracing::warn!("input dispatcher not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn create_aggregate(_: This, _kind: u32, out: Out) -> HRESULT {
    tracing::warn!("aggregate input device not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    // SAFETY: checked non-null; the title passes a device id.
    let id = unsafe { &*id };
    match hub(this).devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            // SAFETY: checked non-null.
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}
/// Lookup by object, platform handle or platform string: our devices have
/// none of these.
extern "system" fn find_device(_: This, _value: *const c_void, out: Out) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}
extern "system" fn enable_oem_device(
    _: This,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}
extern "system" fn set_focus_policy(_: This, _policy: u32) {}

static INPUT: Table<22> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    timestamp as *const (),           // 0x18
    current_reading as *const (),     // 0x20
    next_reading as *const (),        // 0x28
    previous_reading as *const (),    // 0x30
    temporal_reading as *const (),    // 0x38
    register_reading as *const (),    // 0x40
    register_device as *const (),     // 0x48
    register_other as *const (),      // 0x50 guide button
    register_other as *const (),      // 0x58 keyboard layout
    stop_callback as *const (),       // 0x60
    unregister_callback as *const (), // 0x68
    create_dispatcher as *const (),   // 0x70
    create_aggregate as *const (),    // 0x78
    find_by_id as *const (),          // 0x80
    find_device as *const (),         // 0x88 by object
    find_device as *const (),         // 0x90 by platform handle
    find_device as *const (),         // 0x98 by platform string
    enable_oem_device as *const (),   // 0xa0
    set_focus_policy as *const (),    // 0xa8
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    // SAFETY: one of our devices.
    unsafe { &(*this).info }
}
extern "system" fn device_status(this: *const Device) -> u32 {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.hub().state().slots[device.index].connected {
        STATUS_CONNECTED
    } else {
        0
    }
}
// shortcut: trigger motors are dropped (XInput has none). The host API that
// drives them without a redistributable is Windows.Gaming.Input (WinRT
// `Gamepad.Vibration`), which needs WinRT bindings this crate lacks outside
// diagnostics builds; Grand Theft Auto VI sends trigger levels in slot 0x50.
extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    // SAFETY: one of our devices.
    let device = unsafe { &*this };
    if device.index >= PADS {
        return;
    }
    let [low, high, ..] = if params.is_null() {
        [0.0; 4]
    } else {
        // SAFETY: checked non-null; four motor levels.
        unsafe { *params }
    };
    let speed = |level: f32| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
    lock(&device.hub().source).rumble(device.index, speed(low), speed(high));
}
extern "system" fn unsupported<const SLOT: usize>(_: *const c_void) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "input device method not implemented"
    );
    E_NOTIMPL
}

static DEVICE: Table<21> = Table([
    no_interface as *const (),        // 0x00
    add_ref as *const (),             // 0x08 AddRef
    add_ref as *const (),             // 0x10 Release
    device_info as *const (),         // 0x18
    device_status as *const (),       // 0x20
    unsupported::<0x28> as *const (), // battery
    unsupported::<0x30> as *const (), // force feedback
    unsupported::<0x38> as *const (), //
    unsupported::<0x40> as *const (), //
    unsupported::<0x48> as *const (), // haptics
    set_rumble as *const (),          // 0x50
    unsupported::<0x58> as *const (), // input synchronization
    unsupported::<0x60> as *const (), //
    unsupported::<0x68> as *const (), // power off
    unsupported::<0x70> as *const (), // raw device access
    unsupported::<0x78> as *const (), //
    unsupported::<0x80> as *const (), //
    unsupported::<0x88> as *const (), //
    unsupported::<0x90> as *const (), //
    unsupported::<0x98> as *const (), //
    unsupported::<0xa0> as *const (), //
]);

fn reading<'a>(this: *const Reading) -> &'a Reading {
    // SAFETY: a reading we handed out and the title still holds.
    unsafe { &*this }
}
extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn reading_release(this: *const Reading) -> u32 {
    let left = reading(this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: the last reference is gone; `Ref::new` boxed it.
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}
extern "system" fn input_kind(this: *const Reading) -> u32 {
    reading(this).kind()
}
extern "system" fn sequence_number(this: *const Reading, kind: u32) -> u64 {
    let reading = reading(this);
    if reading.kind() & kind != 0 {
        reading.sequence
    } else {
        0
    }
}
extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading(this).timestamp
}
extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if !out.is_null() {
        // SAFETY: checked non-null; devices need no reference.
        unsafe { out.write(reading(this).device) };
    }
}
extern "system" fn key_count(this: *const Reading) -> u32 {
    match &reading(this).value {
        Value::Keys(keys) => keys.len() as u32,
        Value::Pad(_) => 0,
    }
}
extern "system" fn key_state(this: *const Reading, count: u32, out: *mut KeyState) -> u32 {
    let Value::Keys(keys) = &reading(this).value else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let n = keys.len().min(count as usize);
    // SAFETY: the title passes room for `count` keys.
    unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), out, n) };
    n as u32
}
extern "system" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {
    match &reading(this).value {
        Value::Pad(state) if !out.is_null() => {
            // SAFETY: checked non-null.
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}
/// Kinds our devices do not have: no count, no state.
extern "system" fn nothing(_: *const c_void) -> usize {
    0
}

static READING: Table<25> = Table([
    no_interface as *const (),      // 0x00
    reading_add_ref as *const (),   // 0x08
    reading_release as *const (),   // 0x10
    input_kind as *const (),        // 0x18
    sequence_number as *const (),   // 0x20
    reading_timestamp as *const (), // 0x28
    reading_device as *const (),    // 0x30
    nothing as *const (),           // 0x38 raw report
    nothing as *const (),           // 0x40 controller axes, buttons, switches
    nothing as *const (),           // 0x48
    nothing as *const (),           // 0x50
    nothing as *const (),           // 0x58
    nothing as *const (),           // 0x60
    nothing as *const (),           // 0x68
    key_count as *const (),         // 0x70
    key_state as *const (),         // 0x78
    nothing as *const (),           // 0x80 mouse
    nothing as *const (),           // 0x88 touch
    nothing as *const (),           // 0x90
    nothing as *const (),           // 0x98 motion
    nothing as *const (),           // 0xa0 arcade stick
    nothing as *const (),           // 0xa8 flight stick
    gamepad_state as *const (),     // 0xb0
    nothing as *const (),           // 0xb8 racing wheel
    nothing as *const (),           // 0xc0 UI navigation
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "gameinput",
        dlls: &["gameinput.dll"],
        // Titles import it by ordinal only.
        exports: vec![HleExport {
            name: "#1",
            address: GameInputCreate as *const () as usize,
        }],
    }
}

/// Host input: XInput pads, the keyboard while our process has focus.
#[cfg(windows)]
mod host {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, ReleaseCapture, SetCapture,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState,
        XInputSetState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, SetCursorPos,
    };

    use super::*;

    /// Asking XInput about an empty slot is slow; look again this often.
    const EMPTY_SLOT_RECHECK: Duration = Duration::from_secs(1);

    const BUTTONS: [(u16, u32); 14] = [
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
        (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
    ];

    /// Raw values, no dead zone: titles apply their own.
    pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        PadState {
            buttons: BUTTONS
                .iter()
                .filter(|(host, _)| pad.wButtons & host != 0)
                .fold(0, |all, (_, bit)| all | bit),
            left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
            right_trigger: f32::from(pad.bRightTrigger) / 255.0,
            left_x: stick(pad.sThumbLX),
            left_y: stick(pad.sThumbLY),
            right_x: stick(pad.sThumbRX),
            right_y: stick(pad.sThumbRY),
        }
    }

    #[derive(Default)]
    pub(super) struct Host {
        empty_until: [Option<Instant>; PADS],
        /// The cursor where the last poll found (or sprang) it, so this
        /// poll's motion is the pixels since then.
        cursor: Option<(i32, i32)>,
        /// Whether the Windows capture that Xwayland trades for a real
        /// pointer lock is ours right now.
        grabbed: bool,
        /// Capture attempts, so a failing cross-thread grab retries at
        /// about two a second instead of every poll.
        grab_tries: u32,
    }

    impl Host {
        /// Gives the cursor back: without the capture Wine drops the X
        /// grab, KWin lifts the lock, and the desktop owns its pointer
        /// again so menus and the rest of the desktop stay usable.
        fn drop_grab(&mut self) {
            if self.grabbed {
                // SAFETY: plain call; with no capture held it is a no-op.
                unsafe { ReleaseCapture() };
                self.grabbed = false;
                tracing::info!("mouse aim: released the pointer");
            }
            self.grab_tries = 0;
        }
    }

    fn key_state(vk: u8) -> KeyState {
        KeyState {
            // SAFETY: plain query.
            scan_code: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) },
            virtual_key: vk,
            // shortcut: no characters (code point 0); Grand Theft
            // Auto VI reads scan codes and virtual keys only.
            ..Default::default()
        }
    }

    impl Source for Host {
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            if self.empty_until[slot].is_some_and(|until| Instant::now() < until) {
                return None;
            }
            let mut state = XINPUT_STATE::default();
            // SAFETY: room for the state.
            if unsafe { XInputGetState(slot as u32, &mut state) } != 0 {
                self.empty_until[slot] = Some(Instant::now() + EMPTY_SLOT_RECHECK);
                return None;
            }
            self.empty_until[slot] = None;
            Some(convert(&state.Gamepad))
        }

        fn keys(&mut self) -> Vec<KeyState> {
            #[cfg(feature = "diagnostics")]
            let mut down = scripted();
            #[cfg(not(feature = "diagnostics"))]
            let mut down = Vec::new();
            if focused() {
                // Left/right modifier keys only, as devices report them; no
                // mouse buttons (below 0x08).
                let held: Vec<u8> = (0x08..=0xFE_u8)
                    .filter(|vk| !(0x10..=0x12).contains(vk) && !down.contains(vk))
                    // SAFETY: plain queries.
                    .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
                    .collect();
                down.extend(held);
            }
            down.into_iter().map(key_state).collect()
        }

        fn mouse(&mut self, aim: bool) -> MouseState {
            let mut m = MouseState::default();
            if !focused() {
                self.drop_grab();
                self.cursor = None;
                return m;
            }
            // The five buttons live below the keyboard scan's range, as
            // virtual keys the mapping holds directly.
            for vk in [0x01u8, 0x02, 0x04, 0x05, 0x06] {
                // SAFETY: plain queries.
                if unsafe { GetAsyncKeyState(i32::from(vk)) } < 0 {
                    m.buttons.push(vk);
                }
            }
            let mut pt = POINT { x: 0, y: 0 };
            // SAFETY: room for the point.
            if unsafe { GetCursorPos(&mut pt) } == 0 {
                self.cursor = None;
                return m;
            }
            if let Some((x, y)) = self.cursor {
                m.dx = (pt.x - x) as f32;
                m.dy = (pt.y - y) as f32;
            }
            // Aiming springs the cursor back to the window's centre after
            // every read: the motion arrives as a delta however far the
            // cursor had wandered, and a full lean never hits a screen
            // edge. Without aim the desktop keeps the cursor; we only
            // watch where it got to, so a menu click survives.
            // SAFETY: a plain query.
            let hwnd = unsafe { GetForegroundWindow() };
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let mut corner = POINT { x: 0, y: 0 };
            // SAFETY: plain queries; a dead window just fails them.
            let centred = aim
                && unsafe { GetClientRect(hwnd, &mut rc) } != 0
                && unsafe { ClientToScreen(hwnd, &mut corner) } != 0
                && unsafe { SetCursorPos(corner.x + rc.right / 2, corner.y + rc.bottom / 2) } != 0;
            // Wayland honors a cursor warp only behind a pointer lock,
            // and Xwayland asks for that lock only while an X client
            // holds the pointer: taking the Windows capture makes Wine
            // grab on X, KWin lock the pointer, and the spring-back
            // above move the motion stream instead of a shadow of it.
            if aim && !self.grabbed {
                self.grab_tries += 1;
                if self.grab_tries % 64 == 1 {
                    // SAFETY: a plain capture of the focused title
                    // window; a cross-thread refusal gives null back.
                    let got = unsafe { SetCapture(hwnd) };
                    self.grabbed = got as usize != 0;
                    tracing::info!(
                        grabbed = self.grabbed,
                        got = got as usize,
                        "mouse aim: capture attempt (X grab -> Wayland lock)"
                    );
                }
            } else if !aim {
                self.drop_grab();
            }
            self.cursor = if centred {
                Some((corner.x + rc.right / 2, corner.y + rc.bottom / 2))
            } else {
                Some((pt.x, pt.y))
            };
            m
        }

        #[cfg(any(test, feature = "diagnostics"))]
        fn scripted_keys(&mut self) -> Vec<KeyState> {
            #[cfg(feature = "diagnostics")]
            {
                scripted().into_iter().map(key_state).collect()
            }
            #[cfg(not(feature = "diagnostics"))]
            {
                Vec::new()
            }
        }

        fn rumble(&mut self, slot: usize, low: u16, high: u16) {
            let speeds = XINPUT_VIBRATION {
                wLeftMotorSpeed: low,
                wRightMotorSpeed: high,
            };
            // SAFETY: a valid vibration; an empty slot just fails.
            unsafe { XInputSetState(slot as u32, &speeds) };
        }
    }

    /// Debugging aid: `VICTORY_KEYS=<seconds>:<key>,...` holds each key for
    /// 0.2 s that long after input starts, with or without focus. A key is
    /// any name `keybinds.conf` takes; the live mapping decides which pad
    /// button it becomes.
    #[cfg(feature = "diagnostics")]
    fn scripted() -> Vec<u8> {
        static SCRIPT: LazyLock<(Instant, Vec<(Duration, u8)>)> = LazyLock::new(|| {
            let list = std::env::var("VICTORY_KEYS").unwrap_or_default();
            let keys = list.split(',').filter_map(|entry| {
                let (at, key) = entry.split_once(':')?;
                let vk = key_vk(key.trim())?;
                Some((
                    Duration::try_from_secs_f64(at.trim().parse().ok()?).ok()?,
                    vk,
                ))
            });
            (Instant::now(), keys.collect())
        });
        let (start, keys) = &*SCRIPT;
        let now = start.elapsed();
        keys.iter()
            .filter(|&&(at, _)| (at..at + Duration::from_millis(200)).contains(&now))
            .map(|&(_, vk)| vk)
            .collect()
    }

    /// The foreground window is one of ours (the title's or our fallback).
    fn focused() -> bool {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }

    #[test]
    fn host_pads_convert_to_console_pads() {
        let pad = XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_START | XINPUT_GAMEPAD_DPAD_LEFT,
            bLeftTrigger: 255,
            sThumbLX: -32768,
            sThumbLY: 32767,
            ..Default::default()
        };
        let state = convert(&pad);
        assert_eq!(state.buttons, A | MENU | LEFT);
        assert_eq!(
            (
                state.left_trigger,
                state.left_x,
                state.left_y,
                state.right_x
            ),
            (1.0, -1.0, 1.0, 0.0)
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::HleResolver;
    use crate::HostPolicy;
    use victory_loader::Provenance;
    use victory_pe::ImportSymbol;

    #[test]
    fn smoothing_defaults_are_the_binary_key() {
        // No smoothing: rise/fall zero, the chase returns the raw 0/1.
        let mut s = Smoother::default();
        let off = Smoothing::default();
        assert_eq!(s.step(true, 0, &off), 1.0);
        assert_eq!(s.step(false, 8_000, &off), 0.0);
        assert_eq!(s.step(true, 16_000, &off), 1.0);
    }

    #[test]
    fn a_half_duty_tap_settles_near_the_middle() {
        let sm = Smoothing {
            rise: 0.25,
            fall: 0.25,
            snap: 0.05,
        }; // the taps stay inside the margins
        let mut s = Smoother::default();
        // 4 Hz tapping, half duty: 125 ms down, 125 ms up, at 8 ms polls.
        let mut t = 0u64;
        for cycle in 0..400 {
            for _ in 0..16 {
                s.step(true, t, &sm);
                t += 8_000;
            }
            for _ in 0..16 {
                s.step(false, t, &sm);
                t += 8_000;
            }
            let _ = cycle;
        }
        // Sample the whole settling window and require it to hover around a half.
        let mut sum = 0.0f32;
        let mut n = 0;
        for _ in 0..200 {
            for _ in 0..16 {
                sum += s.step(true, t, &sm);
                n += 1;
                t += 8_000;
            }
            for _ in 0..16 {
                sum += s.step(false, t, &sm);
                n += 1;
                t += 8_000;
            }
        }
        let mean = sum / n as f32;
        assert!((0.40..=0.62).contains(&mean), "half-duty mean was {mean}");
    }

    #[test]
    fn a_long_press_snaps_full_and_release_falls() {
        let sm = Smoothing {
            rise: 0.4,
            fall: 0.2,
            snap: 0.5,
        };
        let mut s = Smoother::default();
        let mut t = 0u64;
        // Chase past the top clamp: it must complete to exactly 1.
        for _ in 0..100 {
            s.step(true, t, &sm);
            t += 8_000;
        }
        assert_eq!(s.step(true, t, &sm), 1.0);
        t += 8_000;
        // Release: with a 0.2 s fall it decays to rest inside ~1.3 s.
        let mut down = t;
        for _ in 0..160 {
            s.step(false, down, &sm);
            down += 8_000;
        }
        assert_eq!(s.value, 0.0, "trigger should have fallen to rest");
    }

    #[test]
    fn smoothing_conf_lines_parse() {
        // off / on / three numbers, and the two names.
        let (m, w) = Mapping::load("RTsmoothing = off\n");
        assert!(w.is_empty() && m.right_smooth == Smoothing::default());
        let (m, w) = Mapping::load("LTsmoothing = on\n");
        assert!(
            w.is_empty()
                && m.left_smooth
                    == Smoothing {
                        rise: 0.25,
                        fall: 0.4,
                        snap: 0.05
                    }
        );
        let (m, w) = Mapping::load("RTsmoothing = 100 200 80\n");
        assert!(
            w.is_empty()
                && m.right_smooth
                    == Smoothing {
                        rise: 0.1,
                        fall: 0.2,
                        snap: 0.8
                    }
        );
        let (m, w) = Mapping::load("RTsmoothing = nonsense\n");
        assert_eq!(w.len(), 1, "a bad triple warns");
        assert_eq!(
            m.right_smooth,
            Smoothing::default(),
            "and keeps the default"
        );
    }

    #[test]
    fn modifier_keys_bind_both_hands() {
        assert_eq!(key_vk("lshift"), Some(0xA0));
        assert_eq!(key_vk("RCTRL"), Some(0xA3));
        let (m, w) = Mapping::load("A = Shift\nB = LCtrl\n");
        assert!(w.is_empty(), "{w:?}");
        let lit = |bit: u32| {
            m.buttons.iter().filter(|(_, b)| *b == bit).map(|(k, _)| *k).collect::<Vec<_>>()
        };
        assert_eq!(lit(A), vec![0xA0, 0xA1], "a bare Shift names both hands");
        assert_eq!(lit(B), vec![0xA2], "and LCtrl the left one only");
    }

    #[test]
    fn an_azerty_layout_names_keys_by_their_letters() {
        let (m, w) = Mapping::load("LeftStickUp = Z\nLayout = azerty\n");
        assert!(w.is_empty(), "the layout line is read wherever it sits");
        assert_eq!(m.left_up, vec![b'W'], "the marked-Z key sits at the US W place");
        let (m, _w) = Mapping::load("Layout = fr\nLT = A\nRT = W\n");
        assert_eq!(m.left_trigger, vec![b'Q'], "marked A at the US Q place");
        assert_eq!(m.right_trigger, vec![b'Z'], "marked W at the US Z place");
        let (m, w) = Mapping::load("Layout = dvorak\n");
        assert_eq!(w.len(), 1, "an unknown layout warns");
        assert_eq!(m.left_up, vec![b'W'], "and the names keep their US places");
    }

    #[test]
    fn mouse_smoothing_spreads_without_losing() {
        let (m, w) = Mapping::load("MouseSmoothing = 40\n");
        assert!(w.is_empty() && m.mouse_smoothing == 40.0);
        // A flick of 100 counts in one poll: the trail delivers it over the
        // following polls, and all of it arrives.
        let mut d = MouseDrain::default();
        let (mut first, mut total) = (0.0f32, 0.0f32);
        for i in 0..30 {
            let (dx, _) = d.step(if i == 0 { 100.0 } else { 0.0 }, 0.0, i * 16_000, 40.0);
            if i == 0 {
                first = dx;
            }
            total += dx;
        }
        assert!(first < 60.0, "the flick does not land at once: {first}");
        assert!((total - 100.0).abs() < 1.0, "but all of it arrives: {total}");
    }

    #[derive(Default)]
    struct FakeHost {
        pads: [Option<PadState>; PADS],
        keys: Vec<KeyState>,
        mouse: MouseState,
        scripted: Vec<KeyState>,
        rumble: Vec<(usize, u16, u16)>,
    }

    struct Fake(Arc<Mutex<FakeHost>>);

    impl Source for Fake {
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            self.0.lock().unwrap().pads[slot]
        }
        fn keys(&mut self) -> Vec<KeyState> {
            self.0.lock().unwrap().keys.clone()
        }
        fn mouse(&mut self, aim: bool) -> MouseState {
            let mut m = self.0.lock().unwrap().mouse.clone();
            if !aim {
                m.dx = 0.0;
                m.dy = 0.0;
            }
            m
        }
        fn scripted_keys(&mut self) -> Vec<KeyState> {
            self.0.lock().unwrap().scripted.clone()
        }
        fn rumble(&mut self, slot: usize, low: u16, high: u16) {
            self.0.lock().unwrap().rumble.push((slot, low, high));
        }
    }

    fn fake() -> (&'static Hub, Arc<Mutex<FakeHost>>) {
        let host = Arc::new(Mutex::new(FakeHost::default()));
        let hub = Hub::new(Box::new(Fake(Arc::clone(&host))));
        hub.poll();
        (hub, host)
    }

    fn key(virtual_key: u8) -> KeyState {
        KeyState {
            scan_code: u32::from(virtual_key) + 0x100,
            virtual_key,
            ..Default::default()
        }
    }

    /// The stand-in pad with the mouse at rest: the keyboard-only view.
    fn stand_in(map: &Mapping, keys: &[KeyState]) -> PadState {
        fallback_with(map, keys, &MouseState::default())
    }

    #[test]
    fn key_names_parse_as_the_conf_spells_them() {
        assert_eq!(key_vk("w"), Some(b'W'));
        assert_eq!(key_vk("7"), Some(b'7'));
        assert_eq!(key_vk("Enter"), Some(0x0D));
        assert_eq!(key_vk("Backspace"), Some(0x08));
        assert_eq!(key_vk("Space"), Some(0x20));
        assert_eq!(key_vk("up"), Some(0x26));
        assert_eq!(key_vk("F1"), Some(0x70));
        assert_eq!(key_vk("F12"), Some(0x7B));
        assert_eq!(key_vk("F13"), None);
        assert_eq!(key_vk("nope"), None);
        // Mouse buttons join the names at their virtual-key codes.
        assert_eq!(key_vk("MouseLeft"), Some(0x01));
        assert_eq!(key_vk("mbutton2"), Some(0x02));
        assert_eq!(key_vk("MB3"), Some(0x04));
        assert_eq!(key_vk("mouseback"), Some(0x05));
        assert_eq!(key_vk("mouseforward"), Some(0x06));
    }

    #[test]
    fn conf_lines_override_defaults_and_nonsense_keeps_them() {
        let (map, warns) =
            Mapping::load("# mine\nA = K, L\nLeftStickUp = Up\nBogus = Z\nY = Wat\nRT =\n");
        // "Bogus" is no action, "Wat" is no key; both warn, nothing else.
        assert_eq!(warns.len(), 2, "{warns:?}");
        // A takes K and now; the default Enter binds nothing anymore.
        assert_eq!(stand_in(&map, &[key(b'K')]).buttons, A);
        assert_eq!(stand_in(&map, &[key(0x0D)]).buttons, 0);
        // An unmapped action keeps its default (Y is still the Y key).
        assert_eq!(stand_in(&map, &[key(b'Y')]).buttons, Y);
        // The stick took the arrow key; the trigger line unbound C.
        assert_eq!(stand_in(&map, &[key(0x26)]).left_y, 1.0);
        assert_eq!(stand_in(&map, &[key(b'W')]).left_y, 0.0);
        assert_eq!(stand_in(&map, &[key(b'C')]).right_trigger, 0.0);
        assert_eq!(stand_in(&map, &[key(b'Z')]).left_trigger, 1.0);
    }

    #[test]
    fn one_input_can_serve_several_actions_and_several_keys_one_action() {
        let (map, warns) = Mapping::load("A = K\nB = K\nLeftStickUp = W Up\n");
        assert!(warns.is_empty(), "{warns:?}");
        // One key, two actions: the pad lights both.
        assert_eq!(stand_in(&map, &[key(b'K')]).buttons, A | B);
        // One analog action, two keys: either drives it.
        assert_eq!(stand_in(&map, &[key(b'W')]).left_y, 1.0);
        assert_eq!(stand_in(&map, &[key(0x26)]).left_y, 1.0);
    }

    #[test]
    fn the_mouse_rides_the_right_stick_and_the_options_rule_it() {
        let map = Mapping::default(); // aim on, ten pixels to a full lean
        assert!(map.mouse_aim);
        assert_eq!(map.mouse_sensitivity, 0.1);
        // A drag right leans the stick right; up on screen is up on the pad.
        assert_eq!(
            fallback_with(
                &map,
                &[],
                &MouseState {
                    dx: 10.0,
                    ..Default::default()
                }
            )
            .right_x,
            1.0
        );
        assert_eq!(
            fallback_with(
                &map,
                &[],
                &MouseState {
                    dy: -5.0,
                    ..Default::default()
                }
            )
            .right_y,
            0.5
        );
        // Motion adds to the keys and clamps with them, never past a lean.
        assert_eq!(
            fallback_with(
                &map,
                &[key(b'L')],
                &MouseState {
                    dx: 50.0,
                    ..Default::default()
                }
            )
            .right_x,
            1.0
        );
        assert_eq!(
            fallback_with(
                &map,
                &[key(b'J')],
                &MouseState {
                    dx: 10.0,
                    ..Default::default()
                }
            )
            .right_x,
            0.0
        );
        // A mouse button lights every action wearing it, keys included.
        let (bound, warns) = Mapping::load("A = MouseLeft\nB = MouseLeft Space\n");
        assert!(warns.is_empty(), "{warns:?}");
        let click = MouseState {
            buttons: vec![0x01],
            ..Default::default()
        };
        assert_eq!(fallback_with(&bound, &[], &click).buttons, A | B);
        assert_eq!(stand_in(&bound, &[key(0x20)]).buttons, B);
        // And the options move or steady the aim.
        let (off, w1) = Mapping::load("Mouse = off\nMouseSensitivity = 0.25\n");
        let (slow, w2) = Mapping::load("MouseSensitivity = 0.25\n");
        assert!(w1.is_empty() && w2.is_empty(), "{w1:?} {w2:?}");
        assert_eq!(
            fallback_with(
                &off,
                &[],
                &MouseState {
                    dx: 40.0,
                    ..Default::default()
                }
            )
            .right_x,
            0.0
        );
        assert_eq!(
            fallback_with(
                &slow,
                &[],
                &MouseState {
                    dx: 2.0,
                    ..Default::default()
                }
            )
            .right_x,
            0.5
        );
        // Junk warns and the default stands.
        let (junk, w3) = Mapping::load("Mouse = maybe\nMouseSensitivity = 40\n");
        assert_eq!(w3.len(), 2, "{w3:?}");
        assert!(junk.mouse_aim && junk.mouse_sensitivity == 0.1);
    }

    #[test]
    fn the_conf_reloads_when_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("victory-keybinds-{}", std::process::id()));
        let path = dir.join("keybinds.conf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "A = K\n").unwrap();
        let mut live = Live {
            path: Some(path.clone()),
            mapping: Mapping::default(),
            mtime: None,
            checked: None,
        };
        let at = Instant::now();
        assert_eq!(stand_in(live.get(at), &[key(b'K')]).buttons, A);
        assert_eq!(stand_in(live.get(at), &[key(0x0D)]).buttons, 0);
        std::fs::write(&path, "A = L\n").unwrap();
        // Two writes this close can share a modification time (Windows
        // runners): the second is dated a second later, as an edit would be.
        let first = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(first + std::time::Duration::from_secs(1))
            .unwrap();
        // inside the recheck second, the file is not looked at again
        assert_eq!(stand_in(live.get(at), &[key(b'K')]).buttons, A);
        // past it, the new file is in effect
        let later = at + RECHECK * 2;
        assert_eq!(stand_in(live.get(later), &[key(b'L')]).buttons, A);
        assert_eq!(stand_in(live.get(later), &[key(b'K')]).buttons, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The shipped example must stay spellable by the parser: a rename of
    /// some action that skipped the example would otherwise teach users a
    /// format that warns on every line.
    #[test]
    fn the_example_conf_parses_clean() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../keybinds.example.conf");
        let text = std::fs::read_to_string(path).expect("the example conf ships with the repo");
        let (map, warns) = Mapping::load(&text);
        assert!(warns.is_empty(), "example conf warns: {warns:?}");
        // The full stand-in pad: 14 button bindings and every analog bound.
        assert_eq!(map.buttons.len(), 14);
        assert_eq!(map.left_up, [b'W']);
        assert_eq!(map.right_trigger, [b'C']);
        assert!(map.mouse_aim);
    }

    #[test]
    fn mouse_motion_feeds_the_stand_in_pad_through_the_hub() {
        let (hub, host) = fake();
        let log = Log::default();
        register(hub, GAMEPAD_KIND, 2, &log);
        host.lock().unwrap().mouse = MouseState {
            dx: 2.0,
            buttons: vec![0x01],
            ..Default::default()
        };
        hub.poll();
        let r = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        let state = pad(r);
        release(r);
        // The default mapping aims with motion (0.1 per pixel) but binds no
        // button to the left click, so the stick moves and buttons stay dark.
        assert_eq!(state.right_x, 0.2);
        assert_eq!(state.buttons, 0);
    }

    fn slot<F: Copy, T>(object: *const T, offset: usize) -> F {
        // SAFETY: our objects start with their table, which has the slot.
        let f = unsafe { *(*(object as *const *const *const ())).add(offset / 8) };
        // SAFETY: the caller names the slot's signature.
        unsafe { std::mem::transmute_copy(&f) }
    }

    /// Device callbacks seen: device index, current and previous status.
    type Log = Mutex<Vec<(usize, u32, u32)>>;

    extern "system" fn record(
        _token: u64,
        context: *mut c_void,
        device: *const Device,
        _timestamp: u64,
        current: u32,
        previous: u32,
    ) {
        // SAFETY: the test passes its log and one of the hub's devices.
        let (log, index) = unsafe { (&*(context as *const Log), (*device).index) };
        log.lock().unwrap().push((index, current, previous));
    }

    fn register(hub: &Hub, kind: u32, enumeration: u32, log: &Log) -> u64 {
        type Register = extern "system" fn(
            This,
            *const Device,
            u32,
            u32,
            u32,
            *mut c_void,
            Option<DeviceCallback>,
            *mut u64,
        ) -> HRESULT;
        let mut token = 0;
        let context = log as *const Log as *mut c_void;
        let register = slot::<Register, _>(&hub.object, 0x48);
        let hr = register(
            &hub.object,
            std::ptr::null(),
            kind,
            1,
            enumeration,
            context,
            Some(record),
            &mut token,
        );
        assert_eq!(hr, S_OK);
        assert_ne!(token, 0);
        token
    }

    fn result(hr: HRESULT, out: *const c_void) -> Result<*const Reading, HRESULT> {
        if hr == S_OK {
            Ok(out.cast())
        } else {
            assert!(out.is_null());
            Err(hr)
        }
    }

    fn current(hub: &Hub, kind: u32, device: usize) -> Result<*const Reading, HRESULT> {
        type Current = extern "system" fn(This, u32, *const Device, Out) -> HRESULT;
        let mut out = std::ptr::null();
        let hr = slot::<Current, _>(&hub.object, 0x20)(
            &hub.object,
            kind,
            &hub.devices[device],
            &mut out,
        );
        result(hr, out)
    }

    fn walk(hub: &Hub, offset: usize, from: *const Reading) -> Result<*const Reading, HRESULT> {
        type Walk = extern "system" fn(This, *const Reading, u32, *const Device, Out) -> HRESULT;
        let mut out = std::ptr::null();
        let device = reading(from).device;
        let hr =
            slot::<Walk, _>(&hub.object, offset)(&hub.object, from, GAMEPAD_KIND, device, &mut out);
        result(hr, out)
    }

    fn pad(reading: *const Reading) -> PadState {
        let mut state = PadState::default();
        let get =
            slot::<extern "system" fn(*const Reading, *mut PadState) -> bool, _>(reading, 0xb0);
        assert!(get(reading, &mut state));
        state
    }

    fn stamp(reading: *const Reading) -> (u64, u64) {
        let time = slot::<extern "system" fn(*const Reading) -> u64, _>(reading, 0x28);
        let sequence = slot::<extern "system" fn(*const Reading, u32) -> u64, _>(reading, 0x20);
        (time(reading), sequence(reading, GAMEPAD_KIND))
    }

    fn release(reading: *const Reading) {
        slot::<extern "system" fn(*const Reading) -> u32, _>(reading, 0x10)(reading);
    }

    #[test]
    fn ordinal_one_resolves_to_create() {
        let r = HleResolver::new(HostPolicy::none());
        assert_eq!(
            r.classify("GameInput.dll", &ImportSymbol::Ordinal(1)),
            Some(Provenance::Hle)
        );
        assert_eq!(r.classify("GameInput.dll", &ImportSymbol::Ordinal(2)), None);
    }

    #[test]
    fn pads_connect_report_and_disconnect() {
        let (hub, host) = fake();
        let log = Log::default();
        register(hub, GAMEPAD_KIND, 2, &log);
        // Blocking enumeration ran before registration returned: with no
        // host pad the keyboard's stand-in is the only one.
        assert_eq!(*log.lock().unwrap(), [(FALLBACK, STATUS_CONNECTED, 0)]);

        host.lock().unwrap().pads[1] = Some(PadState {
            buttons: A,
            left_x: 0.5,
            ..Default::default()
        });
        hub.poll();
        assert_eq!(
            log.lock().unwrap()[1..],
            [(1, STATUS_CONNECTED, 0), (FALLBACK, 0, STATUS_CONNECTED)]
        );

        let first = current(hub, GAMEPAD_KIND, 1).unwrap();
        assert_eq!(pad(first).buttons, A);
        assert_eq!(pad(first).left_x, 0.5);
        // No change, no new reading.
        hub.poll();
        let again = current(hub, GAMEPAD_KIND, 1).unwrap();
        assert_eq!(again, first);
        release(again);

        std::thread::sleep(Duration::from_millis(2));
        host.lock().unwrap().pads[1].as_mut().unwrap().buttons = B;
        hub.poll();
        let second = current(hub, GAMEPAD_KIND, 1).unwrap();
        assert_eq!(pad(second).buttons, B);
        let (t1, s1) = stamp(first);
        let (t2, s2) = stamp(second);
        assert!(t2 > t1 && s2 == s1 + 1);
        assert!(t2 <= now());

        // The title's edge check: previous of current, and back again.
        assert_eq!(walk(hub, 0x30, second), Ok(first));
        assert_eq!(walk(hub, 0x28, first), Ok(second));
        assert_eq!(walk(hub, 0x28, second), Err(READING_NOT_FOUND));
        assert_eq!(walk(hub, 0x30, first), Err(READING_NOT_FOUND));
        for r in [first, first, second, second] {
            release(r);
        }

        host.lock().unwrap().pads[1] = None;
        hub.poll();
        assert_eq!(
            log.lock().unwrap()[3..],
            [(1, 0, STATUS_CONNECTED), (FALLBACK, STATUS_CONNECTED, 0)]
        );
        assert_eq!(current(hub, GAMEPAD_KIND, 1), Err(DEVICE_DISCONNECTED));
        // The stand-in is back, at rest.
        let rest = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        assert_eq!(pad(rest), PadState::default());
        release(rest);
    }

    #[test]
    fn with_no_device_readings_are_walked_across_devices_in_time_order() {
        type Walk = extern "system" fn(This, *const Reading, u32, *const Device, Out) -> HRESULT;
        let any = |hub: &Hub, offset, from, kind| {
            let mut out = std::ptr::null();
            let walk = slot::<Walk, _>(&hub.object, offset);
            result(
                walk(&hub.object, from, kind, std::ptr::null(), &mut out),
                out,
            )
        };
        let both = GAMEPAD_KIND | KEYBOARD_KIND;
        let tick = || std::thread::sleep(Duration::from_millis(2));
        let (hub, host) = fake();
        // The first poll: the stand-in pad and the keyboard, at one time.
        let stand_in = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        let no_keys = current(hub, KEYBOARD_KIND, KEYBOARD).unwrap();
        tick();
        host.lock().unwrap().pads[1] = Some(PadState {
            buttons: A,
            ..Default::default()
        });
        hub.poll();
        let pad_a = current(hub, GAMEPAD_KIND, 1).unwrap();
        tick();
        host.lock().unwrap().keys = vec![key(b'W')];
        hub.poll();
        let w = current(hub, KEYBOARD_KIND, KEYBOARD).unwrap();
        tick();
        host.lock().unwrap().pads[1].as_mut().unwrap().buttons = B;
        hub.poll();
        let pad_b = current(hub, GAMEPAD_KIND, 1).unwrap();

        let order = [stand_in, no_keys, pad_a, w, pad_b];
        for pair in order.windows(2) {
            assert_eq!(any(hub, 0x28, pair[0], both), Ok(pair[1]));
            assert_eq!(any(hub, 0x30, pair[1], both), Ok(pair[0]));
        }
        assert_eq!(any(hub, 0x30, stand_in, both), Err(READING_NOT_FOUND));
        assert_eq!(any(hub, 0x28, pad_b, both), Err(READING_NOT_FOUND));
        // Only gamepads: the keyboard's readings are skipped.
        assert_eq!(any(hub, 0x28, stand_in, GAMEPAD_KIND), Ok(pad_a));
        assert_eq!(any(hub, 0x28, pad_a, GAMEPAD_KIND), Ok(pad_b));
        assert_eq!(any(hub, 0x30, pad_a, GAMEPAD_KIND), Ok(stand_in));
        // Naming the device keeps the walk on it.
        assert_eq!(walk(hub, 0x30, pad_a), Err(READING_NOT_FOUND));
        for r in order {
            release(r);
        }
    }

    #[test]
    fn keys_feed_the_keyboard_and_the_stand_in_pad() {
        let (hub, host) = fake();
        let log = Log::default();
        register(hub, KEYBOARD_KIND, 2, &log);
        assert_eq!(*log.lock().unwrap(), [(KEYBOARD, STATUS_CONNECTED, 0)]);

        let keys = vec![key(b'W'), key(0x0D), key(b'L'), key(b'C')];
        host.lock().unwrap().keys = keys.clone();
        hub.poll();
        let r = current(hub, KEYBOARD_KIND, KEYBOARD).unwrap();
        let count = slot::<extern "system" fn(*const Reading) -> u32, _>(r, 0x70);
        let state =
            slot::<extern "system" fn(*const Reading, u32, *mut KeyState) -> u32, _>(r, 0x78);
        assert_eq!(count(r), 4);
        let mut got = [KeyState::default(); 8];
        assert_eq!(state(r, 8, got.as_mut_ptr()), 4);
        assert_eq!(got[..4], keys[..]);
        release(r);

        let r = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        assert_eq!(
            pad(r),
            PadState {
                buttons: A,
                left_y: 1.0,
                right_x: 1.0,
                right_trigger: 1.0,
                ..Default::default()
            }
        );
        release(r);
        // A keyboard reading is no gamepad reading.
        assert_eq!(current(hub, GAMEPAD_KIND, KEYBOARD), Err(READING_NOT_FOUND));
    }

    #[test]
    fn async_enumeration_waits_for_the_poll_and_unregistering_stops_callbacks() {
        let (hub, host) = fake();
        let log = Log::default();
        let token = register(hub, GAMEPAD_KIND, ASYNC_ENUMERATION, &log);
        assert!(log.lock().unwrap().is_empty());
        hub.poll();
        assert_eq!(*log.lock().unwrap(), [(FALLBACK, STATUS_CONNECTED, 0)]);

        let unregister = slot::<extern "system" fn(This, u64, u64) -> bool, _>(&hub.object, 0x68);
        assert!(unregister(&hub.object, token, 5000));
        host.lock().unwrap().pads[0] = Some(PadState {
            buttons: A,
            ..Default::default()
        });
        hub.poll();
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn unregistering_waits_for_a_running_callback() {
        use std::sync::atomic::AtomicBool;
        static INSIDE: AtomicBool = AtomicBool::new(false);
        static LEAVE: AtomicBool = AtomicBool::new(false);
        static FROM_INSIDE: AtomicU32 = AtomicU32::new(0);
        extern "system" fn slow(
            token: u64,
            context: *mut c_void,
            _: *const Device,
            _: u64,
            _: u32,
            _: u32,
        ) {
            // From inside its own callback, unregistering fails at once.
            let unregister = slot::<extern "system" fn(This, u64, u64) -> bool, _>(context, 0x68);
            if !unregister(context.cast(), token, 0) {
                FROM_INSIDE.fetch_add(1, Ordering::SeqCst);
            }
            INSIDE.store(true, Ordering::SeqCst);
            while !LEAVE.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let (hub, host) = fake();
        type Register = extern "system" fn(
            This,
            *const Device,
            u32,
            u32,
            u32,
            *mut c_void,
            Option<DeviceCallback>,
            *mut u64,
        ) -> HRESULT;
        let register = slot::<Register, _>(&hub.object, 0x48);
        let mut token = 0;
        let context = (&raw const hub.object).cast_mut().cast();
        assert_eq!(
            register(
                &hub.object,
                std::ptr::null(),
                GAMEPAD_KIND,
                1,
                0,
                context,
                Some(slow),
                &mut token
            ),
            S_OK
        );
        host.lock().unwrap().pads[1] = Some(PadState {
            buttons: A,
            ..Default::default()
        });
        let poller = std::thread::spawn(|| hub.poll());
        while !INSIDE.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let unregister = slot::<extern "system" fn(This, u64, u64) -> bool, _>(&hub.object, 0x68);
        assert!(
            !unregister(&hub.object, token, 5000),
            "times out while it runs"
        );
        let leave = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            LEAVE.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        assert!(unregister(&hub.object, token, u64::MAX), "waits for it");
        assert!(start.elapsed() >= Duration::from_millis(40));
        assert_eq!(FROM_INSIDE.load(Ordering::SeqCst), 1);
        poller.join().unwrap();
        leave.join().unwrap();
    }

    #[test]
    fn devices_are_found_by_id_and_rumble_reaches_the_host() {
        let (hub, host) = fake();
        host.lock().unwrap().pads[2] = Some(PadState::default());
        hub.poll();
        let device = &hub.devices[2] as *const Device;
        let info = slot::<extern "system" fn(*const Device) -> *const u8, _>(device, 0x18);
        // SAFETY: the info has the id at +0x20.
        let id = unsafe { *(info(device).add(0x20) as *const [u8; 32]) };
        assert_ne!(id, [0; 32]);

        type Find = extern "system" fn(This, *const [u8; 32], Out) -> HRESULT;
        let find = slot::<Find, _>(&hub.object, 0x80);
        let mut out = std::ptr::null();
        assert_eq!(find(&hub.object, &id, &mut out), S_OK);
        assert_eq!(out, device.cast());
        assert_eq!(find(&hub.object, &[1; 32], &mut out), DEVICE_NOT_FOUND);
        assert!(out.is_null());

        type Rumble = extern "system" fn(*const Device, *const [f32; 4]);
        let rumble = slot::<Rumble, _>(device, 0x50);
        rumble(device, &[0.5, 1.0, 1.0, 1.0]);
        rumble(&hub.devices[FALLBACK], &[1.0; 4]);
        rumble(device, std::ptr::null());
        assert_eq!(host.lock().unwrap().rumble, [(2, 32767, 65535), (2, 0, 0)]);
    }

    #[test]
    fn scripted_keys_merge_into_connected_host_pad() {
        let (hub, host) = fake();
        let physical = PadState {
            buttons: B,
            left_x: -0.5,
            ..Default::default()
        };
        {
            let mut h = host.lock().unwrap();
            h.pads[1] = Some(physical);
            h.scripted = vec![key(0x0D), key(b'W'), key(b'C')];
        }
        hub.poll();

        assert_eq!(
            current(hub, GAMEPAD_KIND, FALLBACK),
            Err(DEVICE_DISCONNECTED)
        );
        let r = current(hub, GAMEPAD_KIND, 1).unwrap();
        assert_eq!(
            pad(r),
            PadState {
                buttons: B | A,
                left_x: -0.5,
                left_y: 1.0,
                right_trigger: 1.0,
                ..Default::default()
            }
        );
        release(r);

        host.lock().unwrap().scripted.clear();
        hub.poll();
        let r = current(hub, GAMEPAD_KIND, 1).unwrap();
        assert_eq!(pad(r), physical);
        release(r);
    }

    #[test]
    fn switched_off_receiver_does_not_hide_the_keyboard_stand_in() {
        let (hub, host) = fake();
        let log = Log::default();
        register(hub, GAMEPAD_KIND, 2, &log);
        assert_eq!(*log.lock().unwrap(), [(FALLBACK, STATUS_CONNECTED, 0)]);

        // A receiver answering with an all-zero state while its pad is off
        // stays disconnected and leaves the keyboard stand-in active.
        host.lock().unwrap().pads[0] = Some(PadState::default());
        hub.poll();
        assert_eq!(log.lock().unwrap().len(), 1);
        assert_eq!(current(hub, GAMEPAD_KIND, 0), Err(DEVICE_DISCONNECTED));

        host.lock().unwrap().keys = vec![key(0x0D), key(b'W')];
        hub.poll();
        let stand_in = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        assert_eq!(
            pad(stand_in),
            PadState {
                buttons: A,
                left_y: 1.0,
                ..Default::default()
            }
        );
        release(stand_in);

        // Scripted diagnostic keys drive the stand-in without latching the
        // idle receiver slot as an active physical controller.
        {
            let mut h = host.lock().unwrap();
            h.keys.clear();
            h.scripted = vec![key(b'X')];
        }
        hub.poll();
        assert_eq!(current(hub, GAMEPAD_KIND, 0), Err(DEVICE_DISCONNECTED));
        let scripted_r = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        assert_eq!(pad(scripted_r).buttons, X);
        release(scripted_r);

        host.lock().unwrap().scripted.clear();
        hub.poll();
        let rest = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        assert_eq!(pad(rest), PadState::default());
        release(rest);

        // Turning the pad on and pressing a button connects slot 0, drops the
        // stand-in, and preserves that first press as the current reading.
        host.lock().unwrap().pads[0] = Some(PadState {
            buttons: B,
            ..Default::default()
        });
        hub.poll();
        assert_eq!(
            log.lock().unwrap()[1..],
            [(0, STATUS_CONNECTED, 0), (FALLBACK, 0, STATUS_CONNECTED)]
        );
        assert_eq!(
            current(hub, GAMEPAD_KIND, FALLBACK),
            Err(DEVICE_DISCONNECTED)
        );
        let first = current(hub, GAMEPAD_KIND, 0).unwrap();
        assert_eq!(pad(first).buttons, B);
        release(first);

        // Releasing the button back to rest keeps slot 0 connected.
        host.lock().unwrap().pads[0] = Some(PadState::default());
        hub.poll();
        let idle = current(hub, GAMEPAD_KIND, 0).unwrap();
        assert_eq!(pad(idle), PadState::default());
        release(idle);

        // Unplugging clears `seen_input` so a later neutral receiver on the
        // same slot does not take the stand-in away again.
        host.lock().unwrap().pads[0] = None;
        hub.poll();
        assert_eq!(current(hub, GAMEPAD_KIND, 0), Err(DEVICE_DISCONNECTED));

        {
            let mut h = host.lock().unwrap();
            h.pads[0] = Some(PadState::default());
            h.keys = vec![key(0x0D)];
        }
        hub.poll();
        assert_eq!(current(hub, GAMEPAD_KIND, 0), Err(DEVICE_DISCONNECTED));
        let back = current(hub, GAMEPAD_KIND, FALLBACK).unwrap();
        assert_eq!(pad(back).buttons, A);
        release(back);
    }
}
