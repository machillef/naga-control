#![windows_subsystem = "windows"]
mod ble;
use ble::{Binding, Edit, Job, Light, State};
use eframe::egui::*;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
const MAX_LAYOUT: Vec2 = vec2(1120., 670.);
const SIDEBAR: Color32 = Color32::from_rgb(19, 25, 34);
const MINT: Color32 = Color32::from_rgb(105, 240, 183);
const BG: Color32 = Color32::from_rgb(14, 17, 23);
const CARD: Color32 = Color32::from_rgb(25, 30, 39);
const TRACK: Color32 = Color32::from_rgb(58, 71, 88);
const MUTED: Color32 = Color32::from_rgb(155, 170, 187);
const TEXT: Color32 = Color32::from_rgb(232, 239, 246);
const ZONES: [&str; 3] = ["Wheel", "Logo", "Side panel"];
const TABS: [&str; 5] = ["Sensitivity", "Lighting", "Buttons", "Performance", "Power"];
const KEYS: [&str; 66] = [
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "0",
    "Enter",
    "Esc",
    "Backspace",
    "Tab",
    "Space",
    "-",
    "=",
    "[",
    "]",
    "Backslash",
    "Non-US #",
    ";",
    "Quote",
    "Grave",
    ",",
    ".",
    "/",
    "Caps Lock",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
];
fn key_name(k: u8) -> &'static str {
    KEYS.get(k.wrapping_sub(4) as usize)
        .copied()
        .unwrap_or("Other")
}
const ACTIONS: [(&str, [u8; 7]); 5] = [
    ("Back  /  Mouse 4", [1, 1, 4, 0, 0, 0, 0]),
    ("Forward  /  Mouse 5", [1, 1, 5, 0, 0, 0, 0]),
    ("DPI Up", [6, 1, 1, 0, 0, 0, 0]),
    ("DPI Down", [6, 1, 2, 0, 0, 0, 0]),
    ("Middle click", [1, 1, 3, 0, 0, 0, 0]),
];
fn describe(b: [u8; 7]) -> String {
    if let Some((name, _)) = ACTIONS.iter().find(|(_, raw)| *raw == b) {
        return name.to_string();
    }
    match b {
        [2, 1 | 2, m @ 0..=7, k @ 4..=69, 0, 0, 0] => format!(
            "{}{}{}{}",
            if m & 1 != 0 { "Ctrl + " } else { "" },
            if m & 2 != 0 { "Shift + " } else { "" },
            if m & 4 != 0 { "Alt + " } else { "" },
            key_name(k)
        ),
        [1, 1, k, ..] => format!("Mouse {k}"),
        _ => format!("Custom · {:02X?}", &b[..4]),
    }
}
fn card() -> Frame {
    Frame::new().fill(CARD).corner_radius(16).inner_margin(22)
}
fn footer(ui: &mut Ui) {
    let gap = ui.available_height() - 63.;
    if gap > 0. {
        ui.add_space(gap)
    }
    ui.separator();
}
fn field(ui: &mut Ui, name: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(102., 28.), Sense::hover());
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(15.),
        MUTED,
    );
}
fn action(ui: &mut Ui, text: &str) -> bool {
    let (ink, fill) = if ui.is_enabled() {
        (Color32::from_rgb(12, 44, 38), MINT)
    } else {
        (TEXT, Color32::from_rgb(57, 69, 86))
    };
    ui.add_sized(
        [156., 36.],
        Button::new(
            RichText::new(text)
                .font(FontId::proportional(16.))
                .color(ink),
        )
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(8),
    )
    .clicked()
}
fn preset_path(address: u64, zone: usize) -> std::io::Result<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    let root = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })
        .ok_or_else(|| std::io::Error::other("Missing home directory"))?;
    #[cfg(windows)]
    let root = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| std::io::Error::other("Missing LOCALAPPDATA"))?;
    Ok(root
        .join("NagaControl")
        .join(format!("{address:012X}-{zone}.rgb")))
}
fn save_preset(address: u64, zone: usize, light: Light) -> std::io::Result<()> {
    let path = preset_path(address, zone)?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let data = light.preset();
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, data)
        .and_then(|()| std::fs::rename(&temp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
}
struct Report {
    job: Job,
    state: Result<State, String>,
    partial: Option<Light>,
    steps: Vec<(String, f64)>,
    ms: f64,
}
fn execute(session: &mut ble::Connection, job: Job) -> Report {
    let now = Instant::now();
    let mut steps = vec![];
    let mut partial = None;
    let state = session.run(job, &mut steps, &mut partial).map_err(|e| {
        if e.downcast_ref::<mpsc::RecvTimeoutError>() == Some(&mpsc::RecvTimeoutError::Timeout) {
            "Bluetooth timed out. Wake the mouse and try again.".into()
        } else {
            e.to_string()
        }
    });
    Report {
        job,
        state,
        partial,
        steps,
        ms: now.elapsed().as_secs_f64() * 1000.,
    }
}
type Request = (Job, mpsc::Sender<Report>, Context);
const NAV: [[u8; 7]; 2] = [ACTIONS[1].1, ACTIONS[0].1];
const ORIGINAL: [[u8; 7]; 2] = [ACTIONS[2].1, ACTIONS[3].1];
const CONFLICT: &str = "Mouse or settings changed. Drafts held. Refresh to discard them.";
struct App {
    worker: Option<mpsc::Sender<Request>>,

    photos: Option<[TextureHandle; 2]>,
    side_view: bool,
    last: Option<Report>,
    baseline: Option<State>,
    pending: Option<(Job, mpsc::Receiver<Report>)>,
    closing: bool,
    next: Instant,
    tab: usize,
    slot: u8,
    zone: usize,
    dpi: [[String; 2]; 5],
    selected: usize,
    advanced_dpi: bool,
    sleep_draft: Option<u16>,
    sleep_original: Option<u16>,
    linked: [bool; 5],
    drafts: [Light; 3],
    unsaved: std::collections::BTreeMap<(u64, usize), Light>,
    colors: [[u8; 3]; 3],
    mapping: usize,
    key: u8,
    mods: [bool; 3],
    undo: Option<(u64, u8, Binding, Binding)>,
    message: String,
    mapping_dirty: bool,
}
impl Default for App {
    fn default() -> Self {
        Self {
            worker: None,
            photos: None,
            side_view: false,
            last: None,
            baseline: None,
            pending: None,
            closing: false,
            next: Instant::now(),
            tab: 0,
            slot: 11,
            zone: 0,
            dpi: Default::default(),
            selected: 0,
            advanced_dpi: false,
            sleep_draft: None,
            sleep_original: None,
            linked: [true; 5],
            colors: [[105, 240, 183]; 3],
            drafts: [Light {
                effect: [0; 10],
                brightness: 0,
            }; 3],
            mapping: 0,
            key: 4,
            mods: [false; 3],
            undo: None,
            unsaved: Default::default(),
            message: String::new(),
            mapping_dirty: false,
        }
    }
}
impl App {
    fn request(&mut self, ctx: &Context, edit: Option<Edit>) {
        if self.pending.is_some() {
            return;
        }
        let job = Job {
            slot: self.slot,
            edit,
        };
        let (tx, rx) = mpsc::channel();
        let worker = self.worker.get_or_insert_with(|| {
            let (sender, work) = mpsc::channel::<Request>();
            std::thread::spawn(move || {
                let mut session = ble::Connection::default();
                while let Ok((job, reply, ctx)) = work.recv() {
                    if reply.send(execute(&mut session, job)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
            sender
        });
        self.pending = Some((job, rx));
        self.message = if matches!(edit, None | Some(Edit::Select)) {
            "Reading mouse settings…"
        } else {
            "Applying and verifying…"
        }
        .into();
        if worker.send((job, tx, ctx.clone())).is_err() {
            self.worker = None
        }
    }
    fn reset_mapping(&mut self, live: [u8; 7]) {
        self.mapping = ACTIONS
            .iter()
            .position(|(_, raw)| *raw == live)
            .unwrap_or_else(|| match live {
                [2, 1 | 2, 0..=7, 4..=69, 0, 0, 0] => ACTIONS.len(),
                _ => ACTIONS.len() + 1,
            });
        self.key = if self.mapping == ACTIONS.len() {
            live[3]
        } else {
            4
        };
        self.mods =
            std::array::from_fn(|i| self.mapping == ACTIONS.len() && live[2] & (1 << i) != 0);
        self.mapping_dirty = false;
    }
    fn dirty(&self, s: State) -> bool {
        self.mapping_dirty
            || self.sleep_draft.is_some()
            || self
                .drafts
                .iter()
                .zip(&s.lights)
                .any(|(d, l)| !d.equivalent(l))
            || self.dpi_dirty(s)
    }
    fn dpi_dirty(&self, s: State) -> bool {
        s.table.is_some_and(|t| {
            self.selected != t.active() || (0..t.count()).any(|i| self.dpi_axes(i) != t.axes(i))
        })
    }
    fn accept(&mut self, mut r: Report) {
        self.next = Instant::now() + Duration::from_secs(60);
        let edit = r.job.edit;
        let recovery = self
            .baseline
            .filter(|old| edit.is_none() && self.dirty(*old));
        if let (Some(old), Ok(fresh)) = (recovery, &r.state)
            && (old.address != fresh.address
                || (self.dpi_dirty(old) && old.table != fresh.table)
                || (self.mapping_dirty && old.binding != fresh.binding)
                || (self.sleep_draft.is_some()
                    && self
                        .sleep_original
                        .or(old.sleep_minutes)
                        .zip(fresh.sleep_minutes)
                        .is_some_and(|(old, fresh)| old != fresh))
                || (0..3).any(|i| {
                    !self.drafts[i].equivalent(&old.lights[i])
                        && !old.lights[i].equivalent(&fresh.lights[i])
                }))
        {
            r.state = Err(CONFLICT.into());
        }
        match &r.state {
            Ok(s) => {
                if matches!(edit, Some(Edit::Sleep(..))) || self.baseline.is_none() {
                    self.sleep_draft = None;
                    self.sleep_original = None;
                }
                if cfg!(target_os = "linux") && !s.receiver && matches!(self.tab, 1 | 2) {
                    self.tab = 0;
                }
                if (matches!(edit, Some(Edit::Dpi(..)))
                    || (edit.is_none() && !recovery.is_some_and(|old| self.dpi_dirty(old))))
                    && let Some(t) = s.table
                {
                    self.selected = t.active();
                    for i in 0..t.count() {
                        let [x, y] = t.axes(i);
                        self.linked[i] = x == y;
                        self.dpi[i] = [x.to_string(), y.to_string()];
                    }
                }
                for (i, l) in s.lights.iter().enumerate() {
                    if matches!(edit,Some(Edit::Rgb(zone,..)) if zone==i)
                        || self
                            .baseline
                            .is_none_or(|old| self.drafts[i].equivalent(&old.lights[i]))
                    {
                        self.drafts[i] = *l;
                        if l.effect[0] == 1 {
                            self.colors[i].copy_from_slice(&l.effect[4..7]);
                        }
                    }
                }
                if !matches!(edit, Some(Edit::Dpi(..) | Edit::Rgb(..) | Edit::Sleep(..)))
                    && !(recovery.is_some() && self.mapping_dirty)
                {
                    self.reset_mapping(s.binding.live);
                }
                if let Some(Edit::Button(_, old, new)) = edit {
                    self.undo = Some((s.address, r.job.slot, old, new))
                }
                if let Some(Edit::Pair(before, _)) = edit
                    && let Some((address, slot @ (11 | 12), ..)) = self.undo
                    && address == s.address
                    && before[(slot - 11) as usize] != s.top[(slot - 11) as usize]
                {
                    self.undo = None
                }
                self.baseline = Some(*s);
                self.message = if matches!(edit, None | Some(Edit::Select)) {
                    "Settings read from the mouse"
                } else {
                    "Verified on the mouse"
                }
                .into();
                if let Some(Edit::Rgb(zone, ..)) = edit {
                    self.save_verified(s.address, zone, s.lights[zone]);
                }
            }
            Err(e) => {
                self.message.clone_from(e);
                if let (Some(Edit::Rgb(zone, ..)), Some(light), Some(old)) =
                    (edit, r.partial, &mut self.baseline)
                {
                    old.lights[zone] = light;
                    self.drafts[zone] = light;
                    let address = old.address;
                    self.save_verified(address, zone, light);
                }
            }
        }
        self.last = Some(r);
    }
    fn save_verified(&mut self, address: u64, zone: usize, light: Light) {
        let key = (address, zone);
        self.unsaved.remove(&key);
        if Light::from_preset(&light.preset()).is_none() {
            self.closing = false;
            self.message = "Lighting applied. This effect cannot be saved locally.".into();
            return;
        }
        match save_preset(address, zone, light) {
            Ok(()) => {
                self.message = "Verified preset saved on this PC".into();
            }
            Err(e) => {
                self.unsaved.insert(key, light);
                self.message = format!("Lighting applied, but local save failed: {e}");
            }
        }
    }
    fn dpi_axes(&self, i: usize) -> [u16; 2] {
        self.dpi[i]
            .each_ref()
            .map(|v| v.trim().parse().unwrap_or(0))
    }
    fn power(&mut self, ui: &mut Ui, s: State) {
        ui.heading("Power management");
        let Some(current) = s.sleep_minutes else {
            ui.colored_label(
                MUTED,
                "Sleep timer unavailable. Wake the mouse and refresh.",
            );
            return;
        };
        let mut minutes = self.sleep_draft.unwrap_or(current);
        ui.colored_label(MUTED, "Choose how long the mouse stays awake when idle.");
        ui.add_space(15.);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Sleep after").font(heading(18.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{minutes} min"))
                        .font(heading(24.))
                        .color(MINT),
                );
            });
        });
        ui.spacing_mut().slider_width = ui.available_width();
        ui.add(
            Slider::new(&mut minutes, 1..=15)
                .show_value(false)
                .trailing_fill(true),
        );
        ui.columns(4, |columns| {
            for (column, n) in columns.iter_mut().zip([1, 5, 10, 15]) {
                let preset = Button::new(format!("{n} min")).selected(minutes == n);
                if column
                    .add_sized([column.available_width(), 32.], preset)
                    .clicked()
                {
                    minutes = n;
                }
            }
        });
        if minutes == current {
            self.sleep_draft = None;
            self.sleep_original = None;
        } else {
            self.sleep_draft = Some(minutes);
            self.sleep_original = Some(self.sleep_original.unwrap_or(current));
        }
        ui.add_space(12.);
        ui.colored_label(MUTED, "Longer timers reduce wake-ups and use more battery.");
        footer(ui);
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(self.sleep_draft.is_some(), |ui| action(ui, "Apply timer"))
                .inner
            {
                self.request(ui.ctx(), Some(Edit::Sleep(current, minutes)));
            }
            if minutes == current {
                ui.colored_label(MUTED, format!("On mouse  ·  {current} min"));
            } else {
                ui.colored_label(MINT, format!("{current} min → {minutes} min"));
            }
        });
    }
    fn sensitivity(&mut self, ui: &mut Ui, s: State) {
        ui.heading("DPI stages");
        let Some(table) = s.table else {
            ui.colored_label(
                MUTED,
                "Unsupported DPI report. Other controls are available.",
            );
            return;
        };
        ui.horizontal(|ui| {
            ui.colored_label(
                MUTED,
                if self.advanced_dpi {
                    "X is horizontal. Y is vertical. Link uses X for both."
                } else {
                    "Choose a stage and set its sensitivity."
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.selectable_label(self.advanced_dpi, "Advanced").clicked() {
                    self.advanced_dpi = !self.advanced_dpi;
                }
            });
        });
        ui.add_space(5.);
        let mut next = table;
        let mut invalid = None;
        let row_width = ui.available_width() - 20.;
        let mut edited = 0;
        ui.visuals_mut().selection.bg_fill = Color32::from_rgb(66, 169, 140);
        for i in 0..table.count() {
            let selected = self.selected == i;
            let tint = if selected {
                Color32::from_rgb(24, 56, 55)
            } else {
                Color32::TRANSPARENT
            };
            Frame::new()
                .fill(tint)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.;
                        let split = self.advanced_dpi || !self.linked[i];
                        ui.allocate_ui_with_layout(
                            vec2(80., 32.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.set_width(80.);
                                if selected {
                                    ui.spacing_mut().icon_width_inner = 12.;
                                    ui.visuals_mut().widgets.inactive.fg_stroke.color = MINT;
                                }
                                if ui.radio(selected, format!("Stage {}", i + 1)).clicked() {
                                    self.selected = i;
                                }
                            },
                        );
                        let status = if i == table.active() {
                            "Active"
                        } else if selected {
                            "Next"
                        } else {
                            ""
                        };
                        let badge = ui.add_sized(
                            [48., 24.],
                            Label::new(
                                RichText::new(status)
                                    .size(13.)
                                    .color(if i == table.active() { MINT } else { TEXT }),
                            ),
                        );
                        if selected && i != table.active() {
                            badge.on_hover_text("Active after Apply DPI");
                        }
                        ui.spacing_mut().slider_width = if split {
                            (row_width - 374.) / 2.
                        } else {
                            row_width - 266.
                        };
                        for axis in 0..if split { 2 } else { 1 } {
                            ui.colored_label(MUTED, if split { ["X", "Y"][axis] } else { "DPI" });
                            ui.add_enabled_ui(axis == 0 || !self.linked[i], |ui| {
                                let value = &mut self.dpi[i][axis];
                                let original = table.axes(i)[axis];
                                let changed = value.trim().parse() != Ok(original);
                                if !ui.is_enabled() {
                                    ui.multiply_opacity(0.65);
                                    ui.visuals_mut().widgets.inactive.fg_stroke = Stroke::NONE;
                                    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                                }
                                let input = ui.add_sized(
                                    [if split { 60. } else { 80. }, 32.],
                                    TextEdit::singleline(value)
                                        .margin(Margin::symmetric(7, 2))
                                        .text_color(if changed { MINT } else { TEXT })
                                        .background_color(Color32::from_rgb(8, 12, 18))
                                        .font(TextStyle::Monospace)
                                        .char_limit(12)
                                        .vertical_align(Align::Center),
                                );
                                let mut dpi =
                                    value.trim().parse::<u16>().unwrap_or(0).clamp(100, 50000);
                                if ui
                                    .add(
                                        Slider::new(&mut dpi, 100..=50000)
                                            .logarithmic(true)
                                            .show_value(false)
                                            .trailing_fill(true),
                                    )
                                    .changed()
                                {
                                    *value = dpi.to_string();
                                }
                                if changed {
                                    input.on_hover_text(format!("On mouse: {original} DPI"));
                                }
                            });
                        }
                        if self.advanced_dpi {
                            ui.checkbox(
                                &mut self.linked[i],
                                RichText::new("Link").size(13.).color(MUTED),
                            )
                            .on_hover_text("Use X for both axes");
                        }
                        if self.linked[i] {
                            let [x, y] = &mut self.dpi[i];
                            y.clone_from(x);
                        }
                    });
                });
            let axes = self.dpi_axes(i);
            edited += usize::from(axes != table.axes(i));
            if let Err(e) = next.set(i, axes) {
                invalid.get_or_insert(format!("Stage {} · {e}", i + 1));
            }
        }
        next.activate(self.selected);
        footer(ui);
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(invalid.is_none() && next != table, |ui| {
                    action(ui, "Apply DPI")
                })
                .inner
            {
                self.request(ui.ctx(), Some(Edit::Dpi(table, next)))
            }
            if let Some(error) = invalid {
                ui.colored_label(Color32::from_rgb(255, 192, 105), error);
                return;
            }
            ui.colored_label(MUTED, "100 – 50,000 DPI");
            if edited > 0 {
                ui.colored_label(
                    MINT,
                    if edited == 1 {
                        "1 stage edited".into()
                    } else {
                        format!("{edited} stages edited")
                    },
                );
            }
        });
    }
    fn lighting(&mut self, ui: &mut Ui, s: State) {
        ui.heading("RGB lighting");
        ui.add_space(6.);
        ui.horizontal(|ui| {
            field(ui, "Zone");
            for (i, z) in ZONES.iter().enumerate() {
                let mut label = text::LayoutJob::default();
                let font = TextStyle::Button.resolve(ui.style());
                label.append(z, 0., TextFormat::simple(font.clone(), TEXT));
                let dot = if !self.drafts[i].equivalent(&s.lights[i]) {
                    MINT
                } else {
                    Color32::TRANSPARENT
                };
                label.append(" •", 0., TextFormat::simple(font, dot));
                ui.selectable_value(&mut self.zone, i, label);
            }
        });
        let i = self.zone;
        let d = &mut self.drafts[i];
        ui.horizontal(|ui| {
            field(ui, "Effect");
            for (m, n) in [(1, "Static"), (3, "Spectrum"), (4, "Wave"), (0, "Off")] {
                if ui.selectable_label(d.effect[0] == m, n).clicked() && d.effect[0] != m {
                    let [r, g, b] = self.colors[i];
                    *d = Light::from_preset(&[m, d.brightness, r, g, b]).unwrap();
                }
            }
        });
        ui.add_space(5.);
        if d.effect[0] == 1 {
            ui.horizontal(|ui| {
                field(ui, "Color");

                for c in [
                    [105, 240, 183],
                    [62, 165, 255],
                    [166, 111, 255],
                    [255, 84, 144],
                    [255, 181, 51],
                    [255, 255, 255],
                ] {
                    let (r, tap) = ui.allocate_exact_size(vec2(30., 30.), Sense::click());
                    if tap.clicked() {
                        self.colors[i] = c
                    }
                    ui.painter().circle_stroke(
                        r.center(),
                        12.,
                        Stroke::new(1_f32, Color32::from_gray(87)),
                    );
                    ui.painter().circle_filled(
                        r.center(),
                        11.,
                        Color32::from_rgb(c[0], c[1], c[2]),
                    );
                    if self.colors[i] == c || tap.hovered() {
                        ui.painter()
                            .circle_stroke(r.center(), 14., Stroke::new(1.5_f32, TEXT));
                    }
                }
                ui.menu_button("Custom", |ui| {
                    let [r, g, b] = self.colors[i];
                    let mut c = Color32::from_rgb(r, g, b);
                    if color_picker::color_picker_color32(ui, &mut c, color_picker::Alpha::Opaque) {
                        self.colors[i] = [c.r(), c.g(), c.b()]
                    }
                });
            });
            d.effect[4..7].copy_from_slice(&self.colors[i]);
        } else {
            ui.colored_label(MUTED, "Choose Static to set a custom color.");
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            field(ui, "Brightness");
            ui.monospace(format!("{}%", (d.brightness as u16 * 100 + 127) / 255));
        });
        ui.spacing_mut().slider_width = ui.available_width().min(610.);
        ui.visuals_mut().selection.bg_fill = Color32::from_rgb(51, 132, 113);
        ui.add(
            Slider::new(&mut d.brightness, 0..=255)
                .show_value(false)
                .trailing_fill(true),
        );
        ui.separator();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            field(ui, "On mouse");
            for (zone, light) in ZONES.iter().zip(s.lights) {
                ui.label(*zone);
                let (rect, response) = ui.allocate_exact_size(vec2(14., 14.), Sense::hover());
                let center = rect.center();
                let [_, _, _, _, r, g, b, ..] = light.effect;
                let label = match light.effect[0] {
                    1 => {
                        ui.painter()
                            .circle_filled(center, 6., Color32::from_rgb(r, g, b));
                        format!("Static #{r:02X}{g:02X}{b:02X}")
                    }
                    0 => "Off".into(),
                    3 => "Spectrum".into(),
                    4 => "Wave".into(),
                    _ => "Unknown effect".into(),
                };
                ui.painter()
                    .circle_stroke(center, 6., Stroke::new(1_f32, MUTED));
                if light.effect[0] == 0 {
                    ui.painter().line_segment(
                        [center - vec2(4., 4.), center + vec2(4., 4.)],
                        Stroke::new(1_f32, MUTED),
                    );
                }
                response.on_hover_text(label);
                ui.monospace(format!("{}%", (light.brightness as u16 * 100 + 127) / 255));
                ui.add_space(6.);
            }
        });
        ui.colored_label(
            MUTED,
            "Effects may affect all zones. Load saved after a reset.",
        );
        footer(ui);
        let next = *d;
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(!next.equivalent(&s.lights[i]), |ui| {
                    action(ui, "Apply lighting")
                })
                .inner
            {
                self.request(ui.ctx(), Some(Edit::Rgb(i, s.lights[i], next)))
            }
            if let Some(&light) = self.unsaved.get(&(s.address, i))
                && ui
                    .button("Retry save")
                    .on_hover_text(
                        "Save the last verified effect on this PC without writing to the mouse.",
                    )
                    .clicked()
            {
                self.save_verified(s.address, i, light);
            }
            if ui
                .add_enabled(next.equivalent(&s.lights[i]), Button::new("Load saved"))
                .on_hover_text("Preview this zone’s last preset from this PC.")
                .clicked()
            {
                let saved = preset_path(s.address, i)
                    .and_then(std::fs::read)
                    .ok()
                    .as_deref()
                    .and_then(Light::from_preset);
                if let Some(light) = saved {
                    self.drafts[i] = light;
                    if light.effect[0] == 1 {
                        self.colors[i].copy_from_slice(&light.effect[4..7]);
                    }
                    self.message = if light.equivalent(&s.lights[i]) {
                        "Saved preset already active"
                    } else {
                        "Preset loaded · Apply lighting to restore it"
                    }
                    .into();
                } else {
                    self.message = format!("No readable preset for {} on this PC", ZONES[i]);
                }
            }
            let count = self
                .drafts
                .iter()
                .zip(s.lights)
                .filter(|(draft, live)| !draft.equivalent(live))
                .count();
            if count > 0 {
                ui.colored_label(MINT, format!("• {count} pending"));
            }
        });
    }
    fn buttons(&mut self, ui: &mut Ui, s: State) {
        ui.horizontal(|ui| {
            ui.heading("Button mapping");
            ui.colored_label(MUTED, "Changes are saved to the mouse.");
        });
        ui.add_space(6.);
        ui.horizontal(|ui| {
            let reset = s.top == NAV.map(Binding::both);
            field(ui, "Quick preset");
            if ui
                .add_enabled(
                    !self.mapping_dirty,
                    Button::new(if reset {
                        "Restore DPI Up / Down"
                    } else {
                        "Set top buttons to Forward / Back"
                    }),
                )
                .on_hover_text("Save both mappings to the mouse")
                .clicked()
            {
                self.request(
                    ui.ctx(),
                    Some(Edit::Pair(s.top, if reset { ORIGINAL } else { NAV })),
                );
            }
        });
        let slot = self.slot;
        ui.add_space(4.);
        ui.horizontal(|ui| {
            field(ui, "Button");
            ui.add_enabled_ui(!self.mapping_dirty, |ui| {
                ComboBox::from_id_salt("control")
                    .width(245.)
                    .selected_text(button_name(slot))
                    .show_ui(ui, |ui| {
                        for id in [11, 12, 3, 4, 5].into_iter().chain(64..76).chain(80..86) {
                            ui.selectable_value(&mut self.slot, id, button_name(id));
                        }
                    });
            });
            if slot != self.slot {
                self.side_view = self.slot >= 64 || self.slot == 4 || self.slot == 5;
                self.request(ui.ctx(), Some(Edit::Select));
            }
            if s.binding.live != s.binding.stored {
                ui.colored_label(MUTED, "Live only")
                    .on_hover_text(format!("Stored: {}", describe(s.binding.stored)));
            } else if self.mapping_dirty && !matches!(self.slot, 11 | 12) {
                ui.colored_label(MUTED, format!("Was: {}", describe(s.binding.live)));
            }
        });
        ui.add_space(6.);
        let unknown = self.mapping > ACTIONS.len();
        ui.horizontal(|ui| {
            field(ui, "Assign to");
            ComboBox::from_id_salt("mapping")
                .width(245.)
                .selected_text(if unknown {
                    "Keep custom binding"
                } else {
                    ACTIONS
                        .get(self.mapping)
                        .map_or("Keyboard shortcut", |a| a.0)
                })
                .show_ui(ui, |ui| {
                    for (i, label) in ACTIONS
                        .iter()
                        .map(|a| a.0)
                        .chain(["Keyboard shortcut"])
                        .enumerate()
                    {
                        ui.selectable_value(&mut self.mapping, i, label);
                    }
                });
        });
        if self.mapping == ACTIONS.len() {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 32.;
                field(ui, "Shortcut");
                for (i, label) in ["Ctrl", "Shift", "Alt"].iter().enumerate() {
                    if ui
                        .add(Button::new(*label).selected(self.mods[i]).corner_radius(5))
                        .clicked()
                    {
                        self.mods[i] = !self.mods[i];
                    }
                }
                ComboBox::from_id_salt("key")
                    .width(120.)
                    .selected_text(key_name(self.key))
                    .show_ui(ui, |ui| {
                        for (i, name) in KEYS.iter().enumerate() {
                            ui.selectable_value(&mut self.key, i as u8 + 4, *name);
                        }
                    });
            });
        }
        ui.add_space(10.);
        ui.separator();
        for (id, label) in [(11, "Front"), (12, "Rear")] {
            ui.horizontal(|ui| {
                field(ui, label);
                ui.label(describe(s.top[(id - 11) as usize].live));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.slot == id {
                        ui.colored_label(MINT, "Selected");
                    } else if ui
                        .add_enabled(!self.mapping_dirty, Button::new("Edit"))
                        .clicked()
                    {
                        self.slot = id;
                        self.side_view = false;
                        self.request(ui.ctx(), Some(Edit::Select));
                    }
                });
            });
        }
        footer(ui);
        ui.horizontal(|ui| {
            let mods = self.mods[0] as u8 + 2 * self.mods[1] as u8 + 4 * self.mods[2] as u8;
            let raw = match self.mapping {
                i if i == ACTIONS.len() => match s.binding.live {
                    [2, 1, m, key, 0, 0, 0] if (m, key) == (mods, self.key) => s.binding.live,
                    _ => [2, 2, mods, self.key, 0, 0, 0],
                },
                i => ACTIONS.get(i).map_or(s.binding.live, |a| a.1),
            };
            self.mapping_dirty = raw != s.binding.live;
            let new = Binding::both(raw);
            let ready = (self.mapping_dirty || s.binding.live != s.binding.stored)
                && new != s.binding
                && !unknown
                && self.pending.is_none();
            if ui
                .add_enabled_ui(ready, |ui| action(ui, "Apply mapping"))
                .inner
            {
                self.request(ui.ctx(), Some(Edit::Button(s.address, s.binding, new)))
            }
            if self.mapping_dirty && ui.button("Discard").clicked() {
                self.reset_mapping(s.binding.live)
            }
            if let Some((address, id, old, applied)) = self.undo
                && address == s.address
                && s.binding == applied
                && id == slot
                && !self.mapping_dirty
                && ui.button("Undo last change").clicked()
            {
                self.request(ui.ctx(), Some(Edit::Button(s.address, s.binding, old)))
            }
        });
    }
    fn perf(&self, ui: &mut Ui) {
        ui.visuals_mut().extreme_bg_color = TRACK;
        ui.heading("Connection trace");
        if let Some(r) = &self.last {
            ui.label(format!("Last operation    {:.1} ms", r.ms));
            let failed = r.state.is_err();
            let max = r.steps.iter().map(|x| x.1).fold(1., f64::max);
            ScrollArea::vertical()
                .max_height((ui.available_height() - 68.).max(260.))
                .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysVisible)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y -= 4.;
                    for (i, (k, v)) in r.steps.iter().enumerate() {
                        let warn = failed && i + 1 == r.steps.len();
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(150., 18.), Sense::hover());
                            ui.painter().text(
                                r.left_center(),
                                Align2::LEFT_CENTER,
                                k,
                                FontId::proportional(15.),
                                TEXT,
                            );
                            ui.add(
                                ProgressBar::new((v / max) as f32)
                                    .desired_width((ui.available_width() - 110.).max(195.))
                                    .desired_height(8.)
                                    .corner_radius(4)
                                    .fill(if warn {
                                        Color32::from_rgb(246, 176, 102)
                                    } else {
                                        MINT
                                    }),
                            );
                            ui.monospace(format!("{v:.1} ms"));
                        });
                    }
                });
            footer(ui);
            if ui.button("Copy trace").clicked() {
                ui.ctx().copy_text(format!(
                    "{}\nTotal {:.2} ms\n{}",
                    r.state.as_ref().map(|_| "OK").unwrap_or_else(|e| e),
                    r.ms,
                    r.steps
                        .iter()
                        .map(|(n, t)| format!("{n} {t:.2} ms"))
                        .collect::<Vec<_>>()
                        .join("\n")
                ))
            }
        }
    }
}
fn button_name(slot: u8) -> String {
    match slot {
        11 => "Top · Front".into(),
        12 => "Top · Rear".into(),
        64..=75 => format!("12-button plate    /    Button {}", slot - 63),
        80..=85 => format!("6-button plate    /    Button {}", slot - 79),
        5 => "2-button plate    /    Forward".into(),
        4 => "2-button plate    /    Back".into(),
        _ => "Wheel    /    Middle click".into(),
    }
}
impl App {
    fn device(&mut self, ui: &mut Ui, s: Option<State>, extra: f32) {
        let photos = self.photos.get_or_insert_with(|| {
            [
                ("Top", include_bytes!("../assets/mouse-top.png").as_slice()),
                (
                    "Plates",
                    include_bytes!("../assets/mouse-plates.png").as_slice(),
                ),
            ]
            .map(|(name, data)| {
                let mut img = image::load_from_memory(data).unwrap().into_rgba8();
                let (w, h) = img.dimensions();
                let fade_width = w.min(h) as f32 * 0.05;
                for (x, y, pixel) in img.enumerate_pixels_mut() {
                    let inset = x.min(w - 1 - x).min(y.min(h - 1 - y));
                    let edge_fade = (inset as f32 / fade_width).min(1.);
                    for (channel, base) in pixel.0[..3].iter_mut().zip(SIDEBAR.to_array()) {
                        let base = f32::from(base);
                        *channel = (base + (*channel as f32 - base) * edge_fade).round() as u8;
                    }
                }
                ui.ctx().load_texture(
                    name,
                    ColorImage::from_rgba_unmultiplied(
                        [img.width() as usize, img.height() as usize],
                        &img,
                    ),
                    TextureOptions::LINEAR,
                )
            })
        });
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Naga V3 Pro").font(heading(19.)).color(TEXT));
            let (rect, tap) =
                ui.allocate_exact_size(vec2(ui.available_width(), 205. + extra), Sense::click());
            let interactive = self.tab == 1 && !self.side_view && s.is_some();
            if !interactive && tap.clone().on_hover_text("Switch product view").clicked() {
                self.side_view = !self.side_view
            }
            let p = ui.painter();
            let center = rect.center();
            let texture = &photos[self.side_view as usize];
            let size = texture.size_vec2();
            let scale = ((rect.width() + 36.) / size.x).min(rect.height() / size.y);
            let photo = Rect::from_center_size(center, size * scale);
            p.image(
                texture.id(),
                photo,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            if !self.side_view {
                let point = |x, y| photo.min + photo.size() * vec2(x, y);
                if interactive {
                    let scale = photo.height() / 205.;
                    for (i, (x, y, w, h)) in [
                        (0.50, 0.255, 14., 32.),
                        (0.50, 0.785, 23., 3.),
                        (0.21, 0.53, 12., 54.),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let at = point(x, y);
                        let led = Rect::from_center_size(at, vec2(w, h) * scale);
                        let hit = led.expand2(vec2(9., 10.) * scale);
                        let hovered = tap.hover_pos().is_some_and(|pos| hit.contains(pos));
                        if hovered {
                            tap.clone()
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(ZONES[i]);
                            if tap.clicked() {
                                self.zone = i;
                            }
                        }
                        let d = self.drafts[i];
                        let [r, g, b] = self.colors[i];
                        let tone = match d.effect[0] {
                            0 => Color32::BLACK,
                            1 => Color32::from_rgb(r, g, b),
                            _ => MINT,
                        };
                        let level = f32::from(d.brightness) / 255.;
                        let ink = tone.gamma_multiply(level);
                        let paint_over_highlight = |rect| {
                            p.rect_filled(rect, 2, Color32::from_gray(19));
                            p.rect_filled(rect, 2, ink);
                        };
                        if i == 0 {
                            for side in [-1., 1.] {
                                paint_over_highlight(Rect::from_center_size(
                                    at + vec2(side * 5.5 * scale, 0.),
                                    vec2(2.8, 32.) * scale,
                                ));
                            }
                        } else if i == 1 {
                            paint_over_highlight(led);
                        }
                        if tone != Color32::BLACK && level > 0. {
                            let span = if i == 1 { vec2(w, 0.) } else { vec2(0., h) };
                            for step in -4..=4 {
                                let center = at + span * (step as f32 * scale / 10.);
                                for radius in [5., 8., 11.] {
                                    p.circle_filled(
                                        center,
                                        radius * scale,
                                        ink.gamma_multiply(if i == 2 { 0.075 } else { 0.035 }),
                                    );
                                }
                            }
                        }
                        if self.zone == i || hovered {
                            p.rect_stroke(
                                led.expand(5. * scale),
                                8,
                                Stroke::new(1.3_f32, if hovered { TEXT } else { MINT }),
                                StrokeKind::Outside,
                            );
                        }
                    }
                }
                if self.tab == 2 && matches!(self.slot, 11 | 12 | 3) {
                    let (x, y) = match self.slot {
                        11 => (0.50, 0.414),
                        12 => (0.50, 0.49),
                        _ => (0.50, 0.255),
                    };
                    let at = point(x, y);
                    p.circle_stroke(at, photo.height() / 20.5, Stroke::new(1.5_f32, MINT));
                }
            }
            let (track, _) = ui.allocate_exact_size(vec2(156., 32.), Sense::hover());
            ui.painter().rect_filled(track, 9, CARD);
            for (index, label) in ["Top", "Plates"].into_iter().enumerate() {
                let r = Rect::from_min_size(
                    track.min + vec2(2. + index as f32 * 76., 2.),
                    vec2(76., 28.),
                );
                if ui
                    .interact(r, ui.id().with(index), Sense::click())
                    .clicked()
                {
                    self.side_view = index == 1;
                }
                let active = self.side_view == (index == 1);
                if active {
                    ui.painter()
                        .rect_filled(r, 7, Color32::from_rgb(44, 61, 71));
                }
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    label,
                    heading(14.),
                    if active { TEXT } else { MUTED },
                );
            }
            if let Some(s) = s {
                ui.label(
                    RichText::new(s.table.map_or("DPI unavailable".into(), |t| {
                        let [x, y] = t.axes(t.active());
                        if x == y {
                            format!("{x} DPI")
                        } else {
                            format!("{x} × {y}")
                        }
                    }))
                    .font(heading(23.)),
                );
                ui.colored_label(MUTED, format!("Battery   {}%", s.battery));
                ui.visuals_mut().extreme_bg_color = TRACK;
                ui.add(
                    ProgressBar::new(s.battery as f32 / 100.)
                        .desired_width(140.)
                        .desired_height(6.)
                        .corner_radius(3)
                        .fill(Color32::from_rgb(73, 160, 133)),
                );
            } else {
                ui.colored_label(MUTED, "2.4 GHz / BLE");
                ui.label(if self.pending.is_some() {
                    "Connecting…"
                } else {
                    "No live data"
                });
            }
        });
    }
}
fn heading(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Display".into()))
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.draw(ctx)
    }
}
impl App {
    fn connection_panel(&mut self, ui: &mut Ui) {
        let busy = self.pending.is_some();
        let reason = self
            .last
            .as_ref()
            .and_then(|r| r.state.as_ref().err())
            .map(String::as_str)
            .unwrap_or("No response from the mouse");
        let conflict = reason == CONFLICT;
        let offline =
            reason.contains("timed out") || reason.contains("asleep") || reason.contains("Pair ");
        ui.heading(if busy {
            "Connecting to Naga V3 Pro"
        } else if offline {
            "Reconnect your mouse"
        } else {
            "Settings unavailable"
        });
        ui.add_space(5.);
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading mouse settings…");
            });
        } else {
            ui.colored_label(Color32::from_rgb(246, 184, 115), reason);
        }
        ui.add_space(9.);
        ui.separator();
        let steps = if offline || busy {
            [
                (
                    "01",
                    "Wake the mouse",
                    "Move it or click once to bring it out of sleep.",
                ),
                (
                    "02",
                    "Check the switch",
                    "Select 2.4 GHz or Bluetooth under the mouse.",
                ),
                (
                    "03",
                    "Check the connection",
                    "Plug in the receiver or pair via Bluetooth.",
                ),
            ]
        } else {
            [
                (
                    "01",
                    "Review the last request",
                    "Open Performance to see the last device operation.",
                ),
                (
                    "02",
                    "Read the current settings",
                    "Refresh before repeating a change. It may already be saved.",
                ),
                (
                    "03",
                    "Check other apps",
                    "Close any other tool that is configuring the mouse.",
                ),
            ]
        };
        for (num, title, detail) in steps {
            ui.add_space(6.);
            ui.horizontal_top(|ui| {
                ui.monospace(RichText::new(num).color(MUTED));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.label(RichText::new(title).font(heading(16.)));
                    ui.colored_label(MUTED, detail);
                });
            });
        }
        footer(ui);
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(!busy, |ui| {
                    action(ui, if busy { "Connecting…" } else { "Try again" })
                })
                .inner
            {
                self.request(ui.ctx(), None)
            }
            if !busy && conflict {
                if ui.button("Discard edits and refresh").clicked() {
                    self.baseline = None;
                    self.request(ui.ctx(), None);
                }
            } else if !busy {
                let secs = self
                    .next
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    + 1;
                ui.colored_label(MUTED, format!("Automatic retry in {secs}s"));
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
        });
    }
    fn draw(&mut self, ctx: &Context) {
        if let Some((_, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(r) => {
                    self.pending = None;
                    self.accept(r);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.worker = None;
                    self.accept(Report {
                        job: Job {
                            slot: self.slot,
                            edit: None,
                        },
                        state: Err("Device worker stopped. Try again to reconnect.".into()),
                        partial: None,
                        steps: Vec::new(),
                        ms: 0.,
                    });
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(150))
                }
            }
        }
        let s = self
            .last
            .as_ref()
            .and_then(|r| r.state.as_ref().ok())
            .copied();
        if self.pending.is_none()
            && !s.is_some_and(|s| self.dirty(s))
            && !ctx.memory(|m| m.any_popup_open())
            && !self
                .last
                .as_ref()
                .is_some_and(|r| r.state.as_ref().err().is_some_and(|e| e == CONFLICT))
        {
            if self.next <= Instant::now() {
                self.request(ctx, None)
            } else {
                ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()))
            }
        }
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(24))
            .show(ctx, |ui| {
                let size = ui.available_size().min(MAX_LAYOUT);
                let extra = (size.y - 582.).max(0.);
                let content = Rect::from_center_size(ui.max_rect().center(), size);
                let ui = &mut ui.new_child(UiBuilder::new().max_rect(content));
                ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(size.x.max(852.));
                        ui.spacing_mut().item_spacing = vec2(10., 9.);
                        ui.spacing_mut().button_padding = vec2(12., 7.);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Naga Control").font(heading(26.)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        self.pending.is_none(),
                                        Button::new(RichText::new("Refresh").color(MUTED))
                                            .fill(CARD),
                                    )
                                    .on_hover_text("Reload settings and discard edits")
                                    .clicked()
                                {
                                    self.baseline = None;
                                    self.request(ctx, None)
                                }
                                ui.colored_label(
                                    if s.is_some() { MINT } else { MUTED },
                                    if s.is_some_and(|s| s.receiver) {
                                        "Connected via 2.4 GHz"
                                    } else if s.is_some() {
                                        "Connected via Bluetooth"
                                    } else {
                                        "2.4 GHz / BLE"
                                    },
                                );
                            });
                        });
                        ui.add_space(6.);
                        ui.horizontal(|ui| {
                            for (i, name) in TABS.iter().enumerate() {
                                if cfg!(target_os = "linux")
                                    && !s.is_some_and(|s| s.receiver)
                                    && matches!(i, 1 | 2)
                                {
                                    continue;
                                }
                                if ui
                                    .selectable_label(
                                        self.tab == i,
                                        RichText::new(*name).size(16.).color(if self.tab == i {
                                            MINT
                                        } else {
                                            MUTED
                                        }),
                                    )
                                    .clicked()
                                {
                                    self.tab = i;
                                    if i == 1 {
                                        self.side_view = false;
                                    }
                                }
                            }
                        });
                        ui.add_space(6.);
                        ui.horizontal_top(|ui| {
                            card().fill(SIDEBAR).show(ui, |ui| {
                                ui.set_width((content.width() * 0.28).clamp(200., 315.));
                                ui.set_height(385. + extra);
                                self.device(ui, s, extra)
                            });
                            card().show(ui, |ui| {
                                ui.set_width((ui.available_width() - 1.).max(410.));
                                ui.vertical(|ui| {
                                    ui.set_height(385. + extra);
                                    ui.spacing_mut().item_spacing.y += extra / 16.;
                                    if self.tab == 3 {
                                        self.perf(ui)
                                    } else if let Some(s) = s {
                                        ui.add_enabled_ui(self.pending.is_none(), |ui| match self
                                            .tab
                                        {
                                            0 => self.sensitivity(ui, s),
                                            1 => self.lighting(ui, s),
                                            2 => self.buttons(ui, s),
                                            _ => self.power(ui, s),
                                        });
                                    } else {
                                        self.connection_panel(ui);
                                    }
                                });
                            });
                        });
                        ui.add_space(4.);
                        ui.horizontal(|ui| {
                            if self.pending.is_some() && (s.is_some() || self.tab == 3) {
                                ui.spinner();
                            }
                            if !self.unsaved.is_empty()
                                && ui
                                    .button(format!("Retry local saves ({})", self.unsaved.len()))
                                    .clicked()
                            {
                                let mut failure = None;
                                for ((address, zone), light) in std::mem::take(&mut self.unsaved) {
                                    self.save_verified(address, zone, light);
                                    if self.unsaved.contains_key(&(address, zone)) {
                                        failure = Some(std::mem::take(&mut self.message));
                                    }
                                }
                                if let Some(error) = failure {
                                    self.message = error;
                                }
                            }
                            let panel_shows_status = self.tab != 3
                                && s.is_none()
                                && (self.pending.is_some()
                                    || self.last.as_ref().is_some_and(|r| {
                                        r.state.as_ref().err() == Some(&self.message)
                                    }));
                            if !panel_shows_status {
                                ui.colored_label(MUTED, &self.message);
                            }
                        });
                    });
            });
        let applying = self
            .pending
            .as_ref()
            .is_some_and(|(job, _)| matches!(job.edit, Some(Edit::Rgb(..))));
        if ctx.input(|i| i.viewport().close_requested()) && (applying || !self.unsaved.is_empty()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.closing = true;
        }
        if self.closing {
            if !applying && self.unsaved.is_empty() {
                self.closing = false;
                if self.last.as_ref().is_some_and(|r| r.state.is_ok()) {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                return;
            }
            Modal::new(Id::new("pending_lighting"))
                .frame(card())
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.;
                    ui.spacing_mut().interact_size.y = 32.;
                    ui.set_width(340.);
                    ui.heading("Lighting presets");
                    if applying {
                        ui.label(
                            "Waiting for lighting verification and local save before closing…",
                        );
                    } else {
                        ui.label(
                        "Closing now will discard pending local saves. Keep the app open to retry.",
                    );
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Keep open").clicked() {
                            self.closing = false;
                        }
                        if !applying && ui.button("Discard and close").clicked() {
                            self.unsaved.clear();
                            self.closing = false;
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                    });
                });
        }
    }
}
fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--trace") {
        let mut session = ble::Connection::default();
        let report = execute(
            &mut session,
            Job {
                slot: 11,
                edit: None,
            },
        );
        let mut log = format!(
            "{}\nTotal {:.2} ms\n{}",
            report
                .state
                .as_ref()
                .map(|_| "Read OK")
                .unwrap_or_else(|e| e),
            report.ms,
            report
                .steps
                .iter()
                .map(|(k, t)| format!("{k} {t:.2} ms"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        if let Ok(state) = &report.state
            && let Some(minutes) = state.sleep_minutes
        {
            log.push_str(&format!("\nSleep timer: {minutes} min"));
        }
        let ok = report.state.is_ok();
        #[cfg(windows)]
        let mut ok = ok;
        if let Ok(state) = &report.state
            && let Some(table) = state.table
        {
            if state.receiver {
                log.push_str(&format!(
                    "\n2.4 GHz · Battery {}% · Top {:?}",
                    state.battery, state.top
                ));
            }
            for i in 0..table.count() {
                log.push_str(&format!(
                    "\nStage {} {:?} {}",
                    i + 1,
                    table.axes(i),
                    if table.active() == i { "active" } else { "" }
                ));
            }
        }
        #[cfg(windows)]
        if ok {
            let warm = execute(
                &mut session,
                Job {
                    slot: 12,
                    edit: Some(Edit::Select),
                },
            );
            ok = warm.state.is_ok();
            log.push_str(&format!(
                "\nWarm slot read {:.2} ms · {} commands · {}",
                warm.ms,
                warm.steps.len(),
                warm.state.as_ref().map(|_| "OK").unwrap_or_else(|e| e)
            ));
        }
        drop(session);
        if std::fs::write("naga-trace.txt", log).is_err() {
            std::process::exit(2)
        }
        std::process::exit(if ok { 0 } else { 1 })
    }
    // eframe resamples a single image for both title bar and taskbar.
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/window.png"))
        .expect("decode window icon");
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(icon)
            .with_inner_size([930., 650.])
            .with_min_inner_size([900., 630.])
            .with_maximized(false),
        ..Default::default()
    };
    eframe::run_native(
        "Naga Control",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::default()))
        }),
    )
}

fn style(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let display = FontFamily::Name("Display".into());
    fonts.families.insert(
        display.clone(),
        fonts.families[&FontFamily::Proportional].clone(),
    );
    for (name, family, data) in [
        (
            "Inter",
            FontFamily::Proportional,
            include_bytes!("../assets/Inter-Regular.ttf").as_slice(),
        ),
        (
            "Inter SemiBold",
            display,
            include_bytes!("../assets/Inter-SemiBold.ttf").as_slice(),
        ),
        (
            "JetBrains Mono",
            FontFamily::Monospace,
            include_bytes!("../assets/JetBrainsMono-Regular.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(data).into());
        fonts
            .families
            .get_mut(&family)
            .unwrap()
            .insert(0, name.into());
    }
    ctx.set_fonts(fonts);

    ctx.style_mut(|s| {
        s.visuals = Visuals::dark();
        for w in [
            &mut s.visuals.widgets.inactive,
            &mut s.visuals.widgets.hovered,
            &mut s.visuals.widgets.active,
            &mut s.visuals.widgets.open,
        ] {
            w.corner_radius = 8.into();
        }
        s.text_styles
            .insert(TextStyle::Monospace, FontId::monospace(14.));
        s.text_styles.insert(TextStyle::Heading, heading(20.));
        s.visuals.extreme_bg_color = Color32::from_rgb(15, 19, 27);
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.selection.bg_fill = Color32::from_rgb(30, 86, 74);
        s.visuals.selection.stroke = Stroke::new(1.5_f32, MINT);
        s.visuals.widgets.inactive.bg_fill = Color32::from_rgb(45, 54, 69);
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(45, 54, 69);
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(15.));
        s.text_styles.insert(TextStyle::Button, heading(15.));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(13.));
    });
}
