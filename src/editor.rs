use crate::controls::Controls;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Ui, pos2, vec2};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, midi::Key, prelude::*};
use nice_plug_egui::{
    EguiEditor, EguiEditorState, EguiNiceSettings, Frame, NiceEguiApp, RepaintNotifier, baseview,
    create_egui_editor,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

const WIDTH: f32 = 552.;
const HEIGHT: f32 = 715.;
const BG: Color32 = Color32::from_rgb(23, 26, 31);
const PANEL: Color32 = Color32::from_rgb(14, 17, 21);
const TRACK: Color32 = Color32::from_rgb(56, 63, 72);
const TEXT: Color32 = Color32::from_rgb(237, 241, 244);
const MUTED: Color32 = Color32::from_rgb(163, 175, 188);
const MINT: Color32 = Color32::from_rgb(91, 226, 189);
const GOLD: Color32 = Color32::from_rgb(255, 187, 103);

#[derive(Default)]
pub(crate) struct Meters {
    peak: AtomicU32,
    #[cfg(feature = "polyphonic")]
    pub(crate) backend: AtomicU32,
    // Pack note and velocity together so a repaint never mixes two attacks.
    voice: AtomicU32,
    notes: AtomicU64,
}
impl Meters {
    pub fn input(&self, samples: &[f32]) {
        let peak = samples.iter().fold(0f32, |v, x| v.max(x.abs()));
        self.peak.fetch_max(peak.to_bits(), Relaxed);
    }
    pub fn sent(&self, event: NoteEvent<()>) {
        let value = match event {
            NoteEvent::NoteOn {
                key: Key::Number(n),
                velocity,
                ..
            } => {
                self.notes.fetch_or(1u64 << (n - 36), Relaxed);
                ((n as u32) << 8) | (velocity * 127.).round() as u32
            }
            NoteEvent::NoteOff {
                key: Key::Number(n),
                ..
            } => {
                let mask = 1u64 << (n - 36);
                if self.notes.fetch_and(!mask, Relaxed) & !mask != 0 {
                    return;
                }
                0
            }
            _ => return,
        };
        self.voice.store(value, Relaxed);
    }
    pub fn reset(&self) {
        self.peak.store(0, Relaxed);
        self.voice.store(0, Relaxed);
        self.notes.store(0, Relaxed);
    }
}

// A native modal picker pumps Windows messages. Running it inside an egui
// frame can re-enter the plugin's window callback while the frame is borrowed.
#[cfg(all(
    feature = "polyphonic",
    any(windows, target_os = "macos", all(test, unix))
))]
#[derive(Default)]
struct ImportJob {
    handle: Option<std::thread::JoinHandle<Option<Result<(), String>>>>,
    #[cfg(any(target_os = "macos", all(test, unix)))]
    cancel: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(any(windows, target_os = "macos"))]
    status: Option<&'static str>,
}

#[cfg(all(
    feature = "polyphonic",
    any(windows, target_os = "macos", all(test, unix))
))]
impl Drop for ImportJob {
    fn drop(&mut self) {
        // Disconnect before joining, even if the picker hasn't spawned yet.
        #[cfg(any(target_os = "macos", all(test, unix)))]
        drop(self.cancel.take());
        // Never detach a thread executing plugin code across plugin unload.
        if let Some(job) = self.handle.take() {
            let _ = job.join();
        }
    }
}

#[cfg(all(feature = "polyphonic", any(windows, target_os = "macos")))]
fn pick_and_import(
    #[cfg(target_os = "macos")] cancel: std::sync::mpsc::Receiver<()>,
) -> Option<Result<(), String>> {
    #[cfg(target_os = "macos")]
    let path = {
        // Keep the modal panel outside the host's AppKit event loop.
        use std::process::Stdio;
        let output = std::process::Command::new("/usr/bin/osascript")
            .args([
                "-e",
                r#"POSIX path of (choose file with prompt "Select gdi2m .pt weights")"#,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .and_then(|child| wait_for_picker(child, cancel));
        let output = match output {
            Ok(None) => return None,
            Ok(Some(output)) => output,
            Err(e) => return Some(Err(e.to_string())),
        };
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return (!error.contains("(-128)")).then(|| Err(error.into_owned()));
        }
        use std::os::unix::ffi::OsStrExt;
        let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
        std::path::PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
    };
    #[cfg(windows)]
    let path = rfd::FileDialog::new()
        .add_filter("gdi2m weights", &["pt"])
        .pick_file()?;
    Some(
        crate::model::installed()
            .and_then(|dest| crate::model::import(&path, &dest))
            .map_err(|e| e.to_string()),
    )
}

#[cfg(all(feature = "polyphonic", any(target_os = "macos", all(test, unix))))]
fn wait_for_picker(
    mut child: std::process::Child,
    cancel: std::sync::mpsc::Receiver<()>,
) -> std::io::Result<Option<std::process::Output>> {
    use std::sync::mpsc::RecvTimeoutError;
    loop {
        if !matches!(
            cancel.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Timeout)
        ) {
            let _ = child.kill();
            child.wait()?;
            return Ok(None);
        }
        match child.try_wait() {
            Ok(None) => continue,
            Ok(Some(_)) => return child.wait_with_output().map(Some),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
        }
    }
}

pub(crate) struct App {
    controls: Arc<Controls>,
    meters: Arc<Meters>,
    context: Option<GuiContext>,
    drag: Option<ParamPtr>,
    level: f32,
    #[cfg(all(feature = "polyphonic", any(windows, target_os = "macos")))]
    import: ImportJob,
}

pub(crate) fn create(controls: Arc<Controls>, meters: Arc<Meters>) -> Option<EguiEditor<App>> {
    create_egui_editor(
        EguiEditorState::from_size(LogicalSize::new(WIDTH, HEIGHT), 1.),
        RepaintNotifier::default(),
        EguiNiceSettings::new().with_tile("gt2midi"),
        App {
            controls,
            meters,
            context: None,
            drag: None,
            #[cfg(all(feature = "polyphonic", any(windows, target_os = "macos")))]
            import: ImportJob::default(),
            level: 0.,
        },
    )
}

fn note_name(n: u8) -> String {
    let names = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", names[n as usize % 12], n as i32 / 12 - 1)
}

struct View<'a> {
    ui: &'a Ui,
    origin: Pos2,
    setter: ParamSetter<'a>,
    drag: &'a mut Option<ParamPtr>,
}
impl View<'_> {
    fn point(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y)
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.point(x, y), vec2(w, h))
    }
    fn label(&self, x: f32, y: f32, text: &str, size: f32, color: Color32) {
        self.ui.painter().text(
            self.point(x, y),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(size),
            color,
        );
    }
    fn value(&self, x: f32, y: f32, text: &str, color: Color32) {
        self.ui.painter().text(
            self.point(x, y),
            Align2::RIGHT_CENTER,
            text,
            FontId::monospace(14.),
            color,
        );
    }
    fn bar(&self, y: f32, name: &str, value: &str, amount: f32, color: Color32) {
        self.label(34., y, name, 13., MUTED);
        for i in 0..36 {
            let fill = if (i as f32) < amount * 36. {
                color
            } else {
                TRACK
            };
            self.ui.painter().rect_filled(
                self.rect(105. + i as f32 * 6., y - 5., 4., 10.),
                1.,
                fill,
            );
        }
        self.value(405., y, value, color);
    }
    fn header(&self, level: f32, voice: u32, notes: u64) {
        let p = self.ui.painter();
        for (i, h) in [8., 17., 26., 13., 6.].into_iter().enumerate() {
            p.rect_filled(
                self.rect(21. + i as f32 * 5., 26. - h / 2., 3., h),
                1.,
                MINT,
            );
        }
        self.label(54., 25., "gt2midi", 23., TEXT);
        self.value(530., 26., concat!("v", env!("CARGO_PKG_VERSION")), MUTED);
        p.rect_filled(self.rect(18., 52., 516., 88.), 8., PANEL);
        let db = 20. * level.log10();
        let input = if db < -72. {
            "– dB".to_string()
        } else {
            format!("{db:.1} dB")
        };
        self.bar(81., "Input", &input, ((db + 72.) / 72.).clamp(0., 1.), MINT);
        let velocity = voice & 255;
        self.bar(
            111.,
            "Velocity",
            &velocity.to_string(),
            velocity as f32 / 127.,
            GOLD,
        );
        p.rect_filled(self.rect(419., 66., 1., 60.), 0., TRACK);
        let chord = notes.count_ones() > 1;
        let note = if chord {
            let names: Vec<_> = (0..53)
                .filter(|i| notes & (1u64 << i) != 0)
                .map(|i| note_name(i + 36))
                .collect();
            names
                .chunks(3)
                .map(|row| row.join(" "))
                .collect::<Vec<_>>()
                .join("\n")
        } else if notes != 0 {
            note_name(notes.trailing_zeros() as u8 + 36)
        } else if voice == 0 {
            "–".to_string()
        } else {
            note_name((voice >> 8) as u8)
        };
        p.text(
            self.point(477., 80.),
            Align2::CENTER_CENTER,
            note,
            FontId::monospace(if chord { 12. } else { 32. }),
            TEXT,
        );
        p.text(
            self.point(477., 115.),
            Align2::CENTER_CENTER,
            "NOTE",
            FontId::proportional(11.),
            MUTED,
        );
    }

    fn slider<P: Param>(
        &mut self,
        y: f32,
        label: &str,
        param: &P,
        format: impl FnOnce(P::Plain) -> String,
        enabled: bool,
    ) {
        let value = format(param.modulated_plain_value());
        let rail = self.rect(156., y - 2., 268., 4.);
        let ui = self.ui;
        let r = ui.interact(
            self.rect(148., y - 15., 284., 30.),
            ui.scope_id().with(label),
            if enabled {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        if enabled {
            let click = r.clicked();
            if r.drag_started() {
                *self.drag = Some(param.as_ptr());
            }
            let active = *self.drag == Some(param.as_ptr());
            if r.drag_started() || click {
                self.setter.begin_set_parameter(param);
            }
            if r.double_clicked() {
                self.setter
                    .set_parameter(param, param.default_plain_value());
            } else if ((active && r.dragged()) || click)
                && let Some(pos) = r.interact_pointer_pos()
            {
                let t = ((pos.x - rail.left()) / rail.width()).clamp(0., 1.);
                self.setter.set_parameter(param, param.preview_plain(t));
            }
            if r.drag_stopped() {
                self.cancel_drag(param);
            } else if click {
                self.setter.end_set_parameter(param);
            }
        }
        let tint = if enabled { MINT } else { TRACK };
        let fg = if enabled {
            TEXT
        } else {
            Color32::from_gray(115)
        };
        self.label(22., y, label, 15., fg);
        let p = ui.painter();
        let knob =
            rail.left_center() + vec2(rail.width() * param.unmodulated_normalized_value(), 0.);
        p.rect_filled(rail, 2., TRACK);
        p.rect_filled(
            Rect::from_min_max(rail.min, pos2(knob.x, rail.bottom())),
            2.,
            tint,
        );
        p.circle_filled(
            knob,
            if enabled && (r.hovered() || r.dragged()) {
                8.
            } else {
                6.
            },
            tint,
        );
        self.value(529., y, &value, fg);
    }
    fn cancel_drag<P: Param>(&mut self, param: &P) {
        if *self.drag == Some(param.as_ptr()) {
            self.setter.end_set_parameter(param);
            *self.drag = None;
        }
    }
    fn toggle(&self, x: f32, y: f32, w: f32, label: &str, param: &BoolParam) {
        let rect = self.rect(x, y - 13., w, 26.);
        let r = self
            .ui
            .interact(rect, self.ui.scope_id().with(label), Sense::click());
        if r.clicked() {
            self.setter.begin_set_parameter(param);
            self.setter.set_parameter(param, !param.value());
            self.setter.end_set_parameter(param);
        }
        let on = param.value();
        let p = self.ui.painter();
        p.rect_filled(
            rect,
            5.,
            if on {
                MINT
            } else if r.hovered() {
                TRACK
            } else {
                PANEL
            },
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.),
            if on { BG } else { TEXT },
        );
    }
    fn controls(&mut self, c: &Controls) {
        let integer = |n: i32| n.to_string();
        let note = |n: i32| note_name(n as u8);
        self.label(22., 165., "TRACKING", 13., MINT);
        self.slider(195., "Gate", &c.gate, |v| format!("{v:.1} dB"), true);
        self.slider(228., "Stable frames", &c.confirmations, integer, true);
        self.slider(261., "Low MIDI", &c.low, note, true);
        self.slider(294., "High MIDI", &c.high, note, true);
        self.slider(
            327.,
            "Tuning · A4",
            &c.tuning,
            |v| format!("{v:.1} Hz"),
            true,
        );
        self.ui
            .painter()
            .rect_filled(self.rect(20., 350., 512., 1.), 0., TRACK);
        let available = !c.probe.value();
        #[cfg(feature = "polyphonic")]
        let available = available && !c.polyphonic.value();
        self.label(22., 376., "PITCH BEND (EXPERIMENTAL)", 13., MINT);
        if available {
            self.toggle(408., 376., 122., "Pitch Bend", &c.pitch_bend);
        } else {
            self.value(530., 376., "Mono only", MUTED);
        }
        let enabled = available && c.pitch_bend.value();
        if !enabled {
            self.cancel_drag(&c.articulation);
            self.cancel_drag(&c.bend_range);
        }
        self.slider(
            409.,
            "Bend Range",
            &c.bend_range,
            |n| format!("±{n} st"),
            enabled,
        );
        self.slider(
            442.,
            "Articulation",
            &c.articulation,
            |v| format!("{v:.1}%"),
            enabled,
        );
        self.label(156., 465., "Bend", 13., MUTED);
        self.value(424., 465., "Retrigger", MUTED);
        self.ui
            .painter()
            .rect_filled(self.rect(20., 482., 512., 1.), 0., TRACK);
        self.label(22., 508., "VELOCITY", 13., GOLD);
        self.toggle(408., 508., 122., "Fixed Velocity", &c.fixed_velocity);
        self.velocity_sliders(c, c.fixed_velocity.value());
        self.ui
            .painter()
            .rect_filled(self.rect(20., 662., 512., 1.), 0., TRACK);
        let _hint = self.ui.painter().text(
            self.point(529., 688.),
            Align2::RIGHT_CENTER,
            "Double-click to reset",
            FontId::proportional(13.),
            MUTED,
        );
        #[cfg(all(test, feature = "polyphonic"))]
        assert!(_hint.left() >= self.point(358. + 12., 688.).x);
        self.toggle(22., 688., 98., "Pass DI", &c.dry);
        #[cfg(feature = "polyphonic")]
        self.toggle(252., 688., 106., "Polyphonic", &c.polyphonic);
        self.toggle(128., 688., 112., "Fixed A4 test", &c.probe);
    }
    fn velocity_sliders(&mut self, c: &Controls, fixed: bool) {
        let integer = |n: i32| n.to_string();
        let percent = |v: f32| format!("{v:.1}%");
        if fixed {
            self.cancel_drag(&c.velocity_gain);
            self.cancel_drag(&c.velocity_curve);
            self.cancel_drag(&c.velocity_min);
            self.cancel_drag(&c.velocity_max);
            self.slider(541., "Fixed value", &c.velocity_value, integer, true);
        } else {
            self.cancel_drag(&c.velocity_value);
            self.slider(541., "Gain", &c.velocity_gain, percent, true);
        }
        self.slider(574., "Curve", &c.velocity_curve, percent, !fixed);
        self.slider(607., "Minimum", &c.velocity_min, integer, !fixed);
        self.slider(640., "Maximum", &c.velocity_max, integer, !fixed);
    }
}
impl App {
    fn open(&mut self, context: GuiContext) {
        self.meters.peak.store(0, Relaxed);
        self.level = 0.;
        self.context = Some(context);
    }
}
impl NiceEguiApp for App {
    fn build(
        &mut self,
        _: egui::Context,
        context: GuiContext,
        _: &mut Frame,
    ) -> Result<(), baseview::HandlerError> {
        self.open(context);
        Ok(())
    }
    fn editor_closed(&mut self) {
        if let (Some(context), Some(param)) = (self.context.take(), self.drag.take()) {
            // SAFETY: drag only contains a parameter owned by self.controls, still alive here.
            unsafe { context.raw_end_set_parameter(param) };
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut Frame) {
        let Some(context) = &self.context else { return };
        ui.ctx().request_repaint_after(Duration::from_millis(33));
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0., BG);
        let mut view = View {
            drag: &mut self.drag,
            ui,
            origin: rect.center() - vec2(WIDTH, HEIGHT) * 0.5,
            setter: context.param_setter(),
        };
        self.level = f32::from_bits(self.meters.peak.swap(0, Relaxed)).max(self.level * 0.85);
        view.header(
            self.level,
            self.meters.voice.load(Relaxed),
            self.meters.notes.load(Relaxed),
        );
        #[cfg(feature = "polyphonic")]
        let polyphonic = self.controls.polyphonic.value() && !self.controls.probe.value();
        #[cfg(feature = "polyphonic")]
        if polyphonic {
            match self.meters.backend.load(Relaxed) {
                0 if self.controls.tuning.value() != 440. => {
                    view.label(185., 25., "Set A4 to 440 Hz", 13., GOLD)
                }
                0 => view.label(185., 25., "Model unavailable", 13., GOLD),
                1 => {}
                n => view.label(185., 25., &format!("Resets: {}", n - 1), 13., GOLD),
            }
        }
        #[cfg(all(feature = "polyphonic", any(windows, target_os = "macos")))]
        {
            let rect = view.rect(365., 12., 108., 26.);
            let response = ui.interact(rect, ui.scope_id().with("checkpoint"), Sense::click());
            ui.painter()
                .rect_filled(rect, 5., if response.hovered() { TRACK } else { PANEL });
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Import Model",
                FontId::proportional(13.),
                TEXT,
            );
            let job = &mut self.import.handle;
            if response.clicked() && job.is_none() {
                #[cfg(target_os = "macos")]
                let pick_and_import = {
                    let (sender, receiver) = std::sync::mpsc::channel();
                    self.import.cancel = Some(sender);
                    move || pick_and_import(receiver)
                };
                match std::thread::Builder::new()
                    .name("gt2midi-import".into())
                    .spawn(pick_and_import)
                {
                    Ok(handle) => {
                        *job = Some(handle);
                        self.import.status = None;
                    }
                    Err(_) => self.import.status = Some("Import failed"),
                }
            }
            if job.as_ref().is_some_and(|handle| handle.is_finished())
                && let Some(handle) = job.take()
            {
                self.import.status = match handle.join() {
                    Ok(None) => None,
                    Ok(Some(Ok(()))) => {
                        context.request_restart();
                        Some("Imported")
                    }
                    Ok(Some(Err(e))) => {
                        eprintln!("gt2midi: {e}");
                        Some("Import failed")
                    }
                    Err(_) => Some("Import failed"),
                };
            }
            if let Some(status) = self.import.status {
                response.on_hover_text(status);
                if !polyphonic {
                    view.label(185., 25., status, 13., MUTED);
                } else if status == "Import failed" {
                    ui.painter().rect_filled(rect, 5., PANEL);
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        status,
                        FontId::proportional(13.),
                        GOLD,
                    );
                }
            }
        }
        view.controls(&self.controls);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "polyphonic", unix))]
    #[test]
    fn dropping_import_job_cancels_picker() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let (done, result) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            done.send(wait_for_picker(child, receiver)).unwrap();
            None
        });
        let job = ImportJob {
            handle: Some(handle),
            cancel: Some(sender),
            #[cfg(target_os = "macos")]
            status: None,
        };
        let start = std::time::Instant::now();
        drop(job);
        assert!(result.try_recv().unwrap().unwrap().is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    use nice_plug::context::gui::GuiContextInner;

    #[derive(Default)]
    struct Host(AtomicU32, std::sync::Mutex<Vec<(ParamPtr, bool)>>);

    impl GuiContextInner for Host {
        fn plugin_api(&self) -> PluginApi {
            PluginApi::Clap
        }
        unsafe fn raw_begin_set_parameter(&self, p: ParamPtr) {
            self.1.lock().unwrap().push((p, true));
        }
        unsafe fn raw_end_set_parameter(&self, p: ParamPtr) {
            self.1.lock().unwrap().push((p, false));
        }
        unsafe fn raw_set_parameter_normalized(&self, _: ParamPtr, value: f32) {
            self.0.store(value.to_bits(), Relaxed);
        }
        fn get_state(&self) -> PluginState {
            unreachable!()
        }
        fn set_state(&self, _: PluginState) {
            unreachable!()
        }
        fn request_restart(&self) {
            unreachable!()
        }
    }

    #[test]
    fn editor_clicks_send_normalized_values() {
        let ctx = egui::Context::default();
        let host = Host::default();
        let controls = Controls::default();
        let mut drag = None;
        let mut frame = |events| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, HEIGHT))),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                View {
                    ui,
                    origin: Pos2::ZERO,
                    setter: ParamSetter::new(&host),
                    drag: &mut drag,
                }
                .controls(&controls);
            });
        };
        frame(vec![]);
        let mut click = |pos| {
            frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
            f32::from_bits(host.0.load(Relaxed))
        };
        #[cfg(feature = "polyphonic")]
        assert_eq!(click(pos2(305., 688.)), 1.);
        assert_eq!(click(pos2(460., 508.)), 1.);
        assert!((click(pos2(290., 195.)) - 0.5).abs() < 0.001);
    }

    #[test]
    fn switching_velocity_mode_ends_drag_once() {
        let c = Controls::default();
        for (y, fixed, param) in [
            (541., false, c.velocity_gain.as_ptr()),
            (574., false, c.velocity_curve.as_ptr()),
            (607., false, c.velocity_min.as_ptr()),
            (640., false, c.velocity_max.as_ptr()),
            (541., true, c.velocity_value.as_ptr()),
        ] {
            let ctx = egui::Context::default();
            let host = Host::default();
            let mut drag = None;
            let mut frame = |fixed, events| {
                let input = egui::RawInput {
                    events,
                    ..Default::default()
                };
                let _ = ctx.run_ui(input, |ui| {
                    View {
                        ui,
                        origin: Pos2::ZERO,
                        setter: ParamSetter::new(&host),
                        drag: &mut drag,
                    }
                    .velocity_sliders(&c, fixed);
                });
            };
            let pos = pos2(200., y);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(fixed, vec![]);
            frame(
                fixed,
                vec![egui::Event::PointerMoved(pos), button(pos, true)],
            );
            frame(fixed, vec![egui::Event::PointerMoved(pos2(250., y))]);
            assert_eq!(*host.1.lock().unwrap(), [(param, true)]);
            frame(!fixed, vec![]);
            assert_eq!(*host.1.lock().unwrap(), [(param, true), (param, false)]);
            frame(fixed, vec![button(pos2(250., y), false)]);
            assert_eq!(host.1.lock().unwrap().len(), 2);
        }
    }

    #[test]
    fn reopening_clears_only_input_level() {
        let mut app = App {
            controls: Arc::default(),
            meters: Arc::default(),
            context: None,
            drag: None,
            #[cfg(all(feature = "polyphonic", any(windows, target_os = "macos")))]
            import: ImportJob::default(),
            level: 0.9,
        };
        app.meters.input(&[0.8]);
        app.meters.voice.store(1234, Relaxed);
        app.open(GuiContext::new(Arc::new(Host::default())));
        assert_eq!(app.level, 0.);
        assert_eq!(app.meters.peak.load(Relaxed), 0);
        assert_eq!(app.meters.voice.load(Relaxed), 1234);
    }

    #[test]
    fn meters_show_output_and_clear_on_release() {
        let meters = Meters::default();
        meters.input(&[-0.7, 0.3]);
        meters.input(&[0.2]);
        assert_eq!(f32::from_bits(meters.peak.load(Relaxed)), 0.7);
        let on = crate::dsp::Event::On {
            id: 1,
            note: 40,
            velocity: 0.25,
        };
        meters.sent(crate::clap_note(
            0,
            on,
            crate::controls::Velocity::Fixed(100. / 127.),
        ));
        assert_eq!(meters.voice.load(Relaxed), (40 << 8) | 100);
        assert_eq!(note_name(40), "E2");
        let off = crate::dsp::Event::Off { id: 1, note: 40 };
        meters.sent(crate::clap_note(
            1,
            off,
            crate::controls::Velocity::Fixed(100. / 127.),
        ));
        assert_eq!(meters.voice.load(Relaxed), 0);
    }
}
