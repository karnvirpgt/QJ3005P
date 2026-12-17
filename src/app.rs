//! Lightweight egui GUI for the QJE QJ3005P (egui port of the original Tkinter app).

use std::time::Duration;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Response,
    RichText, Stroke, TextEdit, Ui,
};

use crate::psu::{MAX_CURRENT, MAX_VOLTAGE};
use crate::worker::{Command, SharedState, Worker};

const BG: Color32 = Color32::from_rgb(0x0f, 0x14, 0x19);
const CARD: Color32 = Color32::from_rgb(0x18, 0x20, 0x28);
const FG: Color32 = Color32::from_rgb(0xe6, 0xed, 0xf3);
const MUTED: Color32 = Color32::from_rgb(0x8b, 0x98, 0xa5);
const ACCENT: Color32 = Color32::from_rgb(0x2f, 0xd0, 0x7f);
const WARN: Color32 = Color32::from_rgb(0xf0, 0xa0, 0x20);
const ERR: Color32 = Color32::from_rgb(0xf0, 0x50, 0x50);
const DIM: Color32 = Color32::from_rgb(0x3a, 0x47, 0x53);
const APPLY_BG: Color32 = Color32::from_rgb(0x22, 0x30, 0x3c);
const OUT_ON_BG: Color32 = Color32::from_rgb(0x3a, 0x1f, 0x1f);
const OUT_OFF_BG: Color32 = Color32::from_rgb(0x14, 0x35, 0x26);

const TICK: Duration = Duration::from_millis(120);

fn list_port_names() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default()
}

fn fmt_limit(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

pub fn install_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG;
    visuals.override_text_color = Some(FG);
    visuals.extreme_bg_color = CARD;
    visuals.faint_bg_color = CARD;
    visuals.selection.bg_fill = Color32::from_rgb(0x1f, 0x5a, 0x3c);
    visuals.selection.stroke = Stroke::new(1.0_f32, FG);

    let widgets = &mut visuals.widgets;
    for w in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.open,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        w.bg_fill = CARD;
        w.weak_bg_fill = CARD;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0_f32, FG);
        w.corner_radius = CornerRadius::same(4);
    }
    for w in [&mut widgets.hovered, &mut widgets.active] {
        w.bg_fill = DIM;
        w.weak_bg_fill = DIM;
    }
    widgets.noninteractive.bg_stroke = Stroke::NONE;

    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
    });
}

fn styled_button(
    ui: &mut Ui,
    text: &str,
    fill: Color32,
    fg: Color32,
    size: [f32; 2],
    font: FontId,
) -> Response {
    let button = egui::Button::new(RichText::new(text).color(fg).font(font))
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(4));
    ui.add_sized(size, button)
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn card(ui: &mut Ui, title: &str, value: &str, unit: &str) {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(72.0);
            ui.label(
                RichText::new(title)
                    .color(MUTED)
                    .font(FontId::proportional(9.0)),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(value)
                        .color(FG)
                        .font(FontId::monospace(26.0)),
                );
                ui.label(
                    RichText::new(unit)
                        .color(MUTED)
                        .font(FontId::proportional(11.0)),
                );
            });
        });
}

fn badge(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .color(color)
                    .font(FontId::proportional(10.0)),
            );
        });
}

pub struct App {
    worker: Option<Worker>,
    ports: Vec<String>,
    port: String,
    voltage_text: String,
    current_text: String,
    status: String,
    status_error: bool,
    last_worker_status: Option<(String, bool)>,
}

impl App {
    pub fn new(port: String) -> Self {
        let mut app = Self {
            worker: None,
            ports: Vec::new(),
            port: String::new(),
            voltage_text: "5.00".to_string(),
            current_text: "1.000".to_string(),
            status: String::new(),
            status_error: false,
            last_worker_status: None,
        };
        app.refresh_ports(Some(port));
        app.connect();
        app
    }

    fn refresh_ports(&mut self, select: Option<String>) {
        self.ports = list_port_names();
        match select {
            Some(p) => self.port = p,
            None => {
                if !self.ports.contains(&self.port) {
                    self.port = if self.ports.iter().any(|p| p == "COM9") {
                        "COM9".to_string()
                    } else {
                        self.ports.first().cloned().unwrap_or_default()
                    };
                }
            }
        }
    }

    fn toggle_conn(&mut self) {
        if self.worker.is_some() {
            self.disconnect();
        } else {
            self.connect();
        }
    }

    fn connect(&mut self) {
        let port = self.port.trim().to_string();
        if port.is_empty() {
            self.status = "No serial port selected".to_string();
            self.status_error = true;
            return;
        }
        self.worker = Some(Worker::spawn(port));
        self.last_worker_status = None;
    }

    fn disconnect(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.shutdown();
        }
        self.status = "Disconnected".to_string();
        self.status_error = false;
        self.last_worker_status = None;
    }

    fn apply(&mut self) {
        if self.worker.is_none() {
            self.status = "Not connected".to_string();
            self.status_error = true;
            return;
        }
        let v = self.voltage_text.replace(',', ".").trim().parse::<f64>();
        let a = self.current_text.replace(',', ".").trim().parse::<f64>();
        let (v, a) = match (v, a) {
            (Ok(v), Ok(a)) => (v, a),
            _ => {
                self.status = "Invalid number in voltage/current".to_string();
                self.status_error = true;
                return;
            }
        };
        if !(0.0..=MAX_VOLTAGE).contains(&v) {
            self.status = format!("Voltage must be 0–{} V", fmt_limit(MAX_VOLTAGE));
            self.status_error = true;
            return;
        }
        if !(0.0..=MAX_CURRENT).contains(&a) {
            self.status = format!("Current must be 0–{} A", fmt_limit(MAX_CURRENT));
            self.status_error = true;
            return;
        }
        if let Some(worker) = &self.worker {
            worker.submit(Command::Apply(v, a));
        }
    }

    fn toggle_output(&mut self) {
        if let Some(worker) = &self.worker {
            let st = worker.snapshot();
            if st.connected {
                if let Some(on) = st.output {
                    worker.submit(Command::Output(!on));
                }
            }
        }
    }

    fn sync_status(&mut self, st: Option<&SharedState>) {
        if let Some(st) = st {
            let key = (st.message.clone(), st.error);
            if self.last_worker_status.as_ref() != Some(&key) {
                self.status = st.message.clone();
                self.status_error = st.error;
                self.last_worker_status = Some(key);
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, ident: &str) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("QJE QJ3005P")
                    .color(FG)
                    .font(FontId::proportional(16.0)),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(ident)
                    .color(MUTED)
                    .font(FontId::monospace(10.0)),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if styled_button(
                    ui,
                    "Disconnect",
                    CARD,
                    FG,
                    [92.0, 30.0],
                    FontId::proportional(10.0),
                )
                .clicked()
                {
                    self.toggle_conn();
                }
                ui.add_space(2.0);

                let selected = if self.port.is_empty() {
                    "—".to_string()
                } else {
                    self.port.clone()
                };
                egui::ComboBox::from_id_salt("port_menu")
                    .selected_text(
                        RichText::new(selected)
                            .color(FG)
                            .font(FontId::proportional(10.0)),
                    )
                    .width(72.0)
                    .show_ui(ui, |ui| {
                        let ports = self.ports.clone();
                        if ports.is_empty() {
                            ui.label(RichText::new("no ports").color(MUTED));
                        }
                        for p in ports {
                            let selected = self.port == p;
                            if ui.selectable_label(selected, &p).clicked() {
                                self.port = p;
                            }
                        }
                    });
                ui.add_space(2.0);

                if styled_button(
                    ui,
                    "Refresh",
                    CARD,
                    FG,
                    [64.0, 28.0],
                    FontId::proportional(10.0),
                )
                .clicked()
                {
                    self.refresh_ports(None);
                }
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let st = self.worker.as_ref().map(|w| w.snapshot());
        self.sync_status(st.as_ref());

        let ident = st
            .as_ref()
            .filter(|s| s.connected)
            .map(|s| s.ident.as_str())
            .unwrap_or("");
        let voltage = st
            .as_ref()
            .filter(|s| s.connected)
            .and_then(|s| s.voltage);
        let current = st
            .as_ref()
            .filter(|s| s.connected)
            .and_then(|s| s.current);
        let mode = st
            .as_ref()
            .filter(|s| s.connected)
            .map(|s| s.mode.as_str())
            .unwrap_or("");
        let output = st
            .as_ref()
            .filter(|s| s.connected)
            .and_then(|s| s.output);

        let v_txt = voltage
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "--.--".to_string());
        let i_txt = current
            .map(|i| format!("{i:.3}"))
            .unwrap_or_else(|| "--.--".to_string());
        let p_txt = match (voltage, current) {
            (Some(v), Some(i)) => format!("{:.2}", v * i),
            _ => "--.--".to_string(),
        };

        let (mode_text, mode_color) = match mode {
            "CV" => ("MODE CV".to_string(), ACCENT),
            "CC" => ("MODE CC".to_string(), WARN),
            "" => ("MODE —".to_string(), MUTED),
            other => (format!("MODE {other}"), MUTED),
        };
        let (out_badge_text, out_badge_color) = match output {
            Some(true) => ("OUTPUT ON".to_string(), ACCENT),
            Some(false) => ("OUTPUT OFF".to_string(), MUTED),
            None => ("OUTPUT —".to_string(), MUTED),
        };
        let (out_btn_text, out_btn_bg, out_btn_fg) = match output {
            Some(true) => ("Click to disable output", OUT_ON_BG, FG),
            Some(false) => ("Click to enable output", OUT_OFF_BG, ACCENT),
            None => ("OUTPUT: —", CARD, MUTED),
        };

        let panel = Frame::new()
            .fill(BG)
            .inner_margin(Margin::symmetric(16, 12));
        egui::CentralPanel::default().frame(panel).show(ctx, |ui| {
            self.header(ui, ident);
            ui.add_space(4.0);

            ui.columns(3, |cols| {
                card(&mut cols[0], "VOLTAGE", &v_txt, "V");
                card(&mut cols[1], "CURRENT", &i_txt, "A");
                card(&mut cols[2], "POWER", &p_txt, "W");
            });
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                badge(ui, &mode_text, mode_color);
                ui.add_space(2.0);
                badge(ui, &out_badge_text, out_badge_color);
            });
            ui.add_space(6.0);

            let gap = ui.spacing().item_spacing.x;
            let btn_w = 136.0;
            let field_w = ((ui.available_width() - btn_w - 2.0 * gap) / 2.0).max(60.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Voltage (V)")
                            .color(MUTED)
                            .font(FontId::proportional(9.0)),
                    );
                    ui.add_sized(
                        [field_w, 28.0],
                        TextEdit::singleline(&mut self.voltage_text)
                            .font(FontId::monospace(12.0))
                            .text_color(FG)
                            .background_color(CARD)
                            .margin(Margin::symmetric(8, 4)),
                    );
                });
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Current (A)")
                            .color(MUTED)
                            .font(FontId::proportional(9.0)),
                    );
                    ui.add_sized(
                        [field_w, 28.0],
                        TextEdit::singleline(&mut self.current_text)
                            .font(FontId::monospace(12.0))
                            .text_color(FG)
                            .background_color(CARD)
                            .margin(Margin::symmetric(8, 4)),
                    );
                });
                ui.vertical(|ui| {
                    ui.add_space(18.0);
                    if styled_button(
                        ui,
                        "Apply setpoints",
                        APPLY_BG,
                        FG,
                        [btn_w, 28.0],
                        FontId::proportional(10.0),
                    )
                    .clicked()
                    {
                        self.apply();
                    }
                });
            });
            ui.add_space(6.0);

            let full_w = ui.available_width();
            if styled_button(
                ui,
                out_btn_text,
                out_btn_bg,
                out_btn_fg,
                [full_w, 44.0],
                FontId::proportional(12.0),
            )
            .clicked()
            {
                self.toggle_output();
            }

            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                let color = if self.status_error { ERR } else { MUTED };
                ui.label(
                    RichText::new(&self.status)
                        .color(color)
                        .font(FontId::proportional(9.0)),
                );
            });
        });

        ctx.request_repaint_after(TICK);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.shutdown();
        }
    }
}

pub fn run(port: String) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([540.0, 470.0])
            .with_min_inner_size([500.0, 450.0]),
        ..Default::default()
    };
    eframe::run_native(
        "QJE QJ3005P Control",
        options,
        Box::new(move |cc| {
            install_style(&cc.egui_ctx);
            Ok(Box::new(App::new(port)))
        }),
    )
}
