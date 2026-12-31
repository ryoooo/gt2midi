// Static material maps belong to the editor context, never the audio thread.
use super::*;

fn gray(value: f32) -> Color32 {
    Color32::from_gray(value as u8)
}

fn texture(
    ui: &Ui,
    name: &'static str,
    size: [usize; 2],
    sample: impl Fn(f32, f32) -> Color32,
) -> egui::TextureHandle {
    cached(ui, name, || {
        let [w, h] = size;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                pixels.push(sample(
                    (x as f32 + 0.5) / w as f32,
                    (y as f32 + 0.5) / h as f32,
                ));
            }
        }
        egui::ColorImage::new(size, pixels)
    })
}

fn cached(
    ui: &Ui,
    name: &'static str,
    make: impl FnOnce() -> egui::ColorImage,
) -> egui::TextureHandle {
    let ctx = ui.ctx();
    let id = egui::Id::unique(name);
    if let Some(handle) = ctx.data(|d| d.get_temp(id)) {
        return handle;
    }
    let handle = ctx.load_texture(name, make(), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

fn surface(ui: &Ui, rect: Rect, radius: u8, map: egui::TextureHandle) {
    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.));
    ui.painter().add(
        egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(map.id(), uv),
    );
}

// Cool black aluminium, fading to neutral silver on the exposed edges.
fn aluminium(size: [usize; 2], bytes: &[u8]) -> egui::ColorImage {
    let pixels = bytes
        .iter()
        .map(|&v| {
            let v = v.saturating_sub(14);
            let tint = v.min(255 - v) / 12;
            Color32::from_rgb(v - tint, v, v + tint)
        })
        .collect();
    egui::ColorImage::new(size, pixels)
}

pub(super) fn chassis(ui: &Ui, rect: Rect) {
    const PANEL_MAP: &[u8; 822 * 572] = include_bytes!("../../assets/chassis.l8");
    let map = cached(ui, "rack/chassis", || aluminium([822, 572], PANEL_MAP));
    surface(ui, rect, 7, map);
}

pub(super) fn dial(ui: &Ui, center: Pos2, r: f32, label: &str) {
    // Blender renders the stationary lighting. Only the index moves with the parameter.
    const SIZE: usize = 192;
    const MAP: &[u8; SIZE * SIZE * 2 * 6] = include_bytes!("../../assets/graphite.la8");
    let graphite = MAP.as_chunks::<{ SIZE * SIZE * 2 }>().0;
    let (name, bytes) = match label {
        "ARTICULATION" => ("rack/silver", include_bytes!("../../assets/silver.la8")),
        "STABLE" => ("rack/stable", &graphite[1]),
        "GAIN" | "VALUE" => ("rack/gain", &graphite[2]),
        "CURVE" => ("rack/curve", &graphite[3]),
        "MIN" => ("rack/min", &graphite[4]),
        "MAX" => ("rack/max", &graphite[5]),
        _ => ("rack/gate", &graphite[0]),
    };
    let map = cached(ui, name, || {
        let pixels = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|la| Color32::from_rgba_unmultiplied(la[0], la[0], la[0], la[1]))
            .collect();
        egui::ColorImage::new([SIZE, SIZE], pixels)
    });
    let p = ui.painter();
    for i in (0..8).rev() {
        p.circle_filled(
            center + vec2(1., 6.),
            r + i as f32,
            Color32::from_black_alpha(30),
        );
    }
    // Match the orthographic camera and its slight elevation in render_dials.py.
    let rect = Rect::from_center_size(center + vec2(0., 0.065 * r), vec2(2.16 * r, 2.16 * r));
    surface(ui, rect, 0, map);
}

pub(super) fn key(ui: &Ui, rect: Rect, hover: bool, label: &str) {
    let p = ui.painter();
    p.rect_filled(
        rect.translate(vec2(0., 2.)),
        5.,
        Color32::from_black_alpha(145),
    );
    p.rect_filled(rect, 5., Color32::BLACK);
    const KEYS: &[u8; 160 * 32 * 7] = include_bytes!("../../assets/key.l8");
    let (name, index) = match label {
        "POLY" => ("rack/poly", 1),
        "ENABLE" => ("rack/bend", 2),
        "PASS DI" => ("rack/di", 3),
        "FIXED A4 TEST" => ("rack/a4", 4),
        "FIXED VELOCITY" => ("rack/fixed", 5),
        "IMPORT MODEL" => ("rack/import", 6),
        _ => ("rack/mono", 0),
    };
    let map = cached(ui, name, || {
        aluminium([160, 32], &KEYS.as_chunks::<{ 160 * 32 }>().0[index])
    });
    let face = rect.shrink(2.).translate(vec2(0., -1.));
    p.rect_filled(face, 4., if hover { TEXT } else { gray(55.) });
    surface(ui, face.shrink(1.), 3, map);
}

pub(super) fn glass(ui: &Ui, rect: Rect) {
    let map = texture(ui, "rack/glass", [396, 86], |u, v| {
        let reflection = (1. - u * 5. - v).max(0.);
        let value = 5. + reflection * reflection * 52. + (1. - v) * 4.;
        Color32::from_rgb(value as u8, (value + 1.) as u8, (value + 3.) as u8)
    });
    surface(ui, rect, 9, map);
}
