use crate::deck::Deck;
use crate::renderer::{blend_frames, RenderEngine};
use crate::timing::{sample_timeline_at, total_duration, SlideWindow};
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
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Hd720 => (1280, 720),
            Self::FullHd1080 => (1920, 1080),
            Self::Uhd4K => (3840, 2160),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Hd720 => "720p (1280×720)",
            Self::FullHd1080 => "1080p (1920×1080)",
            Self::Uhd4K => "4K (3840×2160)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExportSettings {
    pub resolution: ResolutionPreset,
    pub fps: u32,
    pub transition_secs: f32,
    pub output_path: PathBuf,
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
    let (width, height) = settings.resolution.dimensions();
    let mut engine = RenderEngine::new();

    let mut slide_buffers = Vec::with_capacity(deck.slides.len());
    for slide in &deck.slides {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        slide_buffers.push(engine.render_slide(slide, &deck.metadata, width, height));
    }

    let total_secs = total_duration(windows);
    let total_frames = ((total_secs * settings.fps as f32).ceil() as usize).max(1);
    let size_arg = format!("{width}x{height}");
    let fps_arg = settings.fps.to_string();

    let mut child = Command::new("ffmpeg")
        .args([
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
        ])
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

    let mut blend_buf = vec![0u8; (width * height * 4) as usize];

    for frame_idx in 0..total_frames {
        if cancel.load(Ordering::Relaxed) {
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }

        let t = frame_idx as f32 / settings.fps as f32;
        if let Some(sample) = sample_timeline_at(windows, t, settings.transition_secs) {
            let frame_slice: &[u8] = if let Some(next) = sample.next_idx {
                if sample.blend_alpha > 0.001 {
                    blend_frames(
                        &slide_buffers[sample.current_idx],
                        &slide_buffers[next],
                        sample.blend_alpha,
                        &mut blend_buf,
                    );
                    &blend_buf
                } else {
                    &slide_buffers[sample.current_idx]
                }
            } else {
                &slide_buffers[sample.current_idx]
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
