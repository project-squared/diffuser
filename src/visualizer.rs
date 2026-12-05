use crate::audio::{sample_audio_features, AudioFrameFeatures, AudioTrack, NUM_BANDS};
use crate::color::{
    accent_color, code_surface_color, contrasting_text_color, muted_text_color, RgbaColor,
};
use crate::deck::DeckMetadata;
use crate::renderer::{fill_rounded_rect, RenderEngine};
use cosmic_text::Align;
use tiny_skia::{Color, Pixmap, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VisualizerKind {
    #[default]
    None,
    StepSequencer,
    SpectrumBars,
    Waveform,
}

impl VisualizerKind {
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::StepSequencer,
        Self::SpectrumBars,
        Self::Waveform,
    ];

    pub fn is_vertical(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "None (16:9)",
            Self::StepSequencer => "Step Sequencer (9:16)",
            Self::SpectrumBars => "Spectrum Bars (9:16)",
            Self::Waveform => "Waveform (9:16)",
        }
    }
}

/// Renders the visualizer into an RGBA8 buffer of size `width * height * 4`.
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
) -> Vec<u8> {
    let mut pixmap = Pixmap::new(width, height).expect("valid visualizer pixmap dimensions");
    let bg = meta.background_color();
    pixmap.fill(Color::from_rgba8(bg.r, bg.g, bg.b, 255));

    let fg = contrasting_text_color(bg);
    let muted = muted_text_color(bg);
    let accent = accent_color(bg);
    let surface = code_surface_color(bg);
    let features = sample_audio_features(track, t_secs, total_secs);

    let scale = height as f32 / 960.0;
    let pad_x = (64.0 * scale).round();
    let pad_y = (44.0 * scale).round();

    // Subtle top divider separating presentation (top half) and visualizer (bottom half)
    if let Some(div_rect) = Rect::from_xywh(0.0, 0.0, width as f32, (3.0 * scale).max(1.0)) {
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
            let buf = render_visualizer(&mut engine, kind, &meta, None, 1.5, 10.0, 540, 480, true);
            assert_eq!(buf.len(), 540 * 480 * 4);
            let buf_no_hdr =
                render_visualizer(&mut engine, kind, &meta, None, 1.5, 10.0, 540, 480, false);
            assert_eq!(buf_no_hdr.len(), 540 * 480 * 4);
        }
    }
}
