use crate::controls::Controls;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Ui, vec2};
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

mod display;
mod finish;
const WIDTH: f32 = 840.;
const HEIGHT: f32 = 574.;
const BG: Color32 = Color32::from_rgb(23, 26, 31);
const PANEL: Color32 = Color32::from_rgb(14, 17, 21);
const TRACK: Color32 = Color32::from_rgb(56, 63, 72);
const INK: Color32 = Color32::from_rgb(232, 231, 221);
const TEXT: Color32 = Color32::from_rgb(237, 241, 244);
const MUTED: Color32 = Color32::from_rgb(163, 175, 188);
const MINT: Color32 = Color32::from_rgb(91, 226, 189);
#[cfg(feature = "polyphonic")]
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
    drag: Option<(ParamPtr, f32)>,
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
    drag: &'a mut Option<(ParamPtr, f32)>,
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
    fn center(&self, x: f32, y: f32, text: &str, size: f32, color: Color32) {
        self.ui.painter().text(
            self.point(x, y),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(size),
            color,
        );
    }

    fn button(&self, rect: Rect, label: &str, on: bool, hover: bool) {
        let p = self.ui.painter();
        finish::key(self.ui, rect, hover, label);
        let lamp = rect.left_center() + vec2(17., -1.);
        p.rect_filled(
            Rect::from_center_size(lamp, vec2(12., 12.)),
            3.,
            Color32::BLACK,
        );
        if on {
            p.circle_filled(lamp, 9., Color32::from_white_alpha(22));
            p.circle_filled(lamp, 6., Color32::from_white_alpha(65));
        }
        p.rect_filled(
            Rect::from_center_size(lamp, vec2(8., 8.)),
            2.,
            if on { INK } else { TRACK },
        );
        p.text(
            rect.center() + vec2(6., 0.),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.),
            INK,
        );
    }

    fn switch(&self, x: f32, y: f32, w: f32, label: &str, param: &BoolParam, mode: Option<bool>) {
        let rect = self.rect(x, y - 17., w, 34.);
        let r = self
            .ui
            .interact(rect, self.ui.scope_id().with(label), Sense::click());
        let on = param.value() == mode.unwrap_or(true);
        if r.clicked() && (!on || mode.is_none()) {
            self.setter.begin_set_parameter(param);
            self.setter.set_parameter(param, !param.value());
            self.setter.end_set_parameter(param);
        }
        self.button(rect, label, on, r.hovered());
    }

    fn cancel_drag<P: Param>(&mut self, param: &P) {
        if self.drag.is_some_and(|(id, _)| id == param.as_ptr()) {
            self.setter.end_set_parameter(param);
            *self.drag = None;
        }
    }

    fn adjust<P: Param>(&mut self, rect: Rect, label: &str, param: &P, enabled: bool) -> bool {
        if !enabled {
            self.cancel_drag(param);
            return false;
        }
        let r = self.ui.interact(
            rect,
            self.ui.scope_id().with(label),
            Sense::click_and_drag(),
        );
        if r.double_clicked() {
            self.setter.begin_set_parameter(param);
            self.setter
                .set_parameter(param, param.default_plain_value());
            self.setter.end_set_parameter(param);
        }
        if r.drag_started() {
            self.setter.begin_set_parameter(param);
            *self.drag = Some((param.as_ptr(), param.unmodulated_normalized_value()));
        }
        // Accumulate before quantizing so even a slow drag can move an integer control.
        if r.dragged()
            && let Some((id, t)) = self.drag
            && *id == param.as_ptr()
        {
            let d = r.drag_delta();
            let scale = if self.ui.input(|i| i.modifiers.shift) {
                1800.
            } else {
                180.
            };
            *t = (*t + (d.x - d.y) / scale).clamp(0., 1.);
            self.setter.set_parameter(param, param.preview_plain(*t));
        }
        if r.drag_stopped() {
            self.cancel_drag(param);
        }
        let hot = r.hovered() || r.dragged();
        r.on_hover_text("Drag up or right · Shift for fine adjustment · Double-click to reset");
        hot
    }

    fn knob<P: Param>(
        &mut self,
        xy: (f32, f32),
        label: &str,
        param: &P,
        value: String,
        enabled: bool,
    ) {
        let (x, y) = xy;
        let large = label == "ARTICULATION";
        let radius = if large { 43. } else { 29. };
        let center = self.point(x, y);
        let hot = self.adjust(
            Rect::from_center_size(center, vec2(106., 2. * radius + 42.)),
            label,
            param,
            enabled,
        );
        let p = self.ui.painter();
        let direction = |t: f32| egui::Vec2::angled((t * 1.5 - 1.25) * std::f32::consts::PI);
        let fg = if !enabled {
            MUTED
        } else if hot {
            MINT
        } else {
            INK
        };
        finish::dial(self.ui, center, radius, label);
        for i in 0..=24 {
            let dir = direction(i as f32 / 24.);
            let len = if i % 4 == 0 { 9. } else { 5. };
            p.line_segment(
                [center + dir * (radius + 3.), center + dir * (radius + len)],
                (1., fg),
            );
        }
        let dir = direction(param.unmodulated_normalized_value());
        p.line_segment(
            [center + dir * radius * 0.33, center + dir * (radius * 0.86)],
            (3., if large { PANEL } else { fg }),
        );
        self.center(x, y - radius - 17., label, 13., fg);
        self.center(x, y + radius + 10., &value, 13., fg);
    }

    fn field<P: Param>(
        &mut self,
        x: f32,
        y: f32,
        label: &str,
        param: &P,
        value: String,
        enabled: bool,
    ) {
        let rect = self.rect(x - 53., y - 15., 106., 30.);
        let hot = self.adjust(rect, label, param, enabled);
        self.ui
            .painter()
            .rect_filled(rect.translate(vec2(0., 1.)), 4., TRACK);
        self.ui.painter().rect_filled(rect, 4., Color32::BLACK);
        self.ui.painter().rect_filled(rect.shrink(2.), 3., PANEL);
        self.center(x, y - 26., label, 12., MUTED);
        self.center(
            x,
            y,
            &value,
            15.,
            if hot {
                MINT
            } else if enabled {
                INK
            } else {
                MUTED
            },
        );
    }

    fn panel(&self) {
        let p = self.ui.painter();
        p.rect_filled(self.rect(0., 0., WIDTH, HEIGHT), 9., PANEL);
        finish::chassis(self.ui, self.rect(9., 1., WIDTH - 18., HEIGHT - 2.));
        self.label(47., 26., "gt2midi", 29., INK);
        self.label(174., 28., "G U I T A R   T O   M I D I", 12., MUTED);
        for (x, title) in [
            (42., "T R A C K I N G"),
            (311., "P I T C H   B E N D"),
            (577., "V E L O C I T Y"),
        ] {
            self.label(x, 248., title, 14., INK);
            p.rect_filled(self.rect(x + 140., 248., 81., 1.), 0., MUTED);
        }
        for x in [286., 554.] {
            p.rect_filled(self.rect(x, 240., 1., 267.), 0., MUTED);
        }
        p.rect_filled(self.rect(28., 517., 784., 1.), 0., MUTED);
    }

    fn controls(&mut self, c: &Controls) {
        #[cfg(feature = "polyphonic")]
        {
            self.switch(606., 28., 92., "MONO", &c.polyphonic, Some(false));
            self.switch(704., 28., 92., "POLY", &c.polyphonic, Some(true));
        }
        self.knob(
            (98., 318.),
            "GATE",
            &c.gate,
            format!("{:.1} dB", c.gate.value()),
            true,
        );
        self.knob(
            (217., 318.),
            "STABLE",
            &c.confirmations,
            c.confirmations.value().to_string(),
            true,
        );
        self.field(
            98.,
            409.,
            "LOW MIDI",
            &c.low,
            note_name(c.low.value() as u8),
            true,
        );
        self.field(
            217.,
            409.,
            "HIGH MIDI",
            &c.high,
            note_name(c.high.value() as u8),
            true,
        );
        self.field(
            157.,
            478.,
            "TUNING · A4",
            &c.tuning,
            format!("{:.1} Hz", c.tuning.value()),
            true,
        );
        let available = !c.probe.value();
        #[cfg(feature = "polyphonic")]
        let available = available && !c.polyphonic.value();
        if available {
            self.switch(309., 312., 100., "ENABLE", &c.pitch_bend, None);
        } else {
            self.center(359., 312., "Mono only", 13., MUTED);
        }
        let enabled = available && c.pitch_bend.value();
        self.field(
            477.,
            312.,
            "BEND RANGE",
            &c.bend_range,
            format!("±{} st", c.bend_range.value()),
            enabled,
        );
        self.knob(
            (420., 424.),
            "ARTICULATION",
            &c.articulation,
            format!("{:.1}%", c.articulation.value()),
            enabled,
        );
        self.center(346., 473., "BEND", 11., MUTED);
        self.center(496., 473., "RETRIGGER", 11., MUTED);
        self.velocity_knobs(c, c.fixed_velocity.value());
        self.switch(47., 546., 148., "PASS DI", &c.dry, None);
        self.switch(207., 546., 185., "FIXED A4 TEST", &c.probe, None);
        self.switch(404., 546., 193., "FIXED VELOCITY", &c.fixed_velocity, None);
    }

    fn velocity_knobs(&mut self, c: &Controls, fixed: bool) {
        if fixed {
            self.cancel_drag(&c.velocity_gain);
            self.knob(
                (623., 318.),
                "VALUE",
                &c.velocity_value,
                c.velocity_value.value().to_string(),
                true,
            );
        } else {
            self.cancel_drag(&c.velocity_value);
            self.knob(
                (623., 318.),
                "GAIN",
                &c.velocity_gain,
                format!("{:.1}%", c.velocity_gain.value()),
                true,
            );
        }
        self.knob(
            (744., 318.),
            "CURVE",
            &c.velocity_curve,
            format!("{:.1}%", c.velocity_curve.value()),
            !fixed,
        );
        self.knob(
            (623., 449.),
            "MIN",
            &c.velocity_min,
            c.velocity_min.value().to_string(),
            !fixed,
        );
        self.knob(
            (744., 449.),
            "MAX",
            &c.velocity_max,
            c.velocity_max.value().to_string(),
            !fixed,
        );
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
        if let (Some(context), Some((param, _))) = (self.context.take(), self.drag.take()) {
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
        view.panel();
        view.display(
            self.level,
            self.meters.voice.load(Relaxed),
            self.meters.notes.load(Relaxed),
            self.controls.gate.value(),
        );
        #[cfg(feature = "polyphonic")]
        let polyphonic = self.controls.polyphonic.value() && !self.controls.probe.value();
        #[cfg(feature = "polyphonic")]
        if polyphonic {
            match self.meters.backend.load(Relaxed) {
                0 if self.controls.tuning.value() != 440. => {
                    view.label(365., 26., "Set A4 to 440 Hz", 13., GOLD)
                }
                0 => view.label(365., 26., "Model unavailable", 13., GOLD),
                1 => {}
                n => view.label(365., 26., &format!("Resets: {}", n - 1), 13., GOLD),
            }
        }
        #[cfg(all(feature = "polyphonic", any(windows, target_os = "macos")))]
        {
            let rect = view.rect(609., 529., 187., 34.);
            let response = ui.interact(rect, ui.scope_id().with("checkpoint"), Sense::click());
            view.button(
                rect,
                "IMPORT MODEL",
                self.import.handle.is_some(),
                response.hovered(),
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
                    view.label(365., 26., status, 13., MUTED);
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
    use egui::pos2;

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
            let mut output = ctx.run_ui(input, |ui| {
                View {
                    ui,
                    origin: Pos2::ZERO,
                    setter: ParamSetter::new(&host),
                    drag: &mut drag,
                }
                .controls(&controls);
            });
            output.textures_delta.clear();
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
        assert_eq!(click(pos2(750., 28.)), 1.);
        assert_eq!(click(pos2(490., 546.)), 1.);
        assert_eq!(click(pos2(353., 312.)), 1.);
    }

    #[test]
    fn switching_velocity_mode_ends_drag_once() {
        let c = Controls::default();
        for (x, y, fixed, param) in [
            (623., 318., false, c.velocity_gain.as_ptr()),
            (744., 318., false, c.velocity_curve.as_ptr()),
            (623., 449., false, c.velocity_min.as_ptr()),
            (744., 449., false, c.velocity_max.as_ptr()),
            (623., 318., true, c.velocity_value.as_ptr()),
        ] {
            let ctx = egui::Context::default();
            let host = Host::default();
            let mut drag = None;
            let mut frame = |fixed, events| {
                let input = egui::RawInput {
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    View {
                        ui,
                        origin: Pos2::ZERO,
                        setter: ParamSetter::new(&host),
                        drag: &mut drag,
                    }
                    .velocity_knobs(&c, fixed);
                });
                output.textures_delta.clear();
            };
            let pos = pos2(x, y);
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
            frame(fixed, vec![egui::Event::PointerMoved(pos2(x + 30., y))]);
            assert_eq!(*host.1.lock().unwrap(), [(param, true)]);
            assert!(f32::from_bits(host.0.load(Relaxed)) > 0.);
            frame(!fixed, vec![]);
            assert_eq!(*host.1.lock().unwrap(), [(param, true), (param, false)]);
            frame(fixed, vec![button(pos2(x + 30., y), false)]);
            assert_eq!(host.1.lock().unwrap().len(), 2);
        }
    }

    #[test]
    fn display_lights_only_held_keys_including_sharps_and_range_limits() {
        let ctx = egui::Context::default();
        let host = Host::default();
        for keys in [&[][..], &[40], &[36, 37, 54, 61, 75, 88]] {
            let notes = keys.iter().fold(0u64, |mask, n| mask | 1u64 << (n - 36));
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                View {
                    ui,
                    origin: Pos2::ZERO,
                    setter: ParamSetter::new(&host),
                    drag: &mut None,
                }
                .display(0.1, 96, notes, -44.);
            });
            output.textures_delta.clear();
            let lit=output.shapes.iter().filter(|s|matches!(&s.shape, egui::Shape::Rect(r) if r.fill==MINT && r.rect.top()>=178.)).count();
            assert_eq!(lit, keys.len());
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
