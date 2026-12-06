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
use std::sync::{mpsc, Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionPreset {
    Hd720,
    FullHd1080,
    Uhd4K,
}

impl ResolutionPreset {
    pub fn dimensions_for(&self, vertical: bool) -> (u32, u32) {
        let (w, h) = match self {
            Self::Hd720 => (1280, 720),
            Self::FullHd1080 => (1920, 1080),
            Self::Uhd4K => (3840, 2160),
        };
        if vertical {
            (h, w)
        } else {
            (w, h)
        }
    }

    pub fn label_for(&self, vertical: bool) -> &'static str {
        match (self, vertical) {
            (Self::Hd720, false) => "720p (1280×720)",
            (Self::FullHd1080, false) => "1080p (1920×1080)",
            (Self::Uhd4K, false) => "4K (3840×2160)",
            (Self::Hd720, true) => "720p Vertical (720×1280)",
            (Self::FullHd1080, true) => "1080p Vertical (1080×1920)",
            (Self::Uhd4K, true) => "4K Vertical (2160×3840)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportSettings {
    pub resolution: ResolutionPreset,
    pub fps: u32,
    pub transition_secs: f32,
    pub output_path: PathBuf,
    pub visualizer: VisualizerKind,
    pub show_visualizer_header: bool,
    pub visualizer_sensitivity: f32,
    pub post_process: PostProcessConfig,
    pub audio_track: Option<AudioTrack>,
    pub audio_volume: f32,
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
    let vertical = settings.visualizer.is_vertical();
    let (width, height) = settings.resolution.dimensions_for(vertical);
    let slide_h = if vertical { height / 2 } else { height };
    let vis_h = height - slide_h;
    let mut engine = RenderEngine::new();

    let mut slide_buffers = Vec::with_capacity(deck.slides.len());
    for slide in &deck.slides {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        slide_buffers.push(engine.render_slide(slide, &deck.metadata, width, slide_h));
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

    cmd.args([
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-preset",
        "medium",
        "-crf",
        "18",
        "-movflags",
        "+faststart",
    ]);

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

    let slide_bytes = (width * slide_h * 4) as usize;
    let mut blend_buf = vec![0u8; slide_bytes];
    let mut full_frame_buf = if vertical {
        vec![0u8; (width * height * 4) as usize]
    } else {
        Vec::new()
    };

    let shader_active = settings.post_process.effect != PostProcessEffect::None
        && settings.post_process.intensity > 0.001
        && (vertical || settings.post_process.apply_to_slides);
    let mut gpu_post = if shader_active {
        Some(GpuPostProcessor::new()?)
    } else {
        None
    };

    for frame_idx in 0..total_frames {
        if cancel.load(Ordering::Relaxed) {
            drop(stdin);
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

            let frame_slice: &[u8] = if vertical {
                full_frame_buf[..slide_bytes].copy_from_slice(slide_slice);
                let mut vis_buf = render_visualizer(
                    &mut engine,
                    settings.visualizer,
                    &deck.metadata,
                    settings.audio_track.as_ref(),
                    t,
                    total_secs,
                    width,
                    vis_h,
                    settings.show_visualizer_header,
                    settings.visualizer_sensitivity,
                );
                if !settings.post_process.apply_to_slides {
                    if let (Some(gpu), Some(p)) = (&mut gpu_post, params) {
                        gpu.process_rgba(&mut vis_buf, width, vis_h, settings.post_process, p);
                    }
                }
                full_frame_buf[slide_bytes..].copy_from_slice(&vis_buf);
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
                &full_frame_buf
            } else if settings.post_process.apply_to_slides {
                if let (Some(gpu), Some(p)) = (&mut gpu_post, params) {
                    if !blended {
                        blend_buf.copy_from_slice(&slide_buffers[sample.current_idx]);
                    }
                    gpu.process_rgba(&mut blend_buf, width, height, settings.post_process, p);
                    &blend_buf
                } else {
                    slide_slice
                }
            } else {
                slide_slice
            };

            stdin
                .write_all(frame_slice)
                .map_err(|e| format!("Failed writing frame to ffmpeg: {e}"))?;
        }

        if frame_idx % 5 == 0 || frame_idx + 1 == total_frames {
            let _ = tx.send(ExportState::Encoding {
                frames_done: frame_idx + 1,
                total_frames,
            });
        }
    }

    drop(stdin);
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
    fn resolution_preset_dimensions_switch_for_vertical() {
        assert_eq!(ResolutionPreset::FullHd1080.dimensions_for(false), (1920, 1080));
        assert_eq!(ResolutionPreset::FullHd1080.dimensions_for(true), (1080, 1920));
        assert_eq!(ResolutionPreset::Hd720.dimensions_for(true), (720, 1280));
        assert_eq!(ResolutionPreset::Uhd4K.dimensions_for(true), (2160, 3840));
    }
}
