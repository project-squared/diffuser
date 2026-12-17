use crate::audio::AudioTrack;
use crate::deck::Deck;
use crate::post_process::{
    frame_params_from_audio, GpuPostProcessor, PostProcessConfig, PostProcessEffect,
};
use crate::renderer::{blend_frames, RenderEngine};
use crate::timing::{sample_timeline_at, total_duration, SlideWindow};
use crate::visualizer::{render_visualizer, VisualizerKind};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum AspectRatio {
    #[default]
    R16x9,
    R9x16,
    R1x1,
    R3x4,
    R4x3,
}

impl AspectRatio {
    pub const ALL: [Self; 5] = [Self::R16x9, Self::R9x16, Self::R1x1, Self::R3x4, Self::R4x3];

    pub fn label(&self) -> &'static str {
        match self {
            Self::R16x9 => "16:9",
            Self::R9x16 => "9:16",
            Self::R1x1 => "1:1",
            Self::R3x4 => "3:4",
            Self::R4x3 => "4:3",
        }
    }

    pub fn ratio(&self) -> (u32, u32) {
        match self {
            Self::R16x9 => (16, 9),
            Self::R9x16 => (9, 16),
            Self::R1x1 => (1, 1),
            Self::R3x4 => (3, 4),
            Self::R4x3 => (4, 3),
        }
    }

    pub fn is_landscape(&self) -> bool {
        matches!(self, Self::R16x9 | Self::R4x3)
    }

    pub fn preview_dimensions(&self) -> (u32, u32) {
        match self {
            Self::R16x9 => (960, 540),
            Self::R9x16 => (540, 960),
            Self::R1x1 => (540, 540),
            Self::R4x3 => (720, 540),
            Self::R3x4 => (540, 720),
        }
    }
}

// `LongEdge`, `ALL`, and `label` are part of the export-settings surface and
// exercised by tests; only `ShortEdge` is constructed by the current UI.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResolutionAnchor {
    #[default]
    ShortEdge,
    LongEdge,
}

#[allow(dead_code)]
impl ResolutionAnchor {
    pub const ALL: [Self; 2] = [Self::ShortEdge, Self::LongEdge];

    pub fn label(&self) -> &'static str {
        match self {
            Self::ShortEdge => "Short Edge",
            Self::LongEdge => "Long Edge",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitOrientation {
    TopBottom,
    SideBySide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLayout {
    pub total_w: u32,
    pub total_h: u32,
    pub slide_w: u32,
    pub slide_h: u32,
    pub vis_w: u32,
    pub vis_h: u32,
    pub split: Option<SplitOrientation>,
}

impl FrameLayout {
    pub fn compute(total_w: u32, total_h: u32, aspect: AspectRatio, vis_active: bool) -> Self {
        if !vis_active {
            return Self {
                total_w,
                total_h,
                slide_w: total_w,
                slide_h: total_h,
                vis_w: 0,
                vis_h: 0,
                split: None,
            };
        }
        if aspect.is_landscape() {
            let slide_w = total_w / 2;
            let vis_w = total_w - slide_w;
            Self {
                total_w,
                total_h,
                slide_w,
                slide_h: total_h,
                vis_w,
                vis_h: total_h,
                split: Some(SplitOrientation::SideBySide),
            }
        } else {
            let slide_h = total_h / 2;
            let vis_h = total_h - slide_h;
            Self {
                total_w,
                total_h,
                slide_w: total_w,
                slide_h,
                vis_w: total_w,
                vis_h,
                split: Some(SplitOrientation::TopBottom),
            }
        }
    }
}

/// Composes `slide_rgba` and `vis_rgba` into `out_rgba` according to `layout`.
pub fn compose_split_frame(
    slide_rgba: &[u8],
    vis_rgba: &[u8],
    layout: FrameLayout,
    out_rgba: &mut [u8],
) {
    match layout.split {
        None => {
            out_rgba.copy_from_slice(slide_rgba);
        }
        Some(SplitOrientation::TopBottom) => {
            let slide_bytes = slide_rgba.len();
            out_rgba[..slide_bytes].copy_from_slice(slide_rgba);
            out_rgba[slide_bytes..].copy_from_slice(vis_rgba);
        }
        Some(SplitOrientation::SideBySide) => {
            let slide_row_bytes = (layout.slide_w * 4) as usize;
            let vis_row_bytes = (layout.vis_w * 4) as usize;
            let total_row_bytes = (layout.total_w * 4) as usize;
            for y in 0..layout.total_h as usize {
                let dst_start = y * total_row_bytes;
                let slide_start = y * slide_row_bytes;
                let vis_start = y * vis_row_bytes;
                out_rgba[dst_start..dst_start + slide_row_bytes]
                    .copy_from_slice(&slide_rgba[slide_start..slide_start + slide_row_bytes]);
                out_rgba[dst_start + slide_row_bytes..dst_start + total_row_bytes]
                    .copy_from_slice(&vis_rgba[vis_start..vis_start + vis_row_bytes]);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionPreset {
    Hd720,
    FullHd1080,
    Uhd4K,
}

impl ResolutionPreset {
    fn short_base(&self) -> u32 {
        match self {
            Self::Hd720 => 720,
            Self::FullHd1080 => 1080,
            Self::Uhd4K => 2160,
        }
    }

    fn long_base(&self) -> u32 {
        match self {
            Self::Hd720 => 1280,
            Self::FullHd1080 => 1920,
            Self::Uhd4K => 3840,
        }
    }

    fn short_name(&self) -> &'static str {
        match self {
            Self::Hd720 => "720p",
            Self::FullHd1080 => "1080p",
            Self::Uhd4K => "4K",
        }
    }

    pub fn dimensions_for(&self, aspect: AspectRatio, anchor: ResolutionAnchor) -> (u32, u32) {
        let (rw, rh) = aspect.ratio();
        let (w, h) = match anchor {
            ResolutionAnchor::ShortEdge => {
                let base = self.short_base();
                if rw <= rh {
                    (base, (base * rh) / rw)
                } else {
                    ((base * rw) / rh, base)
                }
            }
            ResolutionAnchor::LongEdge => {
                let base = self.long_base();
                if rw >= rh {
                    (base, (base * rh) / rw)
                } else {
                    ((base * rw) / rh, base)
                }
            }
        };
        (w & !1, h & !1)
    }

    pub fn label_for(&self, aspect: AspectRatio, anchor: ResolutionAnchor) -> String {
        let (w, h) = self.dimensions_for(aspect, anchor);
        format!("{} ({w}×{h})", self.short_name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompressionPreset {
    High,
    #[default]
    Balanced,
    Small,
}

impl CompressionPreset {
    pub const ALL: [Self; 3] = [Self::High, Self::Balanced, Self::Small];

    pub fn label(&self) -> &'static str {
        match self {
            Self::High => "High Quality",
            Self::Balanced => "Balanced",
            Self::Small => "Small File",
        }
    }

    pub fn libx264_args(&self) -> Vec<&'static str> {
        match self {
            Self::High => vec!["-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "faster", "-crf", "18"],
            Self::Balanced => vec![
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "faster", "-crf", "23", "-tune", "stillimage",
            ],
            Self::Small => vec![
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "fast", "-crf", "28", "-tune", "stillimage",
            ],
        }
    }

    pub fn videotoolbox_args(&self) -> Vec<&'static str> {
        match self {
            Self::High => vec!["-c:v", "h264_videotoolbox", "-pix_fmt", "yuv420p", "-q:v", "75"],
            Self::Balanced => vec!["-c:v", "h264_videotoolbox", "-pix_fmt", "yuv420p", "-q:v", "60"],
            Self::Small => vec!["-c:v", "h264_videotoolbox", "-pix_fmt", "yuv420p", "-q:v", "45"],
        }
    }
}

pub fn has_videotoolbox() -> bool {
    static HAS_VT: OnceLock<bool> = OnceLock::new();
    *HAS_VT.get_or_init(|| {
        Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("h264_videotoolbox"))
            .unwrap_or(false)
    })
}

pub struct ExportSettings {
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatio,
    pub resolution_anchor: ResolutionAnchor,
    pub fps: u32,
    pub transition_secs: f32,
    pub output_path: PathBuf,
    pub visualizer: VisualizerKind,
    pub show_visualizer_header: bool,
    pub visualizer_sensitivity: f32,
    pub post_process: PostProcessConfig,
    pub audio_track: Option<AudioTrack>,
    pub audio_volume: f32,
    pub compression: CompressionPreset,
    pub hw_accel: bool,
}

#[derive(Debug, Clone)]
pub enum ExportState {
    RenderingSlides,
    Encoding { frames_done: usize, total_frames: usize },
    Done(PathBuf),
    Cancelled,
    Error(String),
}

pub struct ExportHandle {
    pub rx: mpsc::Receiver<ExportState>,
    pub cancel: Arc<AtomicBool>,
}

pub fn start_export(
    deck: Deck,
    windows: Vec<SlideWindow>,
    settings: ExportSettings,
) -> ExportHandle {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);

    std::thread::spawn(move || {
        let result = run_export(&deck, &windows, &settings, &tx, &cancel_worker);
        match result {
            Ok(()) => {
                if cancel_worker.load(Ordering::Relaxed) {
                    let _ = tx.send(ExportState::Cancelled);
                } else {
                    let _ = tx.send(ExportState::Done(settings.output_path));
                }
            }
            Err(err) => {
                let _ = tx.send(ExportState::Error(err));
            }
        }
    });

    ExportHandle { rx, cancel }
}

fn run_export(
    deck: &Deck,
    windows: &[SlideWindow],
    settings: &ExportSettings,
    tx: &mpsc::Sender<ExportState>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if deck.slides.is_empty() || windows.is_empty() {
        return Err("Presentation has no slides to export.".to_string());
    }

    let _ = tx.send(ExportState::RenderingSlides);
    let vis_active = settings.visualizer.is_active();
    let (width, height) = settings
        .resolution
        .dimensions_for(settings.aspect_ratio, settings.resolution_anchor);
    let layout = FrameLayout::compute(width, height, settings.aspect_ratio, vis_active);
    let mut engine = RenderEngine::new();

    let mut slide_buffers = Vec::with_capacity(deck.slides.len());
    for slide in &deck.slides {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        slide_buffers.push(engine.render_slide(
            slide,
            &deck.metadata,
            layout.slide_w,
            layout.slide_h,
        ));
    }

    let total_secs = total_duration(windows);
    let total_frames = ((total_secs * settings.fps as f32).ceil() as usize).max(1);
    let size_arg = format!("{width}x{height}");
    let fps_arg = settings.fps.to_string();

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &size_arg,
        "-r",
        &fps_arg,
        "-i",
        "-",
    ]);

    if let Some(track) = &settings.audio_track {
        if track.duration_secs < total_secs {
            cmd.args(["-stream_loop", "-1"]);
        }
        cmd.arg("-i").arg(&track.path);
    }

    let use_vt = settings.hw_accel && has_videotoolbox();
    let v_args = if use_vt {
        settings.compression.videotoolbox_args()
    } else {
        settings.compression.libx264_args()
    };
    cmd.args(&v_args);
    cmd.args(["-movflags", "+faststart"]);

    if settings.audio_track.is_some() {
        let fade_dur = 1.0f32.min(total_secs * 0.25);
        let fade_start = (total_secs - fade_dur).max(0.0);
        let af = format!(
            "volume={:.3},afade=t=out:st={:.3}:d={:.3}",
            settings.audio_volume.clamp(0.0, 1.0),
            fade_start,
            fade_dur
        );
        let dur_arg = format!("{total_secs:.3}");
        cmd.args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-af",
            &af,
            "-t",
            &dur_arg,
        ]);
    }

    let mut child = cmd
        .arg(&settings.output_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to launch ffmpeg (is it installed in PATH?): {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Failed to open ffmpeg stdin".to_string())?;

    let slide_bytes = (layout.slide_w * layout.slide_h * 4) as usize;
    let mut blend_buf = vec![0u8; slide_bytes];
    let mut full_frame_buf = if vis_active {
        vec![0u8; (width * height * 4) as usize]
    } else {
        Vec::new()
    };

    let shader_active = settings.post_process.effect != PostProcessEffect::None
        && settings.post_process.intensity > 0.001
        && (vis_active || settings.post_process.apply_to_slides);
    let mut gpu_post = if shader_active {
        Some(GpuPostProcessor::new()?)
    } else {
        None
    };

    let (frame_tx, frame_rx) = mpsc::sync_channel::<Vec<u8>>(4);
    let writer_tx = tx.clone();
    let writer_handle = std::thread::spawn(move || -> Result<(), String> {
        let mut frames_done = 0usize;
        for frame in frame_rx {
            stdin
                .write_all(&frame)
                .map_err(|e| format!("Failed writing frame to ffmpeg: {e}"))?;
            frames_done += 1;
            if frames_done % 5 == 0 || frames_done == total_frames {
                let _ = writer_tx.send(ExportState::Encoding {
                    frames_done,
                    total_frames,
                });
            }
        }
        drop(stdin);
        Ok(())
    });

    for frame_idx in 0..total_frames {
        if cancel.load(Ordering::Relaxed) {
            drop(frame_tx);
            let _ = writer_handle.join();
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }

        let t = frame_idx as f32 / settings.fps as f32;
        if let Some(sample) = sample_timeline_at(windows, t, settings.transition_secs) {
            let mut blended = false;
            let slide_slice: &[u8] = if let Some(next) = sample.next_idx {
                if sample.blend_alpha > 0.001 {
                    blend_frames(
                        &slide_buffers[sample.current_idx],
                        &slide_buffers[next],
                        sample.blend_alpha,
                        &mut blend_buf,
                    );
                    blended = true;
                    &blend_buf
                } else {
                    &slide_buffers[sample.current_idx]
                }
            } else {
                &slide_buffers[sample.current_idx]
            };

            let params = gpu_post.as_ref().map(|_| {
                frame_params_from_audio(
                    settings.audio_track.as_ref(),
                    t,
                    total_secs,
                    settings.visualizer_sensitivity,
                )
            });

            let frame_vec: Vec<u8> = if vis_active {
                let side_by_side = layout.split == Some(SplitOrientation::SideBySide);
                let mut vis_buf = render_visualizer(
                    &mut engine,
                    settings.visualizer,
                    &deck.metadata,
                    settings.audio_track.as_ref(),
                    t,
                    total_secs,
                    layout.vis_w,
                    layout.vis_h,
                    settings.show_visualizer_header,
                    settings.visualizer_sensitivity,
                    side_by_side,
                );
                if !settings.post_process.apply_to_slides {
                    if let (Some(gpu), Some(p)) = (&mut gpu_post, params) {
                        gpu.process_rgba(
                            &mut vis_buf,
                            layout.vis_w,
                            layout.vis_h,
                            settings.post_process,
                            p,
                        );
                    }
                }
                compose_split_frame(slide_slice, &vis_buf, layout, &mut full_frame_buf);
                if settings.post_process.apply_to_slides {
                    if let (Some(gpu), Some(p)) = (&mut gpu_post, params) {
                        gpu.process_rgba(
                            &mut full_frame_buf,
                            width,
                            height,
                            settings.post_process,
                            p,
                        );
                    }
                }
                full_frame_buf.clone()
            } else if settings.post_process.apply_to_slides {
                if let (Some(gpu), Some(p)) = (&mut gpu_post, params) {
                    if !blended {
                        blend_buf.copy_from_slice(&slide_buffers[sample.current_idx]);
                    }
                    gpu.process_rgba(&mut blend_buf, width, height, settings.post_process, p);
                    blend_buf.clone()
                } else {
                    slide_slice.to_vec()
                }
            } else {
                slide_slice.to_vec()
            };

            if frame_tx.send(frame_vec).is_err() {
                break;
            }
        }
    }

    drop(frame_tx);
    writer_handle
        .join()
        .map_err(|_| "Encoder writer thread panicked".to_string())??;

    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for ffmpeg: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg exited with {}: {}", output.status, stderr));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_preset_dimensions_for_all_aspects_and_anchors() {
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R16x9, ResolutionAnchor::ShortEdge),
            (1920, 1080)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R9x16, ResolutionAnchor::ShortEdge),
            (1080, 1920)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R1x1, ResolutionAnchor::ShortEdge),
            (1080, 1080)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R1x1, ResolutionAnchor::LongEdge),
            (1920, 1920)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R4x3, ResolutionAnchor::ShortEdge),
            (1440, 1080)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R4x3, ResolutionAnchor::LongEdge),
            (1920, 1440)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R3x4, ResolutionAnchor::ShortEdge),
            (1080, 1440)
        );
        assert_eq!(
            ResolutionPreset::FullHd1080
                .dimensions_for(AspectRatio::R3x4, ResolutionAnchor::LongEdge),
            (1440, 1920)
        );
        for aspect in AspectRatio::ALL {
            for res in [
                ResolutionPreset::Hd720,
                ResolutionPreset::FullHd1080,
                ResolutionPreset::Uhd4K,
            ] {
                for anchor in ResolutionAnchor::ALL {
                    let (w, h) = res.dimensions_for(aspect, anchor);
                    assert_eq!(w % 2, 0);
                    assert_eq!(h % 2, 0);
                }
            }
        }
    }

    #[test]
    fn compose_split_frame_side_by_side_interleaves_rows() {
        let layout = FrameLayout::compute(4, 2, AspectRatio::R16x9, true);
        assert_eq!(layout.split, Some(SplitOrientation::SideBySide));
        let slide = vec![1u8; 2 * 2 * 4];
        let vis = vec![2u8; 2 * 2 * 4];
        let mut out = vec![0u8; 4 * 2 * 4];
        compose_split_frame(&slide, &vis, layout, &mut out);
        // Row 0: 8 bytes of 1s, 8 bytes of 2s
        assert!(out[0..8].iter().all(|&b| b == 1));
        assert!(out[8..16].iter().all(|&b| b == 2));
        // Row 1: 8 bytes of 1s, 8 bytes of 2s
        assert!(out[16..24].iter().all(|&b| b == 1));
        assert!(out[24..32].iter().all(|&b| b == 2));
    }
}
