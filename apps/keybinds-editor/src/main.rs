//! The `keybinds.conf` editor: the pad picture with a clickable box per
//! action, wired to its dot by a gray line, over a generated VI dusk
//! backdrop. Click a box to listen: keys add to its line, a click on the
//! box binds that mouse button, Delete unbinds, Esc ends. A key held down
//! lights every action wearing it for exactly as long as it stays down,
//! so several keys down light several boxes at once. The cursor on the
//! right stick's dots is the mouse aiming like I/J/K/L do. Native Rust
//! (eframe/egui), same on Windows as here, with its own title bar.

mod conf;

use std::path::PathBuf;

use conf::ACTIONS;
use egui::{
    Align, Align2, Color32, FontData, FontFamily, FontId, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, pos2,
};

/// The box size and the two columns it stacks in, twelve each.
const CHIP_W: f32 = 200.0;
const CHIP_H: f32 = 34.0;
const GAP: f32 = 8.0;
/// The air between a row and the pad's picture.
const ROW_PAD: f32 = 10.0;
/// The corner every box and button is drawn with.
const ROUND: f32 = 11.0;

/// The repo's `keybinds.conf`: the one beside `keybinds.example.conf`, found
/// by walking up from wherever the editor was started. Everything keybinds
/// lives inside the VIctory-linux folder; a plain `keybinds.conf` relative
/// path would drop one in `apps/keybinds-editor/` when run from there.
fn repo_conf() -> PathBuf {
    let mut dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if dir.join("keybinds.example.conf").is_file() {
            return dir.join("keybinds.conf");
        }
        if !dir.pop() {
            return PathBuf::from("keybinds.conf");
        }
    }
}

// The VI coat: the generated dusk behind everything; the neons are only
// ever states of the tool, never decoration.
const BG: Color32 = Color32::from_rgb(11, 8, 20);
const INK: Color32 = Color32::from_rgb(244, 238, 250);
const DIM: Color32 = Color32::from_rgb(150, 140, 172);
const PINK: Color32 = Color32::from_rgb(255, 64, 129);
const CYAN: Color32 = Color32::from_rgb(64, 224, 208);
const GOLD: Color32 = Color32::from_rgb(255, 200, 92);
/// Boxes: pure black, fully opaque, a thick edge a shade above it.
const CHIP: Color32 = Color32::BLACK;
const CHIP_HI: Color32 = Color32::from_rgb(20, 20, 26);
const CHIP_LIT: Color32 = Color32::from_rgb(30, 30, 38);
const EDGE: Color32 = Color32::from_rgb(58, 58, 68);
const EDGE_HI: Color32 = Color32::from_rgb(96, 96, 110);

/// The right stick's directions: the IJKL keys, and where the mouse rides.
const RIGHT_STICK: [&str; 4] = [
    "RightStickUp",
    "RightStickDown",
    "RightStickLeft",
    "RightStickRight",
];

/// The system's UI sans, from the paths each OS keeps it at. Every
/// candidate is tried on every OS: a missing file is a silent no, so one
/// list serves Windows, Linux and macOS alike. None falls back to egui's
/// embedded font, which is free and ships with the binary anyway.
fn ui_font() -> Option<FontData> {
    const CANDIDATES: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/Inter-Regular.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
    ];
    CANDIDATES
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .map(FontData::from_owned)
}

struct Editor {
    path: PathBuf,
    text: String,
    texture: TextureHandle,
    /// The dusk behind everything, drawn on the background layer.
    bg_tex: TextureHandle,
    /// The box listening for input, if any.
    selected: Option<&'static str>,
    /// The keys held down right now; every action wearing one lights.
    held: Vec<&'static str>,
    /// The modifier state of the last frame, so a bare press is noticed.
    mods: egui::Modifiers,
    /// Until this time, a click is the press that bound a mouse button and
    /// must not also toggle or drop the selection.
    just_bound: f64,
    /// The control whose smoothing window stands open: "LT", "RT" or
    /// "Mouse". The first two chase a pressed key; the mouse's window
    /// watches the pointer's own motion instead.
    smooth_open: Option<&'static str>,
    /// The mouse tester's trailing point, in the box's 0..1 fractions.
    mt_pos: egui::Pos2,
    /// The trail's last few points, drawn as a fading tail.
    mt_hist: Vec<egui::Pos2>,
    /// The window's own chase, run live so the point climbs with the key.
    sm_value: f32,
    sm_last: f64,
    /// Whether the open window has been centered yet: once per opening,
    /// so the desktop's own move of the window is never fought.
    sm_centered: bool,
    /// A bound trigger key held down while the window itself had focus.
    sm_down: bool,
}

impl Editor {
    fn new(cc: &eframe::CreationContext<'_>) -> Editor {
        let png = include_bytes!("../assets/controller.png");
        let decoded = image::load_from_memory(png)
            .expect("the shipped picture decodes")
            .to_rgba8();
        let (w, h) = decoded.dimensions();
        let color =
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], decoded.as_raw());
        let texture = cc
            .egui_ctx
            .load_texture("controller", color, TextureOptions::default());
        let dusk = include_bytes!("../assets/background.png");
        let bg_decoded = image::load_from_memory(dusk)
            .expect("the shipped backdrop decodes")
            .to_rgba8();
        let (bw, bh) = bg_decoded.dimensions();
        let bg_color = egui::ColorImage::from_rgba_unmultiplied(
            [bw as usize, bh as usize],
            bg_decoded.as_raw(),
        );
        let bg_tex = cc
            .egui_ctx
            .load_texture("background", bg_color, TextureOptions::LINEAR);

        if let Some(font) = ui_font() {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("ui".to_owned(), std::sync::Arc::new(font));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "ui".to_owned());
            cc.egui_ctx.set_fonts(fonts);
        }
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = BG;
        visuals.extreme_bg_color = Color32::from_rgb(8, 5, 16);
        visuals.faint_bg_color = CHIP;
        cc.egui_ctx.set_visuals(visuals);

        let path = std::env::args()
            .nth(1)
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("VICTORY_KEYBINDS").map(PathBuf::from))
            .unwrap_or_else(repo_conf);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| include_str!("../../../keybinds.example.conf").to_owned());
        Editor {
            path,
            text,
            texture,
            bg_tex,
            selected: None,
            held: Vec::new(),
            mods: egui::Modifiers::NONE,
            just_bound: 0.0,
            smooth_open: None,
            sm_value: 0.0,
            sm_last: 0.0,
            sm_centered: false,
            sm_down: false,
            mt_pos: pos2(0.5, 0.5),
            mt_hist: Vec::new(),
        }
    }

    /// The dot an action's line ends at, in panel space.
    fn anchor(image: Rect, scale: f32, action: &str) -> Pos2 {
        let (x, y) = ACTIONS
            .iter()
            .find(|(a, _)| *a == action)
            .map_or((627.0, 627.0), |(_, p)| *p);
        pos2(image.min.x + x * scale, image.min.y + y * scale)
    }

    /// The boxes for this frame: name, rectangle, dot.
    fn chips(panel: Rect, image: Rect, scale: f32) -> Vec<(&'static str, Rect, Pos2)> {
        let mut out = Vec::with_capacity(ACTIONS.len());
        // The rows: boxes share the panel's width, in their dots' order.
        for (names, top) in [
            (&TOP_ROW[..], panel.min.y + ROW_PAD),
            (&BOTTOM_ROW[..], panel.max.y - CHIP_H - ROW_PAD),
        ] {
            let n = names.len() as f32;
            let w = ((panel.width() - 24.0 - (n - 1.0) * GAP) / n).min(CHIP_W);
            let total = n * w + (n - 1.0) * GAP;
            let mut x = panel.center().x - total / 2.0;
            for name in names {
                let r = Rect::from_min_max(pos2(x, top), pos2(x + w, top + CHIP_H));
                out.push((*name, r, Self::anchor(image, scale, name)));
                x += w + GAP;
            }
        }
        // The columns: five boxes, centered beside the pad.
        let top0 = image.center().y - (5.0 * (CHIP_H + GAP) - GAP) / 2.0;
        for (names, x) in [
            (&LEFT_COLUMN[..], panel.min.x + 12.0),
            (&RIGHT_COLUMN[..], panel.max.x - 12.0 - CHIP_W),
        ] {
            for (row, name) in names.iter().enumerate() {
                let top = top0 + row as f32 * (CHIP_H + GAP);
                let r = Rect::from_min_max(pos2(x, top), pos2(x + CHIP_W, top + CHIP_H));
                out.push((*name, r, Self::anchor(image, scale, name)));
            }
        }
        out
    }

    fn aim_on(&self) -> bool {
        conf::option(&self.text, "Mouse").is_none_or(|v| v != "off")
    }

    fn sensitivity(&self) -> f32 {
        conf::option(&self.text, "MouseSensitivity")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.1)
    }

    /// The mouse trail's chase, `MouseSmoothing` in milliseconds.
    fn mouse_smoothing(&self) -> f32 {
        conf::option(&self.text, "MouseSmoothing")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0)
    }

    /// The key becomes the action's whole binding: the chip shows one
    /// key, set the moment it is pressed, replacing whatever was
    /// there. The file's shape still allows several keys per button,
    /// but the editor never piles them up unseen.
    fn set_key(&mut self, action: &'static str, key: &str) {
        conf::set_binding(&mut self.text, action, &[key]);
        self.write();
    }

    fn unbind(&mut self, action: &'static str, keep_listening: bool) {
        conf::set_binding(&mut self.text, action, &[]);
        self.write();
        self.selected = keep_listening.then_some(action);
    }

    fn write(&mut self) {
        if let Err(e) = conf::save(&self.path, &self.text) {
            eprintln!("could not write {}: {e}", self.path.display());
        }
    }

    /// The smoothing companion: a native window, centered once on the
    /// screen and kept above the editor, moved and closed by the
    /// desktop's own decorations. The point rides the preview curve at
    /// the live value, the numbers wear the editor's chips, and every
    /// move writes the file at once. A backend that cannot host a
    /// second window floats the same panel inside the first.
    fn smoothing_window(&mut self, ctx: &egui::Context, action: &'static str) {
        let closed = ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(("smoothing", action)),
            egui::ViewportBuilder::default()
                .with_title(format!("{action} smoothing"))
                .with_inner_size([460.0, 380.0])
                .with_min_inner_size([380.0, 320.0])
                .with_always_on_top(),
            |c, class| {
                let quit = c.input(|i| i.viewport().close_requested());
                if class == egui::ViewportClass::Embedded {
                    egui::Window::new(format!("{action} smoothing")).show(c, |ui| {
                        self.smooth_ui(ui, action);
                    });
                } else {
                    egui::CentralPanel::default().show(c, |ui| self.smooth_ui(ui, action));
                    if !self.sm_centered {
                        // Once, and only once the monitor is known:
                        // centering again would fight the user's own
                        // moves of the window.
                        if let Some(cmd) = egui::ViewportCommand::center_on_screen(c) {
                            self.sm_centered = true;
                            c.send_viewport_cmd(cmd);
                        } else {
                            c.request_repaint_after(std::time::Duration::from_millis(60));
                        }
                    }
                }
                quit
            },
        );
        if closed {
            self.smooth_open = None;
        }
    }

    /// One chip in the editor's own shape: black pill, soft edge, the
    /// name left in ink, the value right in mono gold, brighter while
    /// the pointer rests on it.
    fn paint_chip(
        painter: &egui::Painter,
        rect: Rect,
        hovered: bool,
        label: &str,
        value: &str,
        value_color: Color32,
    ) {
        let fill = if hovered { CHIP_HI } else { CHIP };
        let edge = if hovered { EDGE_HI } else { EDGE };
        painter.rect_filled(rect, ROUND, fill);
        painter.rect_stroke(rect, ROUND, Stroke::new(2.0_f32, edge), StrokeKind::Inside);
        painter.text(
            pos2(rect.min.x + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            INK,
        );
        painter.text(
            pos2(rect.max.x - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            value,
            FontId::monospace(12.5),
            value_color,
        );
    }

    /// The window's body: keys watched, the chase stepped with exactly
    /// the game's math, the preview curve and the chips drawn around it.
    fn smooth_ui(&mut self, ui: &mut egui::Ui, action: &'static str) {
        let c = ui.ctx().clone();
        let now = c.input(|i| i.time);

        // The mouse has no press to watch: its tester rides the pointer.
        if action == "Mouse" {
            self.mouse_ui(ui);
            return;
        }

        // The trigger is lit when a bound key is held in either window.
        let bound = conf::bound_keys(&self.text, action);
        for (name, down) in c.input(|i| {
            i.events
                .iter()
                .filter_map(|e| {
                    if let e @ egui::Event::Key { pressed, .. } = e {
                        event_name(e)
                            .map(|n| (conf::marked(conf::is_azerty(&self.text), n), *pressed))
                    } else {
                        None
                    }
                })
                .collect::<Vec<(&'static str, bool)>>()
        }) {
            if bound.iter().any(|b| b.eq_ignore_ascii_case(name)) {
                self.sm_down = down;
            }
        }
        if !c.input(|i| i.focused) {
            self.sm_down = false;
        }
        let lit = self.sm_down
            || self
                .held
                .iter()
                .any(|k| bound.iter().any(|b| b.eq_ignore_ascii_case(k)));

        // The chase, the game's Smoother::step moved across the table.
        let (rise, fall, snap) = smoothing_ms(&self.text, action);
        let dt = (now - self.sm_last).clamp(0.0, 0.2) as f32;
        self.sm_last = now;
        if lit {
            self.sm_value = if rise <= 0.0 {
                1.0
            } else {
                let k = 1.0 - (-(dt / (rise / 1000.0))).exp();
                let v = self.sm_value + (1.0 - self.sm_value) * k;
                if snap > 0.0 && v >= 1.0 - snap / 100.0 {
                    1.0
                } else {
                    v
                }
            };
        } else {
            self.sm_value = if fall <= 0.0 {
                0.0
            } else {
                let k = 1.0 - (-(dt / (fall / 1000.0))).exp();
                let v = self.sm_value - self.sm_value * k;
                if v <= snap / 100.0 || v < 0.5 / 255.0 {
                    0.0
                } else {
                    v
                }
            };
        }

        ui.label(
            RichText::new(format!("{action} smoothing"))
                .size(16.0)
                .color(INK),
        );

        let (resp, painter) = ui.allocate_painter(
            Vec2::new(
                ui.available_width(),
                (ui.available_height() - 134.0).max(100.0),
            ),
            Sense::hover(),
        );
        let g = resp.rect;
        painter.rect_filled(g, ROUND, Color32::from_rgb(16, 12, 28));
        painter.rect_stroke(g, ROUND, Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);

        // A demo press spans the graph: key down at the left edge, up
        // one second in, the decay tail drawn to three time constants.
        // The axis stretches with the numbers, so a slow fall gets room.
        let rise_s = f64::from(rise) / 1000.0;
        let fall_s = f64::from(fall) / 1000.0;
        let snap_f = f64::from(snap) / 100.0;
        // Where the demo's own ramp reaches the top clamp: the step up
        // to full. The bottom clamp cuts the decay tail short at its
        // own crossing, so the curve lands on zero instead of asymptote.
        let snap_t = if snap_f > 0.0 && snap_f < 1.0 && rise_s > 0.0 {
            (-rise_s * snap_f.ln()).min(1.0)
        } else {
            1.0
        };
        let t_span = 1.0 + 3.0 * fall_s;
        let x = |t: f64| g.min.x + (t / t_span) as f32 * g.width();
        let y = |v: f64| g.max.y - 8.0 - v as f32 * (g.height() - 16.0);
        for level in [0.0, 0.5, 1.0] {
            let yy = y(level);
            painter.line_segment(
                [pos2(g.min.x + 6.0, yy), pos2(g.max.x - 6.0, yy)],
                Stroke::new(1.0_f32, EDGE),
            );
        }
        let release_x = x(1.0);
        painter.line_segment(
            [
                pos2(release_x, g.min.y + 6.0),
                pos2(release_x, g.max.y - 6.0),
            ],
            Stroke::new(1.0_f32, EDGE),
        );

        // The curve the settings describe: the chase's own math run
        // over the demo press, redrawn the moment a number moves.
        let v_at = |t: f64| -> f64 {
            if t <= 1.0 {
                if rise_s <= 0.0 {
                    1.0
                } else {
                    let v = 1.0 - (-t / rise_s).exp();
                    if snap_f > 0.0 && v >= 1.0 - snap_f {
                        1.0
                    } else {
                        v
                    }
                }
            } else if fall_s <= 0.0 {
                0.0
            } else {
                let v = (-((t - 1.0) / fall_s)).exp();
                if snap_f > 0.0 && v <= snap_f { 0.0 } else { v }
            }
        };
        let ghost = Color32::from_rgba_unmultiplied(CYAN.r(), CYAN.g(), CYAN.b(), 110);
        let mut curve = Vec::with_capacity(161);
        for i in 0..=160 {
            let t = t_span * i as f64 / 160.0;
            curve.push(pos2(x(t), y(v_at(t))));
        }
        painter.add(Shape::line(curve, Stroke::new(1.8_f32, ghost)));

        // The point rides that curve at the live value: up the rise
        // branch while the key is down, down the decay branch after.
        let v = f64::from(self.sm_value);
        let t = if lit {
            if rise_s <= 0.0 {
                0.0
            } else if v >= 1.0 {
                snap_t
            } else {
                (-rise_s * (1.0 - v).ln()).min(snap_t)
            }
        } else if v <= 0.0 {
            t_span
        } else if fall_s <= 0.0 {
            1.0
        } else {
            (1.0 - fall_s * v.ln()).min(t_span)
        };
        let dot = pos2(x(t), y(v));
        painter.circle(dot, 4.5, PINK, Stroke::new(1.2_f32, INK));
        // The live percent, always whole inside the frame: it rides up
        // and left of the point, sliding back where the point runs to
        // an edge.
        let label = format!("{:.0}%", self.sm_value * 100.0);
        let galley = painter.layout_no_wrap(label, FontId::proportional(12.0), INK);
        let size = galley.size();
        let want = dot + Vec2::new(-8.0, -8.0);
        let anchor = pos2(
            want.x.clamp(g.min.x + size.x + 4.0, g.max.x - 4.0),
            want.y.clamp(g.min.y + size.y + 4.0, g.max.y - 4.0),
        );
        painter.galley(anchor - size, galley, Color32::TRANSPARENT);

        // The three numbers, wearing the editor's own chip shape: the
        // name left, the value right in mono gold, dragged sideways to
        // change.
        let mut rise = rise;
        let mut fall = fall;
        let mut snap = snap;
        let mut changed = false;
        ui.add_space(8.0);
        for (label, v, max, per_px) in [
            ("rise (ms)", &mut rise, 1000.0_f32, 2.0_f32),
            ("fall (ms)", &mut fall, 1000.0, 2.0),
            ("snap (%)", &mut snap, 100.0, 0.5),
        ] {
            let resp =
                ui.allocate_response(egui::vec2(ui.available_width(), CHIP_H), Sense::drag());
            Self::paint_chip(
                ui.painter(),
                resp.rect,
                resp.hovered(),
                label,
                &format!("{:.0}", v.round()),
                GOLD,
            );
            if resp.dragged() {
                *v = (*v + resp.drag_delta().x * per_px).clamp(0.0, max);
                changed = true;
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            ui.add_space(5.0);
        }
        if changed {
            conf::set_option(
                &mut self.text,
                &format!("{action}smoothing"),
                &format!("{} {} {}", rise.round(), fall.round(), snap.round()),
            );
            self.write();
            c.request_repaint();
        }
        if lit || self.sm_value > 0.0 {
            c.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// The mouse's own tester: the trail is not a press but a motion,
    /// so the box watches the pointer instead of a key. Inside the box
    /// the target is the pointer itself; outside, a slow figure-eight
    /// keeps sweeping so the chase is always visible. The dot rides
    /// exactly `MouseDrain::step`'s chase, and the tail behind it
    /// shows where the aim has been these last frames.
    fn mouse_ui(&mut self, ui: &mut egui::Ui) {
        let c = ui.ctx().clone();
        ui.label(RichText::new("Mouse trail").size(16.0).color(INK));
        ui.label(
            RichText::new("move the pointer through the box: the dot is where the aim lands")
                .size(11.5)
                .color(DIM),
        );

        let (resp, painter) = ui.allocate_painter(
            Vec2::new(
                ui.available_width(),
                (ui.available_height() - 118.0).max(130.0),
            ),
            Sense::hover(),
        );
        let g = resp.rect;
        painter.rect_filled(g, ROUND, Color32::from_rgb(16, 12, 28));
        painter.rect_stroke(g, ROUND, Stroke::new(1.0_f32, EDGE), StrokeKind::Inside);

        // The target, in the box's fractions: the pointer while it
        // rests inside, a gentle Lissajous while it does not.
        let now = c.input(|i| i.time);
        let dt = (now - self.sm_last).clamp(0.0, 0.2) as f32;
        self.sm_last = now;
        let t = now as f32;
        let target = match c.input(|i| i.pointer.hover_pos()) {
            Some(p) if g.contains(p) => pos2(
                ((p.x - g.min.x) / g.width()).clamp(0.0, 1.0),
                ((p.y - g.min.y) / g.height()).clamp(0.0, 1.0),
            ),
            _ => pos2(0.5 + 0.42 * t.sin(), 0.5 + 0.3 * (2.0 * t).sin()),
        };

        // The chase, the drain's own math: the delivered part of what
        // is left, exponential over `tau` milliseconds.
        let tau = self.mouse_smoothing();
        self.mt_pos = if tau <= 0.0 {
            target
        } else {
            let k = 1.0 - (-(dt * 1000.0 / tau)).exp();
            self.mt_pos + (target - self.mt_pos) * k
        };
        self.mt_hist.push(self.mt_pos);
        if self.mt_hist.len() > 28 {
            self.mt_hist.remove(0);
        }

        let px = |n: Pos2| pos2(g.min.x + n.x * g.width(), g.min.y + n.y * g.height());

        // The tail, oldest dim, newest bright; then the raw target as
        // a hollow ring, then the dot the aim would have taken.
        let n = self.mt_hist.len();
        for i in 1..n {
            let a = (20 + 100 * i / n).min(120) as u8;
            painter.line_segment(
                [px(self.mt_hist[i - 1]), px(self.mt_hist[i])],
                Stroke::new(
                    2.0_f32,
                    Color32::from_rgba_unmultiplied(PINK.r(), PINK.g(), PINK.b(), a),
                ),
            );
        }
        let raw = px(target);
        let dot = px(self.mt_pos);
        painter.circle_stroke(raw, 5.5, Stroke::new(1.5_f32, CYAN));
        painter.line_segment([raw, dot], Stroke::new(1.0_f32, EDGE_HI));
        painter.circle_filled(dot, 5.0, PINK);
        painter.circle_stroke(dot, 5.0, Stroke::new(1.2_f32, INK));

        // The one number, in the editor's own chip: the trail's
        // milliseconds, dragged sideways, written the moment it moves.
        ui.add_space(8.0);
        let mut tau = tau;
        let resp2 = ui.allocate_response(egui::vec2(ui.available_width(), CHIP_H), Sense::drag());
        Self::paint_chip(
            ui.painter(),
            resp2.rect,
            resp2.hovered(),
            "trail (ms)",
            &format!("{:.0}", tau.round()),
            GOLD,
        );
        if resp2.dragged() {
            tau = (tau + resp2.drag_delta().x * 2.0).clamp(0.0, 1000.0);
            conf::set_option(
                &mut self.text,
                "MouseSmoothing",
                &format!("{}", tau.round() as i32),
            );
            self.write();
        }
        if resp2.hovered() {
            c.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        // The sweep and the chase never stand still: the window runs.
        c.request_repaint_after(std::time::Duration::from_millis(16));
    }

    /// The thin custom bar: no title, no hints, no status, just the
    /// window's own controls. Drag it to move, double-click to maximize.
    fn title_bar(&self, ctx: &egui::Context) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        egui::TopBottomPanel::top("bar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(6, 6, 9))
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let drag = ui.allocate_response(
                        egui::vec2(ui.available_width() - 96.0, 20.0),
                        Sense::drag(),
                    );
                    if drag.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag.double_clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let flat = |ui: &mut egui::Ui, label: &str| {
                            ui.add(
                                egui::Button::new(RichText::new(label).size(13.0).color(DIM))
                                    .fill(Color32::TRANSPARENT)
                                    .corner_radius(6.0),
                            )
                        };
                        if flat(ui, "\u{2715}").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        if flat(ui, "\u{25A1}").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if flat(ui, "\u{2500}").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    });
                });
            });
    }
}

/// The rows: boxes share the panel's width, in their dots' order. The back
/// buttons and the two middle pads sit in a row above the picture, the
/// d-pad and the right stick's directions in a row below; the sticks'
/// click and the face buttons keep the columns at the sides. Every group
/// runs along the row by dot x and along the column by dot y, so the
/// lines fan out without crossing.
const TOP_ROW: [&str; 6] = ["LB", "LT", "View", "Start", "RT", "RB"];
const BOTTOM_ROW: [&str; 8] = [
    "Left",
    "Up",
    "Down",
    "Right",
    "RightStickLeft",
    "RightStickDown",
    "RightStickUp",
    "RightStickRight",
];
const LEFT_COLUMN: [&str; 5] = [
    "LeftStickUp",
    "LeftStickRight",
    "LS",
    "LeftStickLeft",
    "LeftStickDown",
];
const RIGHT_COLUMN: [&str; 5] = ["Y", "B", "X", "A", "RS"];

/// The gear that opens a trigger's smoothing window: a ring with six
/// teeth, drawn the same flat way as every other mark here.
fn draw_gear(painter: &egui::Painter, at: Pos2, r: f32, color: Color32) {
    painter.circle(
        at,
        r * 0.55,
        Color32::TRANSPARENT,
        Stroke::new(1.3_f32, color),
    );
    for i in 0..6 {
        let a = std::f32::consts::FRAC_PI_3 * i as f32;
        let (s, c) = a.sin_cos();
        painter.line_segment(
            [
                at + Vec2::new(c * r * 0.55, s * r * 0.55),
                at + Vec2::new(c * r, s * r),
            ],
            Stroke::new(1.6_f32, color),
        );
    }
}

/// The gear's click square, hung inside the chip's left edge.
fn gear_rect(chip: &Rect) -> Rect {
    Rect::from_center_size(
        pos2(chip.min.x + 16.0, chip.center().y),
        Vec2::new(24.0, 24.0),
    )
}

/// The trigger's smoothing: rise and fall in milliseconds, snap as the
/// percent clamped off both ends (0 clamps neither). The line's three
/// numbers, `on` for the shipped defaults, or zeros for
/// the raw key. Mirrors `parse_smoothing` in `gameinput.rs`, which
/// reads the same line. Every token of the line is needed, so the read
/// goes through `bound_keys`.
fn smoothing_ms(text: &str, action: &str) -> (f32, f32, f32) {
    let all = conf::bound_keys(text, &format!("{action}smoothing"));
    let words: Vec<&str> = all.iter().map(String::as_str).collect();
    let num = |w: &str| w.parse::<f32>().ok();
    match words.as_slice() {
        [] | ["off"] => (0.0, 0.0, 0.0),
        ["on"] => (250.0, 400.0, 5.0),
        [r, f, s] => match (num(r), num(f), num(s)) {
            (Some(r), Some(f), Some(s))
                if (0.0..=5000.0).contains(&r)
                    && (0.0..=5000.0).contains(&f)
                    && (0.0..=100.0).contains(&s) =>
            {
                (r, f, s)
            }
            _ => (0.0, 0.0, 0.0),
        },
        _ => (0.0, 0.0, 0.0),
    }
}

/// The pointer button's name in `keybinds.conf` spelling; the extras are
/// the mouse's back and forward, 4 and 5.
fn mouse_name(button: egui::PointerButton) -> &'static str {
    match button {
        egui::PointerButton::Primary => "MouseLeft",
        egui::PointerButton::Secondary => "MouseRight",
        egui::PointerButton::Middle => "MouseMiddle",
        egui::PointerButton::Extra1 => "MouseButton4",
        egui::PointerButton::Extra2 => "MouseButton5",
    }
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);

        // One key and one pointer press this frame; modifiers held
        // alongside are ignored. Pressed and released keys move in and
        // out of the held set, which is what lights the boxes.
        let listening = self.selected;
        // A file written by marks names its keys by what the board prints;
        // the captured US place becomes that letter for the whole frame.
        let azerty = conf::is_azerty(&self.text);
        let (pressed_key, pressed_button, key_events, mods) = ctx.input(|i| {
            let key = i.events.iter().find_map(|e| {
                if let egui::Event::Key {
                    pressed: true,
                    repeat: false,
                    ..
                } = e
                {
                    event_name(e).map(|n| conf::marked(azerty, n))
                } else {
                    None
                }
            });
            let button = listening.is_some().then(|| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::PointerButton {
                        button,
                        pressed: true,
                        pos,
                        ..
                    } = e
                    {
                        Some((*button, *pos))
                    } else {
                        None
                    }
                })
            });
            let events: Vec<(&'static str, bool)> = i
                .events
                .iter()
                .filter_map(|e| {
                    if let e @ egui::Event::Key { pressed, .. } = e {
                        event_name(e).map(|name| (conf::marked(azerty, name), *pressed))
                    } else if let egui::Event::PointerButton {
                        button, pressed, ..
                    } = e
                    {
                        Some((mouse_name(*button), *pressed))
                    } else {
                        None
                    }
                })
                .collect();
            (key, button.flatten(), events, i.modifiers)
        });
        // egui reports the modifier keys through `Modifiers` only, and never
        // tells left from right: a bare press is the generic name, held
        // under every spelling the file's tables take.
        let mut mod_down = None;
        let mods_table: [(&str, &[&str], bool, bool); 3] = [
            (
                "Shift",
                &["Shift", "LShift", "RShift"],
                self.mods.shift,
                mods.shift,
            ),
            (
                "Ctrl",
                &["Ctrl", "LCtrl", "RCtrl"],
                self.mods.ctrl,
                mods.ctrl,
            ),
            ("Alt", &["Alt", "LAlt", "RAlt"], self.mods.alt, mods.alt),
        ];
        for (name, spellings, was, is) in mods_table {
            if is == was {
                continue;
            }
            if is {
                if pressed_key.is_none() {
                    mod_down = Some(name);
                }
                for a in spellings {
                    if !self.held.contains(a) {
                        self.held.push(a);
                    }
                }
            } else {
                for a in spellings {
                    self.held.retain(|k| *k != *a);
                }
            }
        }
        self.mods = mods;
        let pressed_key = pressed_key.or(mod_down);
        for (name, down) in key_events {
            if down {
                if !self.held.contains(&name) {
                    self.held.push(name);
                }
            } else {
                self.held.retain(|k| *k != name);
            }
        }
        // Focus lost drops every held key: a release the window never
        // saw must not leave a box lit forever.
        if !ctx.input(|i| i.focused) && !self.held.is_empty() {
            self.held.clear();
        }

        // The keyboard: while a box listens it adds to its line, Delete
        // empties the line, Esc ends.
        if let Some(action) = listening
            && let Some(key) = pressed_key
        {
            match key {
                "Delete" => self.unbind(action, true),
                "Escape" | "Esc" => self.selected = None,
                _ => {
                    // One key per listen: the box takes it as its whole
                    // binding, falls silent, and the chip shows it at
                    // once. No unseen pile waits on the next click.
                    self.set_key(action, key);
                    self.selected = None;
                }
            }
            ctx.request_repaint();
        }

        // The lit set: every action wearing a held key, for exactly as
        // long as the key stays down; several keys light several boxes.
        let mut lit: Vec<&'static str> = Vec::new();
        for key in &self.held {
            for action in conf::actions_for_key(&self.text, key) {
                if !lit.contains(&action) {
                    lit.push(action);
                }
            }
        }
        if !self.held.is_empty() {
            ctx.request_repaint();
        }

        let aim = self.aim_on();
        let mut sens = self.sensitivity();
        let mut smooth = self.mouse_smoothing();
        let mut aim_clicked = false;
        let mut sens_wanted = None;
        let mut smooth_wanted = None;
        let mut layout_clicked = false;

        self.title_bar(ctx);

        egui::CentralPanel::default().show(ctx, |ui| {
            let panel = ui.max_rect();
            let (response, painter) = ui.allocate_painter(panel.size(), Sense::click());

            // The dusk: the generated backdrop, stretched over the panel.
            let dusk_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(self.bg_tex.id(), panel, dusk_uv, Color32::WHITE);

            // The pad, scaled to fit between the columns and the rows.
            let avail_w = panel.width() - 2.0 * (CHIP_W + 24.0);
            let avail_h = panel.height() - 2.0 * (CHIP_H + 2.0 * ROW_PAD);
            let scale = (avail_w / 1254.0).min(avail_h / 1254.0);
            let side = 1254.0 * scale;
            let top = panel.min.y + CHIP_H + 2.0 * ROW_PAD + (avail_h - side) / 2.0;
            let image = Rect::from_min_max(
                pos2(panel.center().x - side / 2.0, top),
                pos2(panel.center().x + side / 2.0, top + side),
            );
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(self.texture.id(), image, uv, Color32::WHITE);

            // The cursor rides the right stick: its arrow sits on the
            // four dots' cluster while aim is on, and fades when off.
            let dots: Vec<Pos2> = RIGHT_STICK
                .iter()
                .map(|a| Self::anchor(image, scale, a))
                .collect();
            let centre = pos2(
                dots.iter().map(|p| p.x).sum::<f32>() / dots.len() as f32,
                dots.iter().map(|p| p.y).sum::<f32>() / dots.len() as f32,
            );
            let cs = (scale * 1.7).clamp(0.7, 1.8);
            if !aim {
                let ghost = Color32::from_rgba_unmultiplied(INK.r(), INK.g(), INK.b(), 70);
                painter.circle(
                    centre,
                    13.0 * cs,
                    Color32::TRANSPARENT,
                    Stroke::new(1.0_f32, ghost),
                );
            }

            let chips = Self::chips(panel, image, scale);

            // A press on the listening box binds its mouse button to the
            // action; the side buttons bind from anywhere, they clash
            // with nothing.
            if let (Some(action), Some((button, p))) = (listening, pressed_button) {
                let on_box = chips
                    .iter()
                    .find(|(a, _, _)| *a == action)
                    .is_some_and(|(_, c, _)| c.contains(p));
                let anywhere = matches!(
                    button,
                    egui::PointerButton::Middle
                        | egui::PointerButton::Extra1
                        | egui::PointerButton::Extra2
                );
                if on_box || anywhere {
                    self.set_key(action, mouse_name(button));
                    self.selected = None;
                    self.just_bound = now + 0.35;
                    ctx.request_repaint();
                }
            }

            for (action, chip, anchor) in &chips {
                let selected = self.selected == Some(*action);
                let flashing = lit.contains(action);
                let gear = matches!(*action, "LT" | "RT");
                let hovered = !selected
                    && !flashing
                    && response.hover_pos().is_some_and(|p| chip.contains(p));

                let stroke = if selected {
                    Stroke::new(2.0_f32, PINK)
                } else if flashing {
                    Stroke::new(2.0_f32, CYAN)
                } else if hovered {
                    Stroke::new(2.0_f32, EDGE_HI)
                } else {
                    Stroke::new(2.0_f32, EDGE)
                };
                let fill = if flashing {
                    CHIP_LIT
                } else if selected || hovered {
                    CHIP_HI
                } else {
                    CHIP
                };
                painter.rect_filled(*chip, ROUND, fill);
                painter.rect_stroke(*chip, ROUND, stroke, StrokeKind::Inside);

                let name_x = chip.min.x + if gear { 30.0 } else { 10.0 };
                painter.text(
                    pos2(name_x, chip.center().y),
                    Align2::LEFT_CENTER,
                    action,
                    FontId::proportional(14.0),
                    INK,
                );
                if gear {
                    let gear_hover = response
                        .hover_pos()
                        .is_some_and(|p| gear_rect(chip).contains(p));
                    draw_gear(
                        &painter,
                        pos2(chip.min.x + 16.0, chip.center().y),
                        6.5,
                        if gear_hover { INK } else { DIM },
                    );
                }

                let keys = conf::bound_keys(&self.text, action);
                let bound = keys.join(" ");
                let bound_color = if keys.is_empty() { DIM } else { GOLD };
                if selected {
                    // The box listens: the hint, then the keys it holds.
                    painter.text(
                        pos2(chip.center().x, chip.center().y),
                        Align2::CENTER_CENTER,
                        "press keys...",
                        FontId::proportional(12.0),
                        PINK,
                    );
                } else if keys.is_empty() {
                    // Unbound: the empty set, drawn - a ring with a
                    // slash, not the character, which never sits right.
                    let c = pos2(chip.max.x - 16.5, chip.center().y);
                    let d = 5.5_f32 * 0.75;
                    painter.circle_stroke(c, 5.5, Stroke::new(1.5_f32, bound_color));
                    painter.line_segment(
                        [c + Vec2::new(-d, d), c + Vec2::new(d, -d)],
                        Stroke::new(1.5_f32, bound_color),
                    );
                } else {
                    painter.text(
                        pos2(chip.max.x - 10.0, chip.center().y),
                        Align2::RIGHT_CENTER,
                        bound,
                        FontId::monospace(12.5),
                        bound_color,
                    );
                }

                // The line: out of the edge facing the pad, then to the dot.
                let (inner, elbow) = if chip.max.y <= image.min.y {
                    let i = pos2(chip.center().x, chip.max.y);
                    (i, pos2(i.x, i.y + 96.0))
                } else if chip.min.y >= image.max.y {
                    let i = pos2(chip.center().x, chip.min.y);
                    (i, pos2(i.x, i.y - 96.0))
                } else {
                    let left_side = chip.center().x < panel.center().x;
                    let i = if left_side {
                        pos2(chip.max.x, chip.center().y)
                    } else {
                        pos2(chip.min.x, chip.center().y)
                    };
                    (i, pos2(i.x + if left_side { 96.0 } else { -96.0 }, i.y))
                };
                // The wire wears the box's own edge color: same state,
                // same look, so line and outline never disagree.
                let color = stroke.color;
                painter.line_segment([inner, elbow], Stroke::new(1.5_f32, color));
                painter.line_segment([elbow, *anchor], Stroke::new(1.5_f32, color));
                painter.circle_filled(*anchor, if flashing || selected { 6.0 } else { 4.0 }, color);
            }

            // The mouse settings, under the RS box: painted with the very
            // same brush as every other chip, an invisible control laid
            // over each for the click and the drag.
            if let Some((_, rs, _)) = chips.iter().find(|(a, _, _)| *a == "RS") {
                let h = rs.height();
                let aim_rect = Rect::from_min_max(
                    pos2(rs.min.x, rs.max.y + 16.0),
                    pos2(rs.max.x, rs.max.y + 16.0 + h),
                );
                let sens_rect = Rect::from_min_max(
                    pos2(rs.min.x, aim_rect.max.y + 8.0),
                    pos2(rs.max.x, aim_rect.max.y + 8.0 + h),
                );
                let smooth_rect = Rect::from_min_max(
                    pos2(rs.min.x, sens_rect.max.y + 8.0),
                    pos2(rs.max.x, sens_rect.max.y + 8.0 + h),
                );
                let layout_rect = Rect::from_min_max(
                    pos2(rs.min.x, smooth_rect.max.y + 8.0),
                    pos2(rs.max.x, smooth_rect.max.y + 8.0 + h),
                );
                let aim_resp = ui.interact(aim_rect, ui.id().with("aim-chip"), Sense::click());
                let sens_resp = ui.interact(sens_rect, ui.id().with("sens-chip"), Sense::drag());
                let smooth_resp = ui.interact(
                    smooth_rect,
                    ui.id().with("smooth-chip"),
                    Sense::click_and_drag(),
                );
                let layout_resp =
                    ui.interact(layout_rect, ui.id().with("layout-chip"), Sense::click());
                aim_clicked = aim_resp.clicked();
                layout_clicked = layout_resp.clicked();
                if sens_resp.dragged() {
                    sens = (sens + sens_resp.drag_delta().x * 0.005).clamp(0.01, 2.0);
                    sens_wanted = Some(sens);
                }
                if smooth_resp.dragged() {
                    smooth = (smooth + smooth_resp.drag_delta().x * 2.0).clamp(0.0, 1000.0);
                    smooth_wanted = Some(smooth);
                }
                if smooth_resp.clicked()
                    && smooth_resp
                        .interact_pointer_pos()
                        .is_some_and(|p| gear_rect(&smooth_rect).contains(p))
                {
                    // The gear opens the trail's window; a click on the
                    // rest of the chip stays quiet, the drag does that.
                    self.smooth_open = (self.smooth_open != Some("Mouse")).then_some("Mouse");
                    self.mt_hist.clear();
                    self.sm_last = now;
                    self.sm_centered = false;
                    ctx.request_repaint();
                }
                let speed_text = format!("{sens:.2}");
                let trail_text = format!("{smooth:.0} ms");
                for (rect, resp, label, value, value_color, gear) in [
                    (
                        aim_rect,
                        &aim_resp,
                        "Mouse aim",
                        if aim { "on" } else { "off" },
                        if aim { GOLD } else { DIM },
                        false,
                    ),
                    (
                        sens_rect,
                        &sens_resp,
                        "Drag speed",
                        speed_text.as_str(),
                        GOLD,
                        false,
                    ),
                    (
                        smooth_rect,
                        &smooth_resp,
                        "Mouse trail",
                        trail_text.as_str(),
                        if smooth > 0.0 { GOLD } else { DIM },
                        true,
                    ),
                    (
                        layout_rect,
                        &layout_resp,
                        "Key names",
                        if azerty { "azerty" } else { "us" },
                        if azerty { CYAN } else { DIM },
                        false,
                    ),
                ] {
                    let hovered = resp.hovered();
                    let fill = if hovered { CHIP_HI } else { CHIP };
                    let edge = if hovered { EDGE_HI } else { EDGE };
                    painter.rect_filled(rect, ROUND, fill);
                    painter.rect_stroke(
                        rect,
                        ROUND,
                        Stroke::new(2.0_f32, edge),
                        StrokeKind::Inside,
                    );
                    // The trail chip wears the same gear as the triggers:
                    // it opens the window where the trail is set and felt.
                    if gear {
                        let gear_hover = resp
                            .hover_pos()
                            .is_some_and(|p| gear_rect(&rect).contains(p));
                        draw_gear(
                            &painter,
                            pos2(rect.min.x + 16.0, rect.center().y),
                            6.5,
                            if gear_hover { INK } else { DIM },
                        );
                        if gear_hover {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                    }
                    let name_x = rect.min.x + if gear { 30.0 } else { 10.0 };
                    painter.text(
                        pos2(name_x, rect.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(14.0),
                        INK,
                    );
                    painter.text(
                        pos2(rect.max.x - 10.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        value,
                        FontId::monospace(12.5),
                        value_color,
                    );
                }
                if aim_resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }

            // Clicks land on whichever box holds the pointer, unless the
            // press that made the click was the one that bound a mouse
            // button a moment ago.
            if response.hovered()
                && let Some(hover) = response.hover_pos()
                && chips.iter().any(|(_, c, _)| c.contains(hover))
            {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if now > self.just_bound
                && (response.clicked() || response.secondary_clicked())
                && let Some(pos) = response.interact_pointer_pos()
            {
                let gear = response
                    .clicked()
                    .then(|| {
                        chips
                            .iter()
                            .find(|(a, c, _)| {
                                matches!(*a, "LT" | "RT") && gear_rect(c).contains(pos)
                            })
                            .map(|(a, _, _)| *a)
                    })
                    .flatten();
                if let Some(action) = gear {
                    // The cog opens (or closes) the trigger's smoothing.
                    self.smooth_open = (self.smooth_open != Some(action)).then_some(action);
                    self.sm_value = 0.0;
                    self.sm_last = now;
                    self.sm_centered = false;
                    self.sm_down = false;
                    ctx.request_repaint();
                } else {
                    let hit = chips.iter().find(|(_, chip, _)| chip.contains(pos));
                    match hit {
                        Some((action, _, _)) if response.secondary_clicked() => {
                            let action = *action;
                            self.unbind(action, false)
                        }
                        Some((action, _, _)) => {
                            let action = *action;
                            self.selected = (self.selected != Some(action)).then_some(action);
                        }
                        None => self.selected = None,
                    }
                }
            }
        });

        // The file is the state; the controls read and write it.
        if aim_clicked {
            let next = if aim { "off" } else { "on" };
            conf::set_option(&mut self.text, "Mouse", next);
            self.write();
        }
        if let Some(v) = sens_wanted {
            let v = (v * 100.0).round() / 100.0;
            conf::set_option(&mut self.text, "MouseSensitivity", &format!("{v:.2}"));
            self.write();
        }
        if let Some(v) = smooth_wanted {
            conf::set_option(
                &mut self.text,
                "MouseSmoothing",
                &format!("{}", v.round() as i32),
            );
            self.write();
        }
        if layout_clicked {
            conf::set_option(
                &mut self.text,
                "Layout",
                if azerty { "us" } else { "azerty" },
            );
            self.write();
        }

        // The companion window, open until the cog (or its own close)
        // says otherwise; it runs every frame to keep the chase moving.
        if let Some(action) = self.smooth_open {
            self.smoothing_window(ctx, action);
        }
    }
}

/// The pressed key's US place, straight off the hardware: `physical_key`
/// ignores the active keymap, so the box binds the key under the finger,
/// whatever board it was built for. The layout-aware `key` field is only
/// the fallback, for the frames where the physical code is unknown.
fn event_name(e: &egui::Event) -> Option<&'static str> {
    if let egui::Event::Key {
        key, physical_key, ..
    } = e
    {
        key_name(physical_key.unwrap_or(*key))
    } else {
        None
    }
}

/// The key's name in `keybinds.conf` spelling; None for keys the file
/// cannot hold.
fn key_name(key: egui::Key) -> Option<&'static str> {
    Some(match key {
        egui::Key::A => "A",
        egui::Key::B => "B",
        egui::Key::C => "C",
        egui::Key::D => "D",
        egui::Key::E => "E",
        egui::Key::F => "F",
        egui::Key::G => "G",
        egui::Key::H => "H",
        egui::Key::I => "I",
        egui::Key::J => "J",
        egui::Key::K => "K",
        egui::Key::L => "L",
        egui::Key::M => "M",
        egui::Key::N => "N",
        egui::Key::O => "O",
        egui::Key::P => "P",
        egui::Key::Q => "Q",
        egui::Key::R => "R",
        egui::Key::S => "S",
        egui::Key::T => "T",
        egui::Key::U => "U",
        egui::Key::V => "V",
        egui::Key::W => "W",
        egui::Key::X => "X",
        egui::Key::Y => "Y",
        egui::Key::Z => "Z",
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        egui::Key::Enter => "Enter",
        egui::Key::Escape => "Esc",
        egui::Key::Tab => "Tab",
        egui::Key::Backspace => "Backspace",
        egui::Key::Space => "Space",
        egui::Key::ArrowUp => "Up",
        egui::Key::ArrowDown => "Down",
        egui::Key::ArrowLeft => "Left",
        egui::Key::ArrowRight => "Right",
        egui::Key::Home => "Home",
        egui::Key::End => "End",
        egui::Key::PageUp => "PageUp",
        egui::Key::PageDown => "PageDown",
        egui::Key::Insert => "Insert",
        egui::Key::Delete => "Delete",
        egui::Key::F1 => "F1",
        egui::Key::F2 => "F2",
        egui::Key::F3 => "F3",
        egui::Key::F4 => "F4",
        egui::Key::F5 => "F5",
        egui::Key::F6 => "F6",
        egui::Key::F7 => "F7",
        egui::Key::F8 => "F8",
        egui::Key::F9 => "F9",
        egui::Key::F10 => "F10",
        egui::Key::F11 => "F11",
        egui::Key::F12 => "F12",
        _ => return None,
    })
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1560.0, 920.0])
            .with_min_inner_size([1100.0, 700.0])
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "VIctory keybinds editor",
        options,
        Box::new(|cc| Ok(Box::new(Editor::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::{event_name, smoothing_ms};

    #[test]
    fn the_capture_reads_the_physical_place() {
        let press = |key, physical| egui::Event::Key {
            key,
            physical_key: physical,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        // The AZERTY marked-Z key: the keymap says Z, the hardware says W.
        // The binding follows the finger: the W place.
        let ev = press(egui::Key::Z, Some(egui::Key::W));
        assert_eq!(event_name(&ev), Some("W"));
        // The marked-A key sits at the US Q place.
        let ev = press(egui::Key::A, Some(egui::Key::Q));
        assert_eq!(event_name(&ev), Some("Q"));
        // A bare US board: keymap and place agree, nothing changes.
        let ev = press(egui::Key::W, Some(egui::Key::W));
        assert_eq!(event_name(&ev), Some("W"));
        // No physical code (web eframe): the keymap's word stands.
        let ev = press(egui::Key::Enter, None);
        assert_eq!(event_name(&ev), Some("Enter"));
        // Non-key events name nothing.
        assert_eq!(
            event_name(&egui::Event::PointerMoved(egui::pos2(0.0, 0.0))),
            None
        );
    }

    #[test]
    fn smoothing_line_reads_whole_and_back() {
        let text = "# c\nLTsmoothing = 250 400 95\nRTsmoothing = on\nUp = W\n";
        assert_eq!(smoothing_ms(text, "LT"), (250.0, 400.0, 95.0));
        assert_eq!(smoothing_ms(text, "RT"), (250.0, 400.0, 5.0));
        // An old hold spelling (over 100) reads as the raw key, both sides.
        assert_eq!(
            smoothing_ms("LTsmoothing = 250 400 600\n", "LT"),
            (0.0, 0.0, 0.0)
        );
        // Absent, off and nonsense all mean the raw binary key.
        assert_eq!(smoothing_ms(text, "Up"), (0.0, 0.0, 0.0));
        assert_eq!(smoothing_ms("LTsmoothing = off\n", "LT"), (0.0, 0.0, 0.0));
        assert_eq!(smoothing_ms("LTsmoothing = 1 2\n", "LT"), (0.0, 0.0, 0.0));
        assert_eq!(smoothing_ms("", "LT"), (0.0, 0.0, 0.0));
    }
}
