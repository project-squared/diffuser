use crate::audio::{sample_audio_features, AudioFrameFeatures, AudioTrack, NUM_BANDS};
use crate::color::{
    accent_color, code_surface_color, contrasting_text_color, muted_text_color, RgbaColor,
};
use crate::deck::DeckMetadata;
use crate::renderer::{fill_rounded_rect, RenderEngine};
use cosmic_text::Align;
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VisualizerKind {
    #[default]
    None,
    StepSequencer,
    SpectrumBars,
    Waveform,
    CircularSpectrum,
    RadialWaveform,
    ConcentricRings,
    VuMeters,
    Lissajous,
    Starfield,
    ParticleBurst,
    DigitalRain,
    AuroraWaves,
    EqualizerGrid,
}

impl VisualizerKind {
    pub const ALL: [Self; 14] = [
        Self::None,
        Self::StepSequencer,
        Self::SpectrumBars,
        Self::Waveform,
        Self::CircularSpectrum,
        Self::RadialWaveform,
        Self::ConcentricRings,
        Self::VuMeters,
        Self::Lissajous,
        Self::Starfield,
        Self::ParticleBurst,
        Self::DigitalRain,
        Self::AuroraWaves,
        Self::EqualizerGrid,
    ];

    pub fn is_active(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::StepSequencer => "Step Sequencer",
            Self::SpectrumBars => "Spectrum Bars",
            Self::Waveform => "Waveform",
            Self::CircularSpectrum => "Circular Spectrum",
            Self::RadialWaveform => "Radial Waveform",
            Self::ConcentricRings => "Concentric Rings",
            Self::VuMeters => "VU Meters",
            Self::Lissajous => "Lissajous Scope",
            Self::Starfield => "Starfield",
            Self::ParticleBurst => "Particle Burst",
            Self::DigitalRain => "Digital Rain",
            Self::AuroraWaves => "Aurora Waves",
            Self::EqualizerGrid => "Equalizer Grid",
        }
    }
}

/// Renders the visualizer into an RGBA8 buffer of size `width * height * 4`.
#[allow(clippy::too_many_arguments)]
pub fn render_visualizer(
    engine: &mut RenderEngine,
    kind: VisualizerKind,
    meta: &DeckMetadata,
    track: Option<&AudioTrack>,
    t_secs: f32,
    total_secs: f32,
    width: u32,
    height: u32,
    show_header: bool,
    sensitivity: f32,
    side_by_side: bool,
) -> Vec<u8> {
    let mut pixmap = Pixmap::new(width, height).expect("valid visualizer pixmap dimensions");
    let bg = meta.background_color();
    pixmap.fill(Color::from_rgba8(bg.r, bg.g, bg.b, 255));

    let fg = contrasting_text_color(bg);
    let muted = muted_text_color(bg);
    let accent = accent_color(bg);
    let surface = code_surface_color(bg);
    let mut features = sample_audio_features(track, t_secs, total_secs);
    let sens = sensitivity.max(0.0);
    features.rms = (features.rms * sens).clamp(0.0, 1.0);
    for b in &mut features.bands {
        *b = (*b * sens).clamp(0.0, 1.0);
    }

    let scale = width.min(height) as f32 / 960.0;
    let pad_x = (64.0 * scale).round();
    let pad_y = (44.0 * scale).round();

    // Subtle divider separating presentation and visualizer
    let div_rect = if side_by_side {
        Rect::from_xywh(0.0, 0.0, (3.0 * scale).max(1.0), height as f32)
    } else {
        Rect::from_xywh(0.0, 0.0, width as f32, (3.0 * scale).max(1.0))
    };
    if let Some(div_rect) = div_rect {
        fill_rounded_rect(&mut pixmap, div_rect, 0.0, surface);
    }

    // Header: presentation timecode (right-aligned)
    let title_size = (26.0 * scale).max(12.0);
    let content_w = (width as f32 - pad_x * 2.0).max(100.0);

    let body_top = if show_header {
        let time_str = format!(
            "{} / {}",
            format_mm_ss(features.track_time_secs),
            format_mm_ss(features.track_duration_secs)
        );
        engine.draw_text_line(
            &mut pixmap,
            &time_str,
            pad_x,
            pad_y,
            content_w,
            title_size,
            muted,
            Some(Align::Right),
        );
        pad_y + title_size * 2.0
    } else {
        pad_y
    };
    let footer_h = (48.0 * scale).max(24.0);
    let body_h = (height as f32 - body_top - pad_y - footer_h).max(60.0);

    match kind {
        VisualizerKind::None | VisualizerKind::StepSequencer => {
            draw_step_sequencer(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                &features,
                fg,
                muted,
                accent,
                surface,
            );
        }
        VisualizerKind::SpectrumBars => {
            draw_spectrum_bars(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::Waveform => {
            draw_waveform(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                total_secs,
                track,
                &features,
                fg,
                muted,
                accent,
                surface,
            );
        }
        VisualizerKind::CircularSpectrum => {
            draw_circular_spectrum(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::RadialWaveform => {
            draw_radial_waveform(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                t_secs,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::ConcentricRings => {
            draw_concentric_rings(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                &features,
                muted,
                accent,
                surface,
            );
        }
        VisualizerKind::VuMeters => {
            draw_vu_meters(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                &features,
                fg,
                muted,
                accent,
                surface,
            );
        }
        VisualizerKind::Lissajous => {
            draw_lissajous(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                t_secs,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::Starfield => {
            draw_starfield(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                t_secs,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::ParticleBurst => {
            draw_particle_burst(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                t_secs,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::DigitalRain => {
            draw_digital_rain(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                t_secs,
                &features,
                fg,
                accent,
                surface,
            );
        }
        VisualizerKind::AuroraWaves => {
            draw_aurora_waves(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                t_secs,
                &features,
                fg,
                muted,
                accent,
            );
        }
        VisualizerKind::EqualizerGrid => {
            draw_equalizer_grid(
                &mut pixmap,
                pad_x,
                body_top,
                content_w,
                body_h,
                scale,
                &features,
                fg,
                accent,
                surface,
            );
        }
    }

    // Bottom overall progress bar
    let bar_h = (10.0 * scale).max(4.0);
    let bar_y = height as f32 - pad_y - bar_h;
    if let Some(bg_rect) = Rect::from_xywh(pad_x, bar_y, content_w, bar_h) {
        fill_rounded_rect(&mut pixmap, bg_rect, bar_h * 0.5, surface);
    }
    let fill_w = (content_w * features.track_progress).max(bar_h);
    if let Some(fg_rect) = Rect::from_xywh(pad_x, bar_y, fill_w.min(content_w), bar_h) {
        fill_rounded_rect(&mut pixmap, fg_rect, bar_h * 0.5, accent);
    }

    pixmap.take()
}

#[allow(clippy::too_many_arguments)]
fn draw_step_sequencer(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    muted: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cols = 8usize;
    let rows = 2usize;
    let total_steps = cols * rows;
    let gap = (16.0 * scale).max(6.0);
    let cell_w = (w - gap * (cols - 1) as f32) / cols as f32;
    let cell_h = (h - gap * (rows - 1) as f32) / rows as f32;
    let radius = (14.0 * scale).max(4.0);

    let active_step = ((features.track_progress * total_steps as f32).floor() as usize)
        .min(total_steps - 1);

    for step in 0..total_steps {
        let r = step / cols;
        let c = step % cols;
        let cx = x + c as f32 * (cell_w + gap);
        let cy = y + r as f32 * (cell_h + gap);

        let energy = features.bands[step % NUM_BANDS];
        let is_active = step == active_step;
        let is_past = step < active_step;

        let pad_color = if is_active {
            fg
        } else if is_past {
            blend_color(accent, fg, energy * 0.45)
        } else {
            blend_color(surface, muted, energy * 0.25)
        };

        if let Some(rect) = Rect::from_xywh(cx, cy, cell_w, cell_h) {
            fill_rounded_rect(pixmap, rect, radius, pad_color);
        }

        // Inner audio-reactive meter bar inside each pad
        let inner_pad = (10.0 * scale).max(4.0);
        let inner_w = (cell_w - inner_pad * 2.0).max(4.0);
        let max_inner_h = (cell_h - inner_pad * 2.0).max(4.0);
        let meter_h = (max_inner_h * (0.18 + 0.82 * energy)).min(max_inner_h);
        let meter_y = cy + cell_h - inner_pad - meter_h;
        let meter_color = if is_active {
            accent
        } else if is_past {
            blend_color(fg, accent, 0.35)
        } else {
            blend_color(muted, accent, energy * 0.6)
        };

        if let Some(m_rect) = Rect::from_xywh(cx + inner_pad, meter_y, inner_w, meter_h) {
            fill_rounded_rect(pixmap, m_rect, (6.0 * scale).max(2.0), meter_color);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_spectrum_bars(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let bars = NUM_BANDS;
    let gap = (12.0 * scale).max(4.0);
    let bar_w = ((w - gap * (bars - 1) as f32) / bars as f32).max(4.0);
    let radius = (8.0 * scale).max(2.0);

    for (i, &mag) in features.bands.iter().enumerate() {
        let bx = x + i as f32 * (bar_w + gap);

        // Background track
        if let Some(bg_rect) = Rect::from_xywh(bx, y, bar_w, h) {
            fill_rounded_rect(pixmap, bg_rect, radius, surface);
        }

        let bar_h = (h * (0.08 + 0.92 * mag)).clamp(bar_w, h);
        let by = y + h - bar_h;
        let color = blend_color(accent, fg, mag * 0.55);
        if let Some(bar_rect) = Rect::from_xywh(bx, by, bar_w, bar_h) {
            fill_rounded_rect(pixmap, bar_rect, radius, color);
        }

        // Peak cap
        let cap_h = (6.0 * scale).max(2.0);
        let cap_y = (by - cap_h - (4.0 * scale)).max(y);
        if let Some(cap_rect) = Rect::from_xywh(bx, cap_y, bar_w, cap_h) {
            fill_rounded_rect(pixmap, cap_rect, cap_h * 0.5, fg);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_waveform(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    total_secs: f32,
    track: Option<&AudioTrack>,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    muted: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let buckets = 64usize;
    let gap = (6.0 * scale).max(2.0);
    let bar_w = ((w - gap * (buckets - 1) as f32) / buckets as f32).max(2.0);
    let mid_y = y + h * 0.5;
    let half_h = h * 0.46;

    // Subtle center baseline
    if let Some(base_rect) = Rect::from_xywh(x, mid_y - 1.0, w, (2.0 * scale).max(1.0)) {
        fill_rounded_rect(pixmap, base_rect, 1.0, surface);
    }

    let safe_total = total_secs.max(0.001);
    for i in 0..buckets {
        let frac = i as f32 / (buckets - 1).max(1) as f32;
        let amp = if let Some(t) = track {
            let peaks = &t.waveform_peaks;
            let track_dur = t.duration_secs.max(0.001);
            let bucket_t = (frac * safe_total) % track_dur;
            let track_frac = (bucket_t / track_dur).clamp(0.0, 1.0);
            let idx = ((track_frac * peaks.len() as f32) as usize).min(peaks.len().saturating_sub(1));
            peaks[idx]
        } else {
            let band = features.bands[i % NUM_BANDS];
            0.2 + 0.65 * band
        };

        let bar_half = (half_h * (0.1 + 0.9 * amp)).max(4.0 * scale);
        let bx = x + i as f32 * (bar_w + gap);
        let color = if frac <= features.track_progress {
            blend_color(accent, fg, features.rms * 0.4)
        } else {
            blend_color(surface, muted, 0.45)
        };

        if let Some(rect) = Rect::from_xywh(bx, mid_y - bar_half, bar_w, bar_half * 2.0) {
            fill_rounded_rect(pixmap, rect, bar_w * 0.5, color);
        }
    }

    // Playhead cursor
    let head_x = x + (w * features.track_progress).clamp(0.0, w);
    let head_w = (4.0 * scale).max(2.0);
    if let Some(head_rect) = Rect::from_xywh(head_x - head_w * 0.5, y, head_w, h) {
        fill_rounded_rect(pixmap, head_rect, head_w * 0.5, fg);
    }
}

fn blend_color(a: RgbaColor, b: RgbaColor, t: f32) -> RgbaColor {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    RgbaColor::rgba(
        (a.r as f32 * inv + b.r as f32 * t).round() as u8,
        (a.g as f32 * inv + b.g as f32 * t).round() as u8,
        (a.b as f32 * inv + b.b as f32 * t).round() as u8,
        255,
    )
}

fn format_mm_ss(secs: f32) -> String {
    let total = secs.max(0.0).floor() as u32;
    let m = total / 60;
    let s = total % 60;
    format!("{m:02}:{s:02}")
}

fn make_paint(color: RgbaColor, alpha_mul: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    let a = ((color.a as f32) * alpha_mul.clamp(0.0, 1.0)).round() as u8;
    paint.set_color_rgba8(color.r, color.g, color.b, a);
    paint.anti_alias = true;
    paint
}

fn stroke_path(
    pixmap: &mut Pixmap,
    path: &tiny_skia::Path,
    color: RgbaColor,
    alpha_mul: f32,
    width: f32,
) {
    let paint = make_paint(color, alpha_mul);
    let stroke = Stroke {
        width: width.max(1.0),
        ..Default::default()
    };
    pixmap.stroke_path(path, &paint, &stroke, Transform::identity(), None);
}

#[allow(clippy::too_many_arguments)]
fn draw_circular_spectrum(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let max_r = w.min(h) * 0.44;
    let base_r = max_r * (0.32 + features.rms * 0.10);

    // Subtle inner ring
    if let Some(circle) = PathBuilder::from_circle(cx, cy, base_r * 0.92) {
        stroke_path(pixmap, &circle, surface, 1.0, 3.0 * scale);
    }

    let bar_count = NUM_BANDS * 2;
    let stroke_w = (10.0 * scale).max(2.0);
    for i in 0..bar_count {
        let band = features.bands[i % NUM_BANDS];
        let angle = (i as f32 / bar_count as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let len = base_r + band * (max_r - base_r);
        let x0 = cx + angle.cos() * base_r;
        let y0 = cy + angle.sin() * base_r;
        let x1 = cx + angle.cos() * len;
        let y1 = cy + angle.sin() * len;

        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            let color = if band > 0.65 { accent } else { fg };
            stroke_path(pixmap, &path, color, 0.35 + band * 0.65, stroke_w);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_radial_waveform(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    t_secs: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let base_r = w.min(h) * 0.28;
    let amp = w.min(h) * 0.16;

    if let Some(guide) = PathBuilder::from_circle(cx, cy, base_r) {
        stroke_path(pixmap, &guide, surface, 0.8, 2.0 * scale);
    }

    let points = 96usize;
    let mut pb = PathBuilder::new();
    for i in 0..=points {
        let frac = (i % points) as f32 / points as f32;
        let angle = frac * std::f32::consts::TAU;
        let b_idx = ((frac * NUM_BANDS as f32) as usize) % NUM_BANDS;
        let next_idx = (b_idx + 1) % NUM_BANDS;
        let blend = (frac * NUM_BANDS as f32).fract();
        let band = features.bands[b_idx] * (1.0 - blend) + features.bands[next_idx] * blend;
        let ripple = (angle * 6.0 + t_secs * 4.0).sin() * 0.25 * features.rms;
        let r = base_r + (band - 0.2 + ripple) * amp;
        let px = cx + angle.cos() * r;
        let py = cy + angle.sin() * r;
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        stroke_path(pixmap, &path, accent, 0.95, 4.0 * scale);
    }
    if let Some(core) = PathBuilder::from_circle(cx, cy, base_r * (0.25 + features.rms * 0.2)) {
        let paint = make_paint(fg, 0.18 + features.rms * 0.35);
        pixmap.fill_path(&core, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_concentric_rings(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    features: &AudioFrameFeatures,
    muted: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let max_r = w.min(h) * 0.45;
    let rings = NUM_BANDS.min(12);

    for i in 0..rings {
        let frac = (i + 1) as f32 / rings as f32;
        let band = features.bands[i % NUM_BANDS];
        let r = (max_r * frac * (0.65 + band * 0.45)).clamp(4.0, max_r);
        if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
            let color = if band > 0.45 {
                accent
            } else if band > 0.18 {
                muted
            } else {
                surface
            };
            let stroke_w = (1.5 + band * 12.0) * scale;
            stroke_path(pixmap, &circle, color, 0.30 + band * 0.70, stroke_w);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_vu_meters(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    muted: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cols = 6usize;
    let gap = 16.0 * scale;
    let col_w = ((w - gap * (cols - 1) as f32) / cols as f32).max(16.0);
    let segments = 16usize;
    let seg_gap = 6.0 * scale;
    let seg_h = ((h - seg_gap * (segments - 1) as f32) / segments as f32).max(4.0);

    for c in 0..cols {
        let band_idx = (c * NUM_BANDS) / cols;
        let level = (features.bands[band_idx] * 0.8 + features.rms * 0.25).clamp(0.0, 1.0);
        let active_segs = (level * segments as f32).round() as usize;
        let cx = x + c as f32 * (col_w + gap);

        for s in 0..segments {
            let sy = y + h - (s + 1) as f32 * seg_h - s as f32 * seg_gap;
            let color = if s < active_segs {
                if s >= segments * 3 / 4 {
                    accent
                } else if s >= segments / 2 {
                    fg
                } else {
                    muted
                }
            } else {
                surface
            };
            if let Some(rect) = Rect::from_xywh(cx, sy, col_w, seg_h) {
                fill_rounded_rect(pixmap, rect, 3.0 * scale, color);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_lissajous(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    t_secs: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let rx = w * 0.42;
    let ry = h * 0.40;

    // Crosshair guides
    let mut guide = PathBuilder::new();
    guide.move_to(x, cy);
    guide.line_to(x + w, cy);
    guide.move_to(cx, y);
    guide.line_to(cx, y + h);
    if let Some(path) = guide.finish() {
        stroke_path(pixmap, &path, surface, 0.6, 1.5 * scale);
    }

    let freq_x = 2.0 + (features.bands[1] * 3.0).round();
    let freq_y = 3.0 + (features.bands[NUM_BANDS / 2] * 3.0).round();
    let phase = t_secs * 1.8 + features.rms * 2.5;
    let steps = 180usize;

    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let u = (i as f32 / steps as f32) * std::f32::consts::TAU;
        let px = cx + (u * freq_x + phase).sin() * rx * (0.65 + features.rms * 0.35);
        let py = cy + (u * freq_y).sin() * ry * (0.65 + features.bands[0] * 0.35);
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        stroke_path(pixmap, &path, fg, 0.25, 8.0 * scale);
        stroke_path(pixmap, &path, accent, 0.95, 3.0 * scale);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_starfield(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    t_secs: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let stars = 72usize;
    let speed = 0.35 + features.rms * 1.4;

    for i in 0..stars {
        // Hash constant intentionally kept at full precision (decorative noise seed).
        #[allow(clippy::excessive_precision)]
        let seed = (i as f32 * 12.9898).sin() * 43758.5453;
        let angle = (seed.fract().abs()) * std::f32::consts::TAU;
        let z = ((seed * 0.37).fract().abs() - (t_secs * speed * 0.25)).rem_euclid(1.0);
        let depth = (1.0 - z).max(0.05);
        let dist = depth * depth * w.max(h) * 0.55;
        let sx = cx + angle.cos() * dist;
        let sy = cy + angle.sin() * dist;

        if sx >= x && sx <= x + w && sy >= y && sy <= y + h {
            let r = (1.5 + depth * 4.5 * (1.0 + features.rms)) * scale;
            let color = if i % 5 == 0 {
                accent
            } else if depth > 0.6 {
                fg
            } else {
                surface
            };
            if let Some(dot) = PathBuilder::from_circle(sx, sy, r) {
                let paint = make_paint(color, 0.3 + depth * 0.7);
                pixmap.fill_path(&dot, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_particle_burst(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    t_secs: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let max_r = w.min(h) * 0.45;
    let count = 64usize;

    for i in 0..count {
        let band = features.bands[i % NUM_BANDS];
        let angle = (i as f32 / count as f32) * std::f32::consts::TAU + t_secs * 0.4;
        let pulse = ((t_secs * 1.5 + i as f32 * 0.13).sin() * 0.5 + 0.5) * 0.3;
        let r = max_r * (0.18 + band * 0.65 + pulse);
        let px = cx + angle.cos() * r;
        let py = cy + angle.sin() * r;
        let dot_r = (3.0 + band * 8.0) * scale;
        let color = if band > 0.55 {
            accent
        } else if band > 0.25 {
            fg
        } else {
            surface
        };
        if let Some(dot) = PathBuilder::from_circle(px, py, dot_r) {
            let paint = make_paint(color, 0.4 + band * 0.6);
            pixmap.fill_path(&dot, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_digital_rain(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    t_secs: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cols = 12usize;
    let rows = 20usize;
    let gap = 6.0 * scale;
    let cell_w = ((w - gap * (cols - 1) as f32) / cols as f32).max(6.0);
    let cell_h = ((h - gap * (rows - 1) as f32) / rows as f32).max(6.0);

    for c in 0..cols {
        let band = features.bands[c % NUM_BANDS];
        let speed = 3.0 + (c % 4) as f32 * 1.5 + band * 6.0;
        let head = ((t_secs * speed + c as f32 * 3.7) % (rows as f32 + 6.0)) as isize;
        let trail = (4.0 + band * 8.0).round() as isize;
        let cx = x + c as f32 * (cell_w + gap);

        for r in 0..rows {
            let dist = head - r as isize;
            let color = if dist == 0 {
                accent
            } else if dist > 0 && dist <= trail {
                fg
            } else {
                surface
            };
            let ry = y + r as f32 * (cell_h + gap);
            if let Some(rect) = Rect::from_xywh(cx, ry, cell_w, cell_h) {
                fill_rounded_rect(pixmap, rect, 2.0 * scale, color);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_aurora_waves(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    t_secs: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    muted: RgbaColor,
    accent: RgbaColor,
) {
    let layers = 5usize;
    let steps = 80usize;

    for l in 0..layers {
        let band = features.bands[(l * 2) % NUM_BANDS];
        let base_y = y + h * (0.25 + l as f32 * 0.13);
        let amp = h * (0.06 + band * 0.14);
        let freq = 2.0 + l as f32 * 0.7;
        let phase = t_secs * (1.2 + l as f32 * 0.35) + l as f32;

        let mut pb = PathBuilder::new();
        for s in 0..=steps {
            let frac = s as f32 / steps as f32;
            let px = x + frac * w;
            let py = base_y + (frac * std::f32::consts::TAU * freq + phase).sin() * amp;
            if s == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(path) = pb.finish() {
            let color = if l % 2 == 0 { accent } else if l == 1 { fg } else { muted };
            stroke_path(pixmap, &path, color, 0.45 + band * 0.55, (4.0 + band * 6.0) * scale);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_equalizer_grid(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scale: f32,
    features: &AudioFrameFeatures,
    fg: RgbaColor,
    accent: RgbaColor,
    surface: RgbaColor,
) {
    let cols = NUM_BANDS.min(12);
    let rows = 12usize;
    let gap = 8.0 * scale;
    let cell_w = ((w - gap * (cols - 1) as f32) / cols as f32).max(6.0);
    let cell_h = ((h - gap * (rows - 1) as f32) / rows as f32).max(6.0);

    for c in 0..cols {
        let level = features.bands[c % NUM_BANDS].clamp(0.0, 1.0);
        let lit_rows = (level * rows as f32).round() as usize;
        let cx = x + c as f32 * (cell_w + gap);

        for r in 0..rows {
            let from_bottom = rows - 1 - r;
            let color = if from_bottom < lit_rows {
                if from_bottom >= rows * 2 / 3 {
                    accent
                } else {
                    fg
                }
            } else {
                surface
            };
            let ry = y + r as f32 * (cell_h + gap);
            if let Some(rect) = Rect::from_xywh(cx, ry, cell_w, cell_h) {
                fill_rounded_rect(pixmap, rect, 4.0 * scale, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_visualizers_with_exact_buffer_size() {
        let mut engine = RenderEngine::new();
        let meta = DeckMetadata::default();
        for kind in [
            VisualizerKind::StepSequencer,
            VisualizerKind::SpectrumBars,
            VisualizerKind::Waveform,
        ] {
            let buf = render_visualizer(
                &mut engine,
                kind,
                &meta,
                None,
                1.5,
                10.0,
                540,
                480,
                true,
                1.5,
                false,
            );
            assert_eq!(buf.len(), 540 * 480 * 4);
            let buf_no_hdr = render_visualizer(
                &mut engine,
                kind,
                &meta,
                None,
                1.5,
                10.0,
                540,
                480,
                false,
                1.5,
                false,
            );
            assert_eq!(buf_no_hdr.len(), 540 * 480 * 4);
        }
    }
}
