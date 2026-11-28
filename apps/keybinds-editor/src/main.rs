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
/// The lines to the dots: gray, so they read as wiring, not neon.
const LINE: Color32 = Color32::from_rgb(148, 148, 156);
/// A lit line and box: the key under a finger, bright but not glowing.
const LINE_LIT: Color32 = Color32::from_rgb(214, 214, 222);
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
    /// Until this time, a click is the press that bound a mouse button and
    /// must not also toggle or drop the selection.
    just_bound: f64,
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
        let texture = cc.egui_ctx.load_texture("controller", color, TextureOptions::default());
        let dusk = include_bytes!("../assets/background.png");
        let bg_decoded = image::load_from_memory(dusk)
            .expect("the shipped backdrop decodes")
            .to_rgba8();
        let (bw, bh) = bg_decoded.dimensions();
        let bg_color =
            egui::ColorImage::from_rgba_unmultiplied([bw as usize, bh as usize], bg_decoded.as_raw());
        let bg_tex = cc.egui_ctx.load_texture("background", bg_color, TextureOptions::LINEAR);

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
            just_bound: 0.0,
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

    /// The key joins the action's list: several keys on one button is the
    /// file's normal shape, and the box keeps listening for more.
    fn add_key(&mut self, action: &'static str, key: &str) {
        let mut keys = conf::bound_keys(&self.text, action);
        if !keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
            keys.push(key.to_owned());
            let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
            conf::set_binding(&mut self.text, action, &refs);
            self.write();
        }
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
const LEFT_COLUMN: [&str; 5] = ["LeftStickUp", "LeftStickRight", "LS", "LeftStickLeft", "LeftStickDown"];
const RIGHT_COLUMN: [&str; 5] = ["Y", "B", "X", "A", "RS"];

/// The pointer's arrow, laid over the right stick's dots: the mouse aims
/// as I/J/K/L do. Two convex plates, as egui fills only those.
fn draw_cursor(painter: &egui::Painter, at: Pos2, s: f32) {
    let p = |x: f32, y: f32| at + Vec2::new(x * s, y * s);
    let head = vec![p(0.0, 0.0), p(0.0, 14.0), p(11.5, 4.2)];
    let tail = vec![p(3.6, 10.4), p(6.2, 8.9), p(10.2, 17.6), p(7.6, 19.1)];
    painter.add(Shape::convex_polygon(head, INK, Stroke::new(1.0_f32, BG)));
    painter.add(Shape::convex_polygon(tail, INK, Stroke::new(1.0_f32, BG)));
}

/// A mouse seen from above: body, split, wheel. The badge that says this
/// box answers the mouse too.
fn draw_mouse(painter: &egui::Painter, at: Pos2, s: f32, color: Color32) {
    let body = Rect::from_center_size(at, Vec2::new(8.0 * s, 11.0 * s));
    painter.rect_stroke(
        body.shrink(0.9),
        3.5 * s,
        Stroke::new(1.2_f32, color),
        StrokeKind::Middle,
    );
    painter.line_segment(
        [
            pos2(at.x, body.min.y + 1.2 * s),
            pos2(at.x, body.min.y + 4.6 * s),
        ],
        Stroke::new(1.1_f32, color),
    );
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
        let (pressed_key, pressed_button, key_events) = ctx.input(|i| {
            let key = i.events.iter().find_map(|e| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    ..
                } = e
                {
                    key_name(*key)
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
                    if let egui::Event::Key { key, pressed, .. } = e {
                        key_name(*key).map(|name| (name, *pressed))
                    } else {
                        None
                    }
                })
                .collect();
            (key, button.flatten(), events)
        });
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
                _ => self.add_key(action, key),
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
        let mut aim_clicked = false;
        let mut sens_wanted = None;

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
            if aim {
                draw_cursor(&painter, centre - Vec2::new(5.5, 8.0) * cs, cs);
            } else {
                let ghost = Color32::from_rgba_unmultiplied(INK.r(), INK.g(), INK.b(), 70);
                painter.circle(centre, 13.0 * cs, Color32::TRANSPARENT, Stroke::new(1.0_f32, ghost));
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
                    self.add_key(action, mouse_name(button));
                    self.just_bound = now + 0.35;
                    ctx.request_repaint();
                }
            }

            for (action, chip, anchor) in &chips {
                let selected = self.selected == Some(*action);
                let flashing = lit.contains(action);
                let is_rs = RIGHT_STICK.contains(action);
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

                let name_x = if is_rs && aim { chip.min.x + 26.0 } else { chip.min.x + 10.0 };
                painter.text(
                    pos2(name_x, chip.center().y),
                    Align2::LEFT_CENTER,
                    action,
                    FontId::proportional(14.0),
                    INK,
                );
                if is_rs && aim {
                    draw_mouse(&painter, pos2(chip.min.x + 14.0, chip.center().y), 0.85, CYAN);
                }

                let keys = conf::bound_keys(&self.text, action);
                let bound = if keys.is_empty() {
                    "nothing".to_owned()
                } else {
                    keys.join(" ")
                };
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
                let color = if flashing {
                    LINE_LIT
                } else if selected {
                    PINK
                } else {
                    LINE
                };
                painter.line_segment([inner, elbow], Stroke::new(1.5_f32, color));
                painter.line_segment([elbow, *anchor], Stroke::new(1.5_f32, color));
                painter.circle_filled(
                    *anchor,
                    if flashing || selected { 6.0 } else { 4.0 },
                    color,
                );
            }

            // The mouse settings, under the RS box: painted with the same
            // brush as every chip - same height, same black coat, name
            // left, value right. Click toggles aim, drag sets the speed.
            if let Some((_, rs, _)) = chips.iter().find(|(a, _, _)| *a == "RS") {
                let aim_rect = Rect::from_min_max(
                    pos2(rs.min.x, rs.max.y + 12.0),
                    pos2(rs.max.x, rs.max.y + 12.0 + CHIP_H),
                );
                let sens_rect = Rect::from_min_max(
                    pos2(rs.min.x, aim_rect.max.y + 8.0),
                    pos2(rs.max.x, aim_rect.max.y + 8.0 + CHIP_H),
                );
                let aim_resp = ui.allocate_rect(aim_rect, Sense::click());
                let sens_resp = ui.allocate_rect(sens_rect, Sense::drag());
                let speed_text = format!("{sens:.2}");
                for (rect, resp, name, value, vcolor) in [
                    (
                        aim_rect,
                        &aim_resp,
                        "Mouse",
                        if aim { "on" } else { "off" },
                        if aim { GOLD } else { DIM },
                    ),
                    (
                        sens_rect,
                        &sens_resp,
                        "MouseSpeed",
                        speed_text.as_str(),
                        GOLD,
                    ),
                ] {
                    let hovered = resp.hovered();
                    let stroke = if hovered { EDGE_HI } else { EDGE };
                    let fill = if hovered { CHIP_HI } else { CHIP };
                    painter.rect_filled(rect, ROUND, fill);
                    painter.rect_stroke(rect, ROUND, Stroke::new(2.0_f32, stroke), StrokeKind::Inside);
                    painter.text(
                        pos2(rect.min.x + 10.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(14.0),
                        INK,
                    );
                    painter.text(
                        pos2(rect.max.x - 10.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        value,
                        FontId::monospace(12.5),
                        vcolor,
                    );
                }
                if aim_resp.clicked() {
                    aim_clicked = true;
                }
                if sens_resp.dragged() {
                    sens = (sens + sens_resp.drag_delta().x * 0.005).clamp(0.01, 2.0);
                    sens_wanted = Some(sens);
                }
                if aim_resp.hovered() || sens_resp.hovered() {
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
