//! The `keybinds.conf` editor: the pad picture with a clickable box per
//! action, wired to its dot by a line, dressed in a VI night coat. Click a
//! box to listen: keys add to its line, a click on the box binds that
//! mouse button, Delete unbinds, Esc ends. A key pressed while no box is
//! listening lights every action wearing it, so one key serving several
//! actions is visible at once. The cursor on the right stick's dots is the
//! mouse aiming like I/J/K/L do. Native Rust (eframe/egui), same on
//! Windows as here.

mod conf;

use std::path::PathBuf;
use std::time::Duration;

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

// The VI coat: a violet dusk falling to a pink afterglow over near-black
// water; the neons are only ever states of the tool, never decoration.
const BG: Color32 = Color32::from_rgb(11, 8, 20);
const SKY_HI: Color32 = Color32::from_rgb(38, 16, 66);
const SKY_MID: Color32 = Color32::from_rgb(122, 34, 98);
const SKY_LO: Color32 = Color32::from_rgb(24, 13, 34);
const SUN: Color32 = Color32::from_rgb(255, 64, 129);
const INK: Color32 = Color32::from_rgb(244, 238, 250);
const DIM: Color32 = Color32::from_rgb(150, 140, 172);
const PINK: Color32 = Color32::from_rgb(255, 64, 129);
const CYAN: Color32 = Color32::from_rgb(64, 224, 208);
const GOLD: Color32 = Color32::from_rgb(255, 200, 92);
const LINE: Color32 = Color32::from_rgba_premultiplied(126, 210, 224, 150);
const CHIP: Color32 = Color32::from_rgba_premultiplied(16, 11, 30, 205);
const CHIP_HI: Color32 = Color32::from_rgba_premultiplied(42, 20, 58, 225);
const CHIP_LIT: Color32 = Color32::from_rgba_premultiplied(18, 46, 50, 225);
const EDGE: Color32 = Color32::from_rgb(88, 66, 122);

/// The right stick's directions: the IJKL keys, and where the mouse rides.
const RIGHT_STICK: [&str; 4] = [
    "RightStickUp",
    "RightStickDown",
    "RightStickLeft",
    "RightStickRight",
];

/// A blend of two colors, for the sky's bands.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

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
    /// The box listening for input, if any.
    selected: Option<&'static str>,
    /// Actions lit by a keypress with no box listening, and when it ends.
    flash: Vec<&'static str>,
    flash_until: f64,
    /// Until this time, a click is the press that bound a mouse button and
    /// must not also toggle or drop the selection.
    just_bound: f64,
    status: String,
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
            selected: None,
            flash: Vec::new(),
            flash_until: 0.0,
            just_bound: 0.0,
            status: String::new(),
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
        if keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
            self.status = format!("{action} already wears {key}");
        } else {
            keys.push(key.to_owned());
            let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
            conf::set_binding(&mut self.text, action, &refs);
            self.write();
            self.status = format!("saved {action} = {}", keys.join(" "));
        }
    }

    fn unbind(&mut self, action: &'static str, keep_listening: bool) {
        conf::set_binding(&mut self.text, action, &[]);
        self.write();
        self.status = format!("saved {action} = (unbound)");
        self.selected = keep_listening.then_some(action);
    }

    fn write(&mut self) {
        if let Err(e) = conf::save(&self.path, &self.text) {
            self.status = format!("could not write {}: {e}", self.path.display());
        }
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
        if self.flash_until > 0.0 && now > self.flash_until {
            self.flash.clear();
            self.flash_until = 0.0;
        }

        // One key and one pointer press this frame; modifiers held
        // alongside are ignored.
        let listening = self.selected;
        let (pressed_key, pressed_button) = ctx.input(|i| {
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
            (key, button.flatten())
        });

        // The keyboard: while a box listens it adds to its line, Delete
        // empties the line, Esc ends; with no box, every action wearing
        // the key lights up.
        if let Some(action) = listening {
            if let Some(key) = pressed_key {
                match key {
                    "Delete" => self.unbind(action, true),
                    "Escape" | "Esc" => {
                        self.selected = None;
                        self.status = format!("done with {action}");
                    }
                    _ => self.add_key(action, key),
                }
                ctx.request_repaint();
            }
        } else if let Some(key) = pressed_key {
            self.flash = conf::actions_for_key(&self.text, key);
            if !self.flash.is_empty() {
                self.flash_until = now + 1.2;
            }
            self.status = if self.flash.is_empty() {
                format!("{key} binds nothing")
            } else {
                format!("{key} lights: {}", self.flash.join(", "))
            };
            ctx.request_repaint();
        }
        if self.flash_until > now {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        let aim = self.aim_on();
        let mut sens = self.sensitivity();
        let mut aim_clicked = false;
        let mut sens_wanted = None;
        let status = self.status.clone();
        let path = self.path.display().to_string();

        egui::TopBottomPanel::top("bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("VIctory keybinds").size(19.0).color(PINK));
                ui.label(RichText::new(path).size(11.5).color(DIM));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if !status.is_empty() {
                        ui.label(RichText::new(status).size(13.0).color(CYAN));
                    }
                });
            });
            ui.horizontal(|ui| {
                let toggle = ui.add_sized(
                    [112.0, 22.0],
                    egui::Button::new(
                        RichText::new(if aim { "mouse aim: on" } else { "mouse aim: off" })
                            .size(12.5)
                            .color(if aim { CYAN } else { DIM }),
                    )
                    .fill(CHIP_HI)
                    .corner_radius(ROUND - 4.0)
                    .stroke(Stroke::new(1.0_f32, if aim { CYAN } else { EDGE })),
                );
                aim_clicked = toggle.clicked();
                ui.label(RichText::new("drag speed").size(11.5).color(DIM));
                let dv = ui.add_sized(
                    [70.0, 22.0],
                    egui::DragValue::new(&mut sens)
                        .speed(0.01)
                        .range(0.01..=2.0),
                );
                if dv.dragged() {
                    sens_wanted = Some(sens);
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let hint = if listening.is_some() {
                        "keys add to the box · click it with a mouse button to bind that · Delete unbinds · Esc ends"
                    } else {
                        "click a box, then press keys or mouse buttons · a bare keypress lights what wears it · right-click unbinds"
                    };
                    ui.label(
                        RichText::new(hint)
                            .size(11.5)
                            .color(if listening.is_some() { PINK } else { DIM }),
                    );
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let panel = ui.max_rect();
            let (response, painter) = ui.allocate_painter(panel.size(), Sense::click());

            // The dusk: bands from violet sky to the horizon's ember.
            let bands = 36;
            let edge = 0.55;
            for b in 0..bands {
                let t = b as f32 / (bands - 1) as f32;
                let c = if t < edge {
                    mix(SKY_HI, SKY_MID, t / edge)
                } else {
                    mix(SKY_MID, SKY_LO, (t - edge) / (1.0 - edge))
                };
                let y0 = panel.min.y + t * panel.height();
                painter.rect_filled(
                    Rect::from_min_max(pos2(panel.min.x, y0 - 1.0), pos2(panel.max.x, y0 + panel.height() / bands as f32 + 2.0)),
                    0.0,
                    c,
                );
            }
            let sun = pos2(panel.center().x, panel.min.y + panel.height() * 0.40);
            for (i, r) in [320.0, 240.0, 170.0, 110.0].into_iter().enumerate() {
                let a = [10u8, 12, 15, 18][i];
                painter.circle_filled(sun, r, Color32::from_rgba_unmultiplied(SUN.r(), SUN.g(), SUN.b(), a));
            }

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
                let flashing = self.flash.contains(action);
                let is_rs = RIGHT_STICK.contains(action);

                if selected {
                    painter.rect_stroke(
                        chip.expand(2.5),
                        ROUND + 3.0,
                        Stroke::new(5.0_f32, SUN.gamma_multiply(0.35)),
                        StrokeKind::Middle,
                    );
                }
                let stroke = if selected {
                    Stroke::new(2.2_f32, PINK)
                } else if flashing {
                    Stroke::new(2.2_f32, CYAN)
                } else {
                    Stroke::new(1.0_f32, EDGE)
                };
                let fill = if selected {
                    CHIP_HI
                } else if flashing {
                    CHIP_LIT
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
                    (i, pos2(i.x, i.y + 24.0))
                } else if chip.min.y >= image.max.y {
                    let i = pos2(chip.center().x, chip.min.y);
                    (i, pos2(i.x, i.y - 24.0))
                } else {
                    let left_side = chip.center().x < panel.center().x;
                    let i = if left_side {
                        pos2(chip.max.x, chip.center().y)
                    } else {
                        pos2(chip.min.x, chip.center().y)
                    };
                    (i, pos2(i.x + if left_side { 24.0 } else { -24.0 }, i.y))
                };
                let color = if flashing {
                    CYAN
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

        // The file is the state; the bar controls read and write it.
        if aim_clicked {
            let next = if aim { "off" } else { "on" };
            conf::set_option(&mut self.text, "Mouse", next);
            self.status = format!("mouse aim {next}");
            self.write();
        }
        if let Some(v) = sens_wanted {
            let v = (v * 100.0).round() / 100.0;
            conf::set_option(&mut self.text, "MouseSensitivity", &format!("{v:.2}"));
            self.status = format!("drag speed = {v:.2}");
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
            .with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "VIctory keybinds editor",
        options,
        Box::new(|cc| Ok(Box::new(Editor::new(cc)))),
    )
}
