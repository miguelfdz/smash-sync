#![windows_subsystem = "windows"]
use eframe::egui::{self, Color32 as Color, RichText};
use smash_sync::*;
use std::sync::mpsc::{Receiver, channel};
use std::{fs, path::PathBuf, time::Instant};

fn config() -> std::io::Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(std::io::ErrorKind::NotFound)?)
        .join("SmashSync");
    Ok(dir.join("settings.txt"))
}
fn load_settings() -> (Options, String) {
    let mut o = Options::default();
    o.enable_new = true;
    let saved = config().and_then(fs::read_to_string).unwrap_or_default();
    let mut fields = saved.lines();
    o.source = fields.next().unwrap_or_default().into();
    o.backup_dir = fields.next().unwrap_or_default().into();
    o.label = fields.next().unwrap_or_default().into();
    o.sd = fields.next().unwrap_or_default().into();
    (o, fields.next().unwrap_or_default().into())
}

enum Event {
    Line(String),
    Detected(Option<String>, Result<Option<String>, String>),
    Done(Option<Preview>),
    Error(String),
}
struct App {
    logo: egui::TextureHandle,
    page: usize,
    only_changes: bool,
    duplicates: bool,
    checks: usize,
    destination: String,
    source_info: String,
    target_info: String,
    missing: Option<String>,
    options: Options,
    rx: Option<Receiver<Event>>,
    lines: Vec<String>,
    mosaic: String,
    started: Instant,
    progress: Option<(usize, usize, String)>,
    summary: String,
    times: Vec<String>,
    preview: Option<Preview>,
    status: String,
    confirm: bool,
    seed_confirm: bool,
    writing: bool,
}
impl App {
    fn track(&mut self, s: &str) {
        if let Some(dest) = s
            .strip_prefix("Destino MTP · ")
            .or_else(|| s.strip_prefix("Tarjeta · "))
        {
            self.destination = dest.into();
        }
        if s.contains(" mods · ") && s.contains(" archivos · ") {
            if let Some(info) = s.strip_prefix("Biblioteca activa · ") {
                self.target_info = info.into();
            } else if s.starts_with(|c: char| c.is_ascii_digit()) {
                self.source_info = s.into();
            }
        }
        if !self.writing {
            return;
        }
        let phase = if s.starts_with("Comprobando la biblioteca activa")
            || s.starts_with("Revisando los mods de la SD")
        {
            "Cotejando mods actuales de la SD"
        } else if s.starts_with("Verificando la carga parcial") {
            "Comprobando la carga parcial"
        } else if s.starts_with("Respaldando en") {
            "Respaldando en la PC"
        } else if s.starts_with("Verificando respaldo") {
            "Verificando respaldo"
        } else if s.starts_with("Preparando en")
            || s.starts_with("Subiendo ·")
            || s.starts_with("Preparando cambios")
        {
            "Transfiriendo mods"
        } else if s.starts_with("Verificando la preparación")
            || s.starts_with("Verificando cambios")
        {
            "Verificando la carpeta temporal"
        } else if s.starts_with("Revisando origen") {
            "Revisando bibliotecas"
        } else if s.starts_with("Activando cambios") {
            "Activando cambios"
        } else if s.starts_with("Verificación final") {
            "Verificando biblioteca activa"
        } else {
            return;
        };
        self.status = phase.into();
    }

    fn save_settings(&self) -> std::io::Result<()> {
        let p = config()?;
        fs::create_dir_all(p.parent().unwrap())?;
        let o = &self.options;
        fs::write(
            p,
            [&o.source, &o.backup_dir, &o.label, &o.sd, &self.mosaic]
                .map(|s| s.as_str())
                .join("\n"),
        )
    }
    fn record(&mut self, s: String) {
        if s.starts_with("Detalle MTP · Ruta anunciada") && self.checks == 0 {
            self.checks = 1;
            self.record("En curso · MTP muestra algunas rutas dos veces. Comprobando que coincidan. Mantén la conexión.".into());
        }
        if s.starts_with("Detalle MTP · Coincidencia") {
            let n = self.checks;
            self.checks += 1;
            if n == 1 || n.is_multiple_of(50) {
                self.record(format!("Correcto · Comprobaciones SHA-256 de rutas repetidas superadas hasta ahora: {n}. Se cuenta una sola copia."));
            }
        }
        self.track(&s);
        if let Some(rest) = s.strip_prefix("Subiendo · ")
            && let Some((counts, name)) = rest.split_once(" · ")
            && let Some((i, n)) = counts.split_once(" / ")
            && let (Ok(i), Ok(n)) = (i.parse(), n.parse())
        {
            self.progress = Some((i, n, format!("Elementos enviados  ·  {name}")));
        } else if s.starts_with("Verificando la preparación") {
            self.progress = None;
        } else if let Some(rest) = s.strip_prefix("MTP · Mod ") {
            if let Some((nums, name)) = rest.split_once(" · ")
                && let Some((i, n)) = nums.split_once(" / ")
                && let (Ok(i), Ok(n)) = (i.parse::<usize>(), n.parse::<usize>())
            {
                self.progress = Some((i, n, format!("Mod  ·  {name}")));
            }
        } else if s.contains("para retirar") && s.contains("modificado") {
            self.summary = s.clone();
        } else if s.starts_with("Lectura MTP completa") || s.starts_with("Selección MTP revisada")
        {
            self.progress = None;
        }
        self.times
            .push(chrono::Local::now().format("%H:%M:%S").to_string());
        self.lines.push(s);
    }
    fn report(&self) -> String {
        self.times
            .iter()
            .zip(&self.lines)
            .map(|(t, s)| format!("[{t}] {s}\r\n"))
            .collect()
    }
    fn start(&mut self, detecting: bool, apply: bool) {
        self.execute(detecting, apply, false)
    }
    fn execute(&mut self, detecting: bool, apply: bool, recovery: bool) {
        self.perform(detecting, apply, recovery, false, None);
    }
    fn perform(
        &mut self,
        detecting: bool,
        apply: bool,
        recovery: bool,
        seed_ref: bool,
        prepare: Option<String>,
    ) {
        self.missing = None;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.lines.clear();
        self.times.clear();
        self.progress = None;
        self.summary.clear();
        self.checks = 0;
        self.only_changes = false;
        self.duplicates = false;
        self.destination.clear();
        self.source_info.clear();
        self.target_info.clear();
        self.started = Instant::now();
        if !detecting {
            if let Err(e) = self.save_settings() {
                self.record(format!("Error al guardar preferencias · {e}"));
            }
            self.record(
                if apply {
                    if self.preview.as_ref().is_some_and(Preview::resumed) {
                        "Reanudando carga"
                    } else if self.options.no_backup {
                        "Sincronización sin respaldo externo"
                    } else {
                        "Sincronización con respaldo"
                    }
                } else {
                    "Análisis de solo lectura"
                }
                .into(),
            );
        }
        let mut opts = self.options.clone();
        opts.apply = apply;
        let expected = self.preview.take().filter(|_| apply);
        self.writing = apply || prepare.is_some();
        self.status = if prepare.is_some() {
            "Preparando ultimate/mods"
        } else if detecting {
            "Buscando dispositivos"
        } else if apply {
            "Comprobando el plan"
        } else {
            "Comparando bibliotecas"
        }
        .into();
        std::thread::spawn(move || {
            let log = |s| {
                let _ = tx.send(Event::Line(s));
            };
            let event = if detecting {
                let sd = if opts.mtp {
                    None
                } else {
                    detect_card(&opts.label, &log)
                };
                let mtp = detect_mtp(&log, prepare.as_deref()).map_err(|e| format!("{e:#}"));
                Event::Detected(sd, mtp)
            } else {
                let result = if seed_ref {
                    seed(&opts, &log).map(|_| None)
                } else if recovery {
                    recover(&opts, &log)
                } else {
                    run(&opts, expected, &log)
                };
                match result {
                    Ok(p) => Event::Done(p),
                    Err(e) => Event::Error(format!("{e:#}")),
                }
            };
            let _ = tx.send(event);
        });
    }
    fn poll(&mut self) {
        while let Some(rx) = &self.rx {
            let event = match rx.try_recv() {
                Ok(x) => x,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => Event::Error("El proceso se interrumpió".into()),
            };
            match event {
                Event::Line(s) => {
                    self.record(s);
                    continue;
                }
                Event::Detected(sd, mtp) => {
                    self.options.mtp = sd.is_none() && (self.options.mtp || mtp.is_ok());
                    if let Some(letter) = sd {
                        self.destination.clear();
                        self.options.sd = letter;
                        self.status = "MicroSD detectada".into();
                    } else {
                        match mtp {
                            Ok(Some(key)) => {
                                self.missing = Some(key);
                                self.status = "Switch detectada · Falta la carpeta de mods".into();
                                self.target_info = "Falta ultimate/mods en la microSD".into();
                            }
                            Ok(None) => {
                                self.status = "MTP detectado".into();
                                self.target_info = "Carpeta de mods disponible".into();
                            }
                            Err(e) => {
                                self.record(e.clone());
                                self.target_info = e;
                                self.status = "Sin conexión MTP".into();
                            }
                        }
                    }
                }
                Event::Done(p) => {
                    self.status = if self
                        .lines
                        .iter()
                        .any(|s| s.starts_with("Referencia importada"))
                    {
                        "Referencia guardada"
                    } else if p.is_some() {
                        "Revisa el plan"
                    } else if self.writing {
                        if self.lines.iter().any(|s| {
                            s.starts_with("Sincronización verificada")
                                || s.starts_with("Cambios verificados")
                        }) {
                            "Sincronización verificada"
                        } else {
                            "Sin cambios"
                        }
                    } else {
                        "Sin cambios"
                    }
                    .into();
                    if !self.writing
                        && p.is_none()
                        && self.options.quick
                        && self.options.mtp
                        && self.status == "Sin cambios"
                    {
                        self.status = "Sin cambios respecto a la referencia".into();
                    }
                    if self
                        .lines
                        .iter()
                        .any(|s| s.starts_with("ARCropolis pendiente"))
                    {
                        self.status = "Copia verificada · Revisa ARCropolis".into();
                    }
                    self.preview = p;
                }
                Event::Error(e) => {
                    self.record(if e.starts_with("Verificación pendiente") {
                        format!("Atención · {e}")
                    } else {
                        format!("Error · {e}")
                    });
                    self.status = if e.starts_with("Verificación pendiente") {
                        self.target_info = "Por comprobar tras reiniciar MTP".into();
                        "Verificación pendiente"
                    } else {
                        "Operación detenida"
                    }
                    .into();
                }
            }
            self.rx = None;
            self.progress = None;
            let secs = self.started.elapsed().as_secs();
            self.record(format!(
                "{} · {:02}:{:02}",
                self.status,
                secs / 60,
                secs % 60
            ));
            self.writing = false;
        }
    }
}

const BLUE: Color = Color::from_rgb(122, 155, 255);
const GREEN: Color = Color::from_rgb(74, 222, 128);
const RED: Color = Color::from_rgb(255, 100, 137);
const AMBER: Color = Color::from_rgb(255, 178, 72);
const MUTED: Color = Color::from_gray(170);
const BG: Color = Color::from_gray(26);
const SIDE: Color = Color::from_gray(10);
const PANEL: Color = Color::from_gray(32);
const EDGE: Color = Color::from_gray(51);
use egui::{Align, Button, Frame, Layout, Pos2, Rect, Stroke, vec2};

fn theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("Segoe UI".into(), egui::FontData::from_owned(bytes).into());
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .insert(0, "Segoe UI".into());
        ctx.set_fonts(fonts);
    }
    let mut v = egui::Visuals::dark();
    v.override_text_color = None;
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.selection.bg_fill = Color::from_rgb(46, 68, 128);
    v.selection.stroke = Stroke::new(1_f32, BLUE);
    v.extreme_bg_color = Color::from_gray(18);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, EDGE);
    v.widgets.noninteractive.fg_stroke.color = Color::from_gray(226);
    v.widgets.inactive.weak_bg_fill = Color::from_gray(48);
    v.widgets.inactive.fg_stroke.color = Color::from_gray(225);
    v.widgets.hovered.weak_bg_fill = Color::from_gray(62);
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, BLUE);
    v.widgets.active.weak_bg_fill = Color::from_rgb(44, 65, 117);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.button_padding = vec2(13., 7.);
        s.spacing.item_spacing = vec2(10., 9.);
        s.text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.));
        s.text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
    });
}
fn card() -> Frame {
    Frame::new()
        .fill(PANEL)
        .corner_radius(10)
        .stroke(Stroke::new(1_f32, EDGE))
        .inner_margin(15)
}
fn primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).strong().color(SIDE))
        .fill(BLUE)
        .corner_radius(6)
        .min_size(vec2(152., 38.))
}
fn analysis_button(ready: bool, label: &str) -> Button<'_> {
    if ready {
        Button::new(label).min_size(vec2(152., 38.))
    } else {
        primary(label)
    }
}
fn transfer_button(label: &str) -> Button<'_> {
    Button::new(
        RichText::new(label)
            .size(17.)
            .strong()
            .color(Color::from_rgb(8, 36, 28)),
    )
    .fill(GREEN)
    .corner_radius(8)
    .min_size(vec2(232., 48.))
}
fn caption(label: &str) -> RichText {
    RichText::new(label)
        .size(12.)
        .color(MUTED)
        .extra_letter_spacing(1.)
}
fn icon(ui: &egui::Ui, c: Pos2, kind: usize, col: Color) {
    let painter = ui.painter();
    let s = Stroke::new(1.8_f32, col);
    let p = |x: f32, y: f32| c + vec2(x, y);
    let line = |x, y, a, b| {
        painter.line_segment([p(x, y), p(a, b)], s);
    };
    match kind {
        0 => {
            for f in [-1., 1.] {
                line(-10. * f, -4. * f, 10. * f, -4. * f);
                line(5. * f, -9. * f, 10. * f, -4. * f);
                line(5. * f, 1. * f, 10. * f, -4. * f);
            }
        }
        1 => {
            for y in [-7., 0., 7.] {
                line(-5., y, 10., y);
                painter.circle_filled(p(-10., y), 1.6, col);
            }
        }
        2 => {
            for (y, x) in [(-7., 3.), (0., -5.), (7., 6.)] {
                line(-10., y, x - 3., y);
                line(x + 3., y, 10., y);
                painter.circle_stroke(p(x, y), 2.5, s);
            }
        }
        3 => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(24., 16.)),
                2.,
                s,
                egui::StrokeKind::Middle,
            );
            line(-6., 11., 6., 11.);
            line(0., 8., 0., 11.);
        }
        4 => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(28., 17.)),
                5.,
                s,
                egui::StrokeKind::Middle,
            );
            line(-7., -8., -7., 8.);
            line(7., -8., 7., 8.);
            for x in [-10., 10.] {
                painter.circle_filled(p(x, x / 3.), 1.3, col);
            }
        }
        _ => {
            for x in [-6., 6.] {
                for y in [-6., 6.] {
                    painter.rect_filled(
                        Rect::from_center_size(p(x, y), vec2(10., 10.)),
                        2.,
                        if x == y {
                            BLUE
                        } else {
                            Color::from_rgb(88, 118, 208)
                        },
                    );
                }
            }
        }
    }
}
fn nav(ui: &mut egui::Ui, kind: usize, name: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(74., 64.), egui::Sense::click());
    let color = if selected {
        BLUE
    } else if resp.hovered() {
        Color::WHITE
    } else {
        MUTED
    };
    if selected || resp.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(vec2(4., 1.)),
            9.,
            if selected {
                Color::from_rgb(25, 32, 52)
            } else {
                PANEL
            },
        );
    }
    icon(ui, rect.center() - vec2(0., 9.), kind, color);
    ui.painter().text(
        rect.center() + vec2(0., 16.),
        egui::Align2::CENTER_CENTER,
        name,
        egui::FontId::proportional(12.),
        color,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
fn path(ui: &mut egui::Ui, title: &str, value: &mut String, file: bool) {
    ui.label(RichText::new(title).strong());
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(ui.available_width() - 130.)
                .margin(8.)
                .hint_text(if file {
                    "Selecciona MOSAIC.exe"
                } else {
                    "Elige una carpeta…"
                }),
        );
        if ui.button("Explorar…").clicked() {
            let mut dialog = rfd::FileDialog::new();
            if std::path::Path::new(value).is_dir() {
                dialog = dialog.set_directory(&*value);
            }
            let choice = if file {
                dialog.add_filter("MOSAIC", &["exe"]).pick_file()
            } else {
                dialog.pick_folder()
            };
            if let Some(p) = choice {
                *value = p.display().to_string();
            }
        }
    });
}

impl App {
    fn settings(&mut self, ui: &mut egui::Ui) {
        let prev = self.options.clone();
        egui::ScrollArea::vertical()
            .id_salt("settings")
            .show(ui, |ui| {
                ui.label(RichText::new("Ajustes").size(25.).strong());
                ui.label("Estas preferencias se guardan solo para tu usuario de Windows.");
                if self.options.mtp && !self.options.source.is_empty(){
                    if ui.button("Importar referencia de una sincronización ya verificada…").clicked(){self.seed_confirm=true;}
                    if self.seed_confirm{
                        ui.colored_label(AMBER,"Solo si ya verificaste que ambas bibliotecas son idénticas. Se usarán las huellas de la PC y se comprobarán los nombres de la SD.");
                        ui.horizontal(|ui|{
                            if ui.button("Ya verifiqué el contenido, importar").clicked(){self.seed_confirm=false;self.options.quick=false;self.perform(false,false,false,true,None);self.page=0;}
                            if ui.button("Cancelar").clicked(){self.seed_confirm=false;}
                        });
                    }
                }
                ui.add_space(6.);
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    path(
                        ui,
                        "Biblioteca de MOSAIC  ·  ultimate\\mods",
                        &mut self.options.source,
                        false,
                    );
                    path(
                        ui,
                        "Respaldos en la PC",
                        &mut self.options.backup_dir,
                        false,
                    );
                    path(
                        ui,
                        "Ejecutable de MOSAIC (opcional)",
                        &mut self.mosaic,
                        true,
                    );
                    ui.separator();
                    ui.label("Tarjeta conectada directamente");
                    ui.horizontal(|ui| {
                        ui.label("Unidad");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.options.sd)
                                .desired_width(60.)
                                .hint_text("S:")
                                .margin(6.),
                        );
                        ui.label("Etiqueta del volumen");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.options.label)
                                .desired_width(150.)
                                .margin(6.),
                        );
                    });
                    ui.label(
                        RichText::new("La letra y la etiqueta solo se utilizan en modo microSD.")
                            .color(MUTED),
                    );
                });
                if prev != self.options {
                    self.invalidate();
                }
                if ui.add(primary("Guardar ajustes")).clicked() {
                    match self.save_settings() {
                        Ok(()) => {
                            self.record("Ajustes guardados".into());
                            self.page = 0;
                        }
                        Err(e) => {
                            self.status = format!("Error al guardar · {e}");
                        }
                    }
                }
                if self.status.starts_with("Error") {
                    ui.colored_label(RED, &self.status);
                }
            });
    }
    fn invalidate(&mut self) {
        self.missing = None;
        self.preview = None;
        self.summary.clear();
        self.destination.clear();
        self.source_info.clear();
        self.target_info.clear();
        self.status = "Listo para analizar".into();
        self.record("Ajustes modificados. Vuelve a analizar para revisar los cambios.".into());
    }
    fn launch(&mut self) {
        let exe = std::path::Path::new(&self.mosaic);
        if !exe.is_file()
            || !exe
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            self.page = 2;
            self.status = "Error · Selecciona el ejecutable de MOSAIC.".into();
            return;
        }
        if let Err(e) = std::process::Command::new(exe)
            .current_dir(exe.parent().unwrap())
            .spawn()
        {
            self.record(format!("Error · MOSAIC · {e}"));
            self.page = 1;
        } else {
            self.invalidate();
            self.status = "Cierra MOSAIC antes de analizar".into();
        }
    }
    fn controls(&mut self, ui: &mut egui::Ui) {
        let busy = self.rx.is_some();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Sincronización").size(25.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    if ui.button("Detectar").clicked() {
                        self.start(true, false);
                    }
                    let prev = self.options.mtp;
                    let scan = ui
                        .selectable_value(&mut self.options.mtp, true, "Switch por MTP")
                        .clicked();
                    ui.selectable_value(&mut self.options.mtp, false, "MicroSD");
                    if scan {
                        self.start(true, false);
                    } else if self.options.mtp != prev {
                        self.invalidate();
                    }
                });
            });
        });
        ui.add_space(2.);
        ui.columns(2, |cols| {
            for (i, ui) in cols.iter_mut().enumerate() {
                let local = i == 0;
                let title = if local {
                    "Biblioteca local"
                } else if self.options.mtp {
                    "Switch por MTP"
                } else {
                    "MicroSD"
                };
                let detail = if local {
                    self.options.source.clone()
                } else if !self.destination.is_empty() {
                    self.destination.clone()
                } else if self.options.mtp {
                    "Pulsa Detectar para buscar el Switch".into()
                } else {
                    format!(
                        "{}  {}  ·  ultimate\\mods",
                        self.options.sd, self.options.label
                    )
                };
                let info = if local {
                    &self.source_info
                } else {
                    &self.target_info
                };
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(34., 27.), egui::Sense::hover());
                        icon(ui, r.center(), if local { 3 } else { 4 }, BLUE);
                        ui.label(RichText::new(title).size(17.).strong());
                    });
                    let text = if detail.is_empty() {
                        "Configura la carpeta en Ajustes"
                    } else {
                        detail.as_str()
                    };
                    ui.add(egui::Label::new(RichText::new(text).color(MUTED).size(13.)).truncate())
                        .on_hover_text(text);
                    let text = if info.is_empty() {
                        if local {
                            "Origen de los mods"
                        } else {
                            "Destino de la sincronización"
                        }
                    } else {
                        info
                    };
                    ui.add(
                        egui::Label::new(RichText::new(text).strong().color(if info.is_empty() {
                            MUTED
                        } else {
                            BLUE
                        }))
                        .truncate(),
                    )
                    .on_hover_text(text);
                });
            }
        });
        ui.horizontal(|ui| {
            if self.options.mtp && self.missing.is_some() {
                if ui
                    .add_enabled(!busy, primary("Crear ultimate/mods"))
                    .clicked()
                {
                    let key = self.missing.take();
                    self.perform(true, false, false, false, key);
                }
                ui.label("Solo crea las carpetas que faltan. No copia mods.");
                return;
            }
            let valid = !self.options.source.trim().is_empty()
                && (self.options.mtp
                    || (!self.options.sd.is_empty() && !self.options.label.is_empty()));
            if ui
                .add_enabled(
                    !busy && valid,
                    analysis_button(
                        self.preview.is_some(),
                        if self.options.mtp {
                            "Análisis rápido"
                        } else {
                            "Analizar cambios"
                        },
                    ),
                )
                .clicked()
            {
                self.options.quick = self.options.mtp;
                self.start(false, false);
            }
            if self.options.mtp
                && ui
                    .add_enabled(
                        !busy && valid,
                        Button::new("Verificar todo").min_size(vec2(112., 38.)),
                    )
                    .on_hover_text("Leer y comparar todos los archivos del Switch por SHA-256")
                    .clicked()
            {
                self.options.quick = false;
                self.start(false, false);
            }
            if self.options.mtp
                && ui
                    .add_enabled(!busy && valid, Button::new("Recuperar plan"))
                    .on_hover_text("Recuperar el plan de una carga MTP interrumpida")
                    .clicked()
            {
                self.options.quick = false;
                self.execute(false, false, true);
            }
        });
        if self.options.mtp && self.missing.is_none() && self.preview.is_none() {
            ui.label(RichText::new("Rápido usa la referencia local. Si editaste la SD por fuera de Smash Sync, usa Verificar todo.").size(13.).color(MUTED));
        }
    }
    fn plan_ready(&mut self, ui: &mut egui::Ui) {
        let resume = self.preview.as_ref().is_some_and(Preview::resumed);
        let label = if resume {
            "Reanudar transferencia"
        } else if self.options.mtp {
            "Transferir a la Switch"
        } else {
            "Transferir a la microSD"
        };
        card()
            .fill(Color::from_rgb(19, 40, 35))
            .stroke(Stroke::new(1_f32, Color::from_rgb(44, 112, 83)))
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width() - 246., 50.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 5.;
                            let heading = if resume {
                                "Plan recuperado"
                            } else {
                                "Plan listo"
                            };
                            let size = self
                                .lines
                                .iter()
                                .rev()
                                .find_map(|s| s.strip_prefix("Transferencia · "))
                                .and_then(|s| s.split_once("    "))
                                .map(|(n, _)| format!("   ·   {n}"))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!("{heading}{size}"))
                                    .size(18.)
                                    .strong()
                                    .color(GREEN),
                            );
                            ui.label(RichText::new(&self.summary).size(15.).strong());
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(transfer_button(label))
                            .on_hover_text("Revisa las opciones y confirma antes de copiar.")
                            .clicked()
                        {
                            self.options.no_backup = self.options.backup_dir.is_empty();
                            self.confirm = true;
                        }
                    });
                });
            });
    }
    fn activity(&mut self, ui: &mut egui::Ui) {
        let busy = self.rx.is_some();
        let elapsed = self.started.elapsed().as_secs();
        ui.horizontal(|ui| {
            if busy {
                ui.spinner();
            }
            let color = if self.status.contains("detenida") {
                RED
            } else if self.status.contains("pendiente") || self.status.contains("Revisa ARCropolis")
            {
                AMBER
            } else if busy {
                BLUE
            } else if self.status.contains("verificada") || self.status.starts_with("Sin cambios") {
                GREEN
            } else {
                Color::WHITE
            };
            ui.label(RichText::new(&self.status).strong().color(color));
            if busy {
                ui.monospace(format!("{:02}:{:02}", elapsed / 60, elapsed % 60));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.writing {
                    ui.colored_label(AMBER, "Mantén conectado el dispositivo");
                } else if busy {
                    ui.colored_label(BLUE, "Solo lectura");
                }
            });
        });
        if let Some((i, n, name)) = &self.progress {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{i} / {n}")).color(BLUE).strong());
                ui.add(egui::Label::new(name).truncate())
                    .on_hover_text(name);
            });
            ui.add(
                egui::ProgressBar::new(i.saturating_sub(1) as f32 / (*n).max(1) as f32)
                    .fill(BLUE)
                    .desired_height(6.),
            );
        }
        if !self.summary.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (part, col) in self.summary.split('·').zip([GREEN, AMBER, AMBER]) {
                    let col = if part.trim().starts_with("0 ") {
                        GREEN
                    } else {
                        col
                    };
                    ui.label(RichText::new(part.trim()).color(col).strong());
                }
            });
        }
    }

    fn logs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Registro de actividad").size(17.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Guardar registro…").clicked() {
                    let mut d = rfd::FileDialog::new()
                        .add_filter("Registro", &["log"])
                        .set_file_name(format!(
                            "SmashSync-{}.log",
                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                        ));
                    if let Some(p) = std::env::var_os("USERPROFILE") {
                        d = d.set_directory(p);
                    }
                    if let Some(p) = d.save_file() {
                        match fs::write(&p, self.report()) {
                            Ok(()) => self.record(format!("Registro guardado · {}", p.display())),
                            Err(e) => self.record(format!("Error · {e}")),
                        }
                    }
                }
                if ui.button("Copiar").clicked() {
                    ui.ctx().copy_text(self.report());
                }
                if ui
                    .selectable_label(self.only_changes, "Solo cambios")
                    .clicked()
                {
                    self.only_changes = !self.only_changes;
                    self.duplicates = false;
                }
                if ui
                    .selectable_label(self.duplicates, "Detalles MTP")
                    .on_hover_text("Mostrar también identificadores y hashes de rutas repetidas")
                    .clicked()
                {
                    self.duplicates = !self.duplicates;
                    self.only_changes = false;
                }
            });
        });
        Frame::new()
            .fill(Color::from_gray(18))
            .stroke(Stroke::new(1_f32, EDGE))
            .inner_margin(12)
            .corner_radius(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(ui.available_height().max(45.));
                ui.spacing_mut().item_spacing.y = 5.;
                egui::ScrollArea::vertical()
                    .id_salt(("log", self.page, self.only_changes, self.duplicates))
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut any = false;
                        for (time, s) in self.times.iter().zip(&self.lines) {
                            if !self.duplicates && s.starts_with("Detalle MTP") {
                                continue;
                            }
                            let color =
                                if s.starts_with("Error") || s.starts_with("Operación detenida") {
                                    RED
                                } else if s.starts_with("Atención")
                                    || s.starts_with("ARCropolis pendiente")
                                    || s.starts_with("Verificación pendiente")
                                    || s.starts_with("Retirar ")
                                {
                                    AMBER
                                } else if s.starts_with("Nuevo ") {
                                    GREEN
                                } else if s.starts_with("Actualizar ") {
                                    AMBER
                                } else if self.only_changes {
                                    continue;
                                } else if s.starts_with("Correcto")
                                    || s.contains("verificad")
                                    || s.contains("coinciden")
                                {
                                    GREEN
                                } else if s.starts_with("MTP · Mod") {
                                    BLUE
                                } else {
                                    Color::from_gray(217)
                                };
                            any = true;
                            ui.horizontal_top(|ui| {
                                ui.label(RichText::new(time).monospace().size(13.).color(MUTED));
                                ui.add(
                                    egui::Label::new(RichText::new(s).size(14.).color(color))
                                        .wrap(),
                                );
                            });
                        }
                        if !any {
                            ui.colored_label(MUTED, "Sin eventos para mostrar.");
                        }
                    });
            });
    }
    fn confirmation(&mut self, ctx: &egui::Context) {
        egui::Window::new("Revisar sincronización")
            .fade_in(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0., 0.))
            .show(ctx, |ui| {
                ui.set_width(490.);
                ui.label(&self.destination);
                ui.strong(&self.summary);
                if self.preview.as_ref().is_some_and(|p| !p.additions().is_empty()) {
                    ui.checkbox(&mut self.options.enable_new,"Activar los mods nuevos en ARCropolis");
                    if self.options.enable_new {
                        ui.label("Cierra Smash. Se respaldará el perfil activo en la SD. Si hay varias cuentas, la activación será manual.");
                    } else {
                        ui.colored_label(AMBER,"Los mods nuevos podrían aparecer en OFF. Actívalos en ARCropolis.");
                    }
                }
                if self.preview.as_ref().is_some_and(Preview::resumed){
                    ui.label("Se retomará la carga anterior, sin repetir el respaldo.");
                }else{
                    ui.strong("¿Guardar un respaldo completo en la PC?");
                    ui.add_enabled_ui(!self.options.backup_dir.trim().is_empty(),|ui|{ui.radio_value(&mut self.options.no_backup,false,"Sí, copiar la biblioteca completa antes de aplicar");});
                    ui.radio_value(&mut self.options.no_backup,true,"No, aplicar solo los cambios y apartar los anteriores en la SD");
                    if !self.options.no_backup{ui.label(format!("Respaldo en {}",self.options.backup_dir));}
                    else{ui.colored_label(AMBER,"Sin copia externa. La recuperación dependerá de la tarjeta.");}
                }
                if let Some(line) = self.lines.iter().find(|s| s.starts_with("Transferencia ·")) {
                    ui.label(line);
                }
                if self.options.mtp {
                    ui.colored_label(BLUE, "Solo se envían mods nuevos y modificados. MTP debe permitir mover carpetas.");
                }
                ui.label("Se apartarán los mods que solo estén en el destino. Mantén el Switch conectado y MOSAIC cerrado.");
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add(transfer_button(if self.preview.as_ref().is_some_and(Preview::resumed){"Confirmar y reanudar"}else{"Confirmar transferencia"})).clicked() {
                        self.confirm = false;
                        self.start(false, true);
                    }
                    if ui.button("Cancelar").clicked() {
                        self.confirm = false;
                    }
                });
            });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        let busy = self.rx.is_some();
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
        if self.writing && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        egui::TopBottomPanel::top("title")
            .frame(Frame::new().fill(Color::from_gray(15)).inner_margin(13))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), vec2(32., 32.)));
                    ui.label(
                        RichText::new("SMASH SYNC")
                            .size(18.)
                            .strong()
                            .extra_letter_spacing(1.4),
                    );
                    ui.label(caption(" /  ULTIMATE"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!busy && !self.confirm, Button::new("Abrir MOSAIC"))
                            .clicked()
                        {
                            self.launch();
                        }
                    });
                });
            });
        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(86.)
            .frame(Frame::new().fill(SIDE).inner_margin(6))
            .show(ctx, |ui| {
                ui.add_space(18.);
                for (i, s) in ["Sincronizar", "Registro", "Ajustes"].iter().enumerate() {
                    ui.add_enabled_ui(!self.confirm && !(busy && i == 2), |ui| {
                        if nav(ui, i, s, self.page == i) {
                            self.page = i;
                        }
                    });
                }
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(22))
            .show(ctx, |ui| {
                if self.confirm {
                    ui.disable();
                }
                if self.page == 2 {
                    self.settings(ui);
                    return;
                }
                if self.page == 0 {
                    self.controls(ui);
                } else {
                    ui.label(RichText::new("Actividad").size(25.).strong());
                }
                if self.preview.is_some() && !busy {
                    self.plan_ready(ui);
                } else {
                    self.activity(ui);
                }
                ui.separator();
                self.logs(ui);
            });
        if self.confirm {
            self.confirmation(ctx);
        }
    }
}
fn main() -> eframe::Result {
    let png = include_bytes!("../../assets/smash-sync.png");
    let icon = eframe::icon_data::from_png_bytes(png).expect("Smash Sync icon");
    let logo = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_inner_size([1030., 760.])
            .with_min_inner_size([825., 650.]),
        ..Default::default()
    };
    eframe::run_native(
        "Smash Sync",
        native,
        Box::new(|cc| {
            theme(&cc.egui_ctx);
            let (options, mosaic) = load_settings();
            let mut app = App {
                logo: cc
                    .egui_ctx
                    .load_texture("Smash Sync", logo, Default::default()),
                page: if options.source.is_empty() { 2 } else { 0 },
                only_changes: false,
                duplicates: false,
                checks: 0,
                destination: String::new(),
                source_info: String::new(),
                target_info: String::new(),
                missing: None,
                options,
                mosaic,
                started: Instant::now(),
                times: vec![],
                progress: None,
                summary: String::new(),
                rx: None,
                lines: vec![],
                preview: None,
                status: String::new(),
                confirm: false,
                seed_confirm: false,
                writing: false,
            };
            if app.page == 0 {
                app.start(true, false);
            }
            Ok(Box::new(app))
        }),
    )
}
