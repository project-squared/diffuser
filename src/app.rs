use crate::audio::{AudioPlayer, AudioTrack};
use crate::deck::Deck;
use crate::export::{
    compose_split_frame, start_export, AspectRatio, CompressionPreset, ExportHandle, ExportSettings, ExportState,
    FrameLayout, ResolutionAnchor, ResolutionPreset, SplitOrientation,
};
use crate::post_process::{
    frame_params_from_audio, GpuPostProcessor, PostProcessConfig, PostProcessEffect,
};
use crate::renderer::{blend_frames, RenderEngine};
use crate::timing::{
    auto_duration, build_timeline, sample_timeline_at, total_duration, SpeedPreset, TimingConfig,
};
use crate::visualizer::{render_visualizer, VisualizerKind};
use eframe::egui::{self, Color32, ColorImage, Key, Pos2, Rect, Sense, TextureHandle, Vec2};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

const SAMPLE_DECK: &str = r##"---
background: "#1e1e2e"
align: center
valign: center
---

# Welcome to Diffuser

Turn **Represent** Markdown decks into timed MP4 videos.

---

## Automatic Slide Timing

- **Slow** (100 WPM) — relaxed pace
- **Medium** (150 WPM) — balanced narration
- **Fast** (220 WPM) — brisk overview

---

## Code-Aware Duration

```rust
fn main() {
    println!("Hello from Diffuser!");
}
```

Code blocks automatically add reading time.
"##;

pub struct DiffuserApp {
    deck: Deck,
    deck_path: Option<PathBuf>,
    timing: TimingConfig,
    overrides: Vec<Option<f32>>,

    resolution: ResolutionPreset,
    aspect_ratio: AspectRatio,
    resolution_anchor: ResolutionAnchor,
    compression: CompressionPreset,
    hw_accel: bool,
    crossfade: bool,
    transition_secs: f32,
    visualizer: VisualizerKind,
    show_visualizer_header: bool,
    visualizer_sensitivity: f32,
    post_process: PostProcessConfig,

    audio_track: Option<AudioTrack>,
    audio_volume: f32,
    audio_player: AudioPlayer,
    audio_error: Option<String>,

    playhead_secs: f32,
    playing: bool,
    last_frame_time: Option<f64>,

    render_engine: RenderEngine,
    gpu_post_processor: Option<GpuPostProcessor>,
    gpu_error: Option<String>,
    cached_slides: Vec<Vec<u8>>,
    preview_texture: Option<TextureHandle>,
    #[allow(clippy::type_complexity)]
    last_preview_key: Option<(
        usize,
        Option<usize>,
        u8,
        u32,
        AspectRatio,
        VisualizerKind,
        PostProcessEffect,
        u32,
        bool,
    )>,

    export_handle: Option<ExportHandle>,
    export_status: Option<ExportState>,
}

impl DiffuserApp {
    pub fn new(initial_path: Option<PathBuf>) -> Self {
        let mut app = Self {
            deck: Deck::parse(SAMPLE_DECK),
            deck_path: None,
            timing: TimingConfig::default(),
            overrides: Vec::new(),
            resolution: ResolutionPreset::FullHd1080,
            aspect_ratio: AspectRatio::R16x9,
            resolution_anchor: ResolutionAnchor::ShortEdge,
            compression: CompressionPreset::Balanced,
            hw_accel: cfg!(target_os = "macos"),
            crossfade: true,
            transition_secs: 0.4,
            visualizer: VisualizerKind::None,
            show_visualizer_header: true,
            visualizer_sensitivity: 1.5,
            post_process: PostProcessConfig::default(),
            audio_track: None,
            audio_volume: 0.8,
            audio_player: AudioPlayer::new(),
            audio_error: None,
            playhead_secs: 0.0,
            playing: false,
            last_frame_time: None,
            render_engine: RenderEngine::new(),
            gpu_post_processor: None,
            gpu_error: None,
            cached_slides: Vec::new(),
            preview_texture: None,
            last_preview_key: None,
            export_handle: None,
            export_status: None,
        };

        if let Some(path) = initial_path {
            app.load_deck_from_path(path);
        } else {
            app.rebuild_preview_cache();
        }
        app
    }

    fn preview_dimensions(&self) -> (u32, u32) {
        self.aspect_ratio.preview_dimensions()
    }

    fn set_playing(&mut self, play: bool, total_secs: f32) {
        self.playing = play;
        if self.playing {
            if self.playhead_secs >= total_secs {
                self.playhead_secs = 0.0;
            }
            if let Some(track) = &self.audio_track {
                self.audio_player
                    .play_from(track, self.playhead_secs, self.audio_volume);
            }
        } else {
            self.audio_player.stop();
        }
    }

    fn load_audio_from_path(&mut self, path: PathBuf) {
        match AudioTrack::load(path) {
            Ok(track) => {
                self.audio_error = None;
                self.audio_player.stop();
                if self.playing {
                    self.audio_player
                        .play_from(&track, self.playhead_secs, self.audio_volume);
                }
                self.audio_track = Some(track);
                self.last_preview_key = None;
            }
            Err(err) => {
                self.audio_error = Some(err);
            }
        }
    }

    fn load_deck_from_path(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path) {
            Ok(contents) => {
                self.deck = Deck::parse(&contents);
                self.deck_path = Some(path);
                self.overrides = vec![None; self.deck.slides.len()];
                self.playhead_secs = 0.0;
                self.playing = false;
                self.audio_player.stop();
                self.rebuild_preview_cache();
            }
            Err(err) => {
                self.export_status = Some(ExportState::Error(format!("Failed to read file: {err}")));
            }
        }
    }

    fn rebuild_preview_cache(&mut self) {
        self.overrides.resize(self.deck.slides.len(), None);
        let (pw, ph) = self.preview_dimensions();
        let layout = FrameLayout::compute(pw, ph, self.aspect_ratio, self.visualizer.is_active());
        self.cached_slides = self
            .deck
            .slides
            .iter()
            .map(|s| {
                self.render_engine
                    .render_slide(s, &self.deck.metadata, layout.slide_w, layout.slide_h)
            })
            .collect();
        self.last_preview_key = None;
    }

    fn update_preview_texture(
        &mut self,
        ctx: &egui::Context,
        windows: &[crate::timing::SlideWindow],
        total_secs: f32,
    ) {
        let trans = if self.crossfade {
            self.transition_secs
        } else {
            0.0
        };
        let Some(sample) = sample_timeline_at(windows, self.playhead_secs, trans) else {
            return;
        };
        let alpha_q = (sample.blend_alpha * 255.0).round() as u8;
        let vis_active = self.visualizer.is_active();
        let shader_active = self.post_process.effect != PostProcessEffect::None
            && self.post_process.intensity > 0.001
            && (vis_active || self.post_process.apply_to_slides);
        let time_q = if vis_active || shader_active {
            (self.playhead_secs * 30.0).round() as u32
        } else {
            0
        };
        let intensity_q = (self.post_process.intensity * 100.0).round() as u32;
        let key = (
            sample.current_idx,
            sample.next_idx,
            alpha_q,
            time_q,
            self.aspect_ratio,
            self.visualizer,
            self.post_process.effect,
            intensity_q,
            self.post_process.apply_to_slides,
        );
        if self.last_preview_key == Some(key) && self.preview_texture.is_some() {
            return;
        }
        self.last_preview_key = Some(key);

        let (pw, ph) = self.preview_dimensions();
        let layout = FrameLayout::compute(pw, ph, self.aspect_ratio, vis_active);

        let slide_pixels = if let Some(next) = sample.next_idx {
            if sample.blend_alpha > 0.001 {
                let mut out = vec![0u8; (layout.slide_w * layout.slide_h * 4) as usize];
                blend_frames(
                    &self.cached_slides[sample.current_idx],
                    &self.cached_slides[next],
                    sample.blend_alpha,
                    &mut out,
                );
                out
            } else {
                self.cached_slides[sample.current_idx].clone()
            }
        } else {
            self.cached_slides[sample.current_idx].clone()
        };

        let mut pixels = if vis_active {
            let side_by_side = layout.split == Some(SplitOrientation::SideBySide);
            let mut vis = render_visualizer(
                &mut self.render_engine,
                self.visualizer,
                &self.deck.metadata,
                self.audio_track.as_ref(),
                self.playhead_secs,
                total_secs,
                layout.vis_w,
                layout.vis_h,
                self.show_visualizer_header,
                self.visualizer_sensitivity,
                side_by_side,
            );
            if shader_active && !self.post_process.apply_to_slides {
                self.apply_post_process(&mut vis, layout.vis_w, layout.vis_h, total_secs);
            }
            let mut full = vec![0u8; (pw * ph * 4) as usize];
            compose_split_frame(&slide_pixels, &vis, layout, &mut full);
            full
        } else {
            slide_pixels
        };

        if shader_active && self.post_process.apply_to_slides {
            self.apply_post_process(&mut pixels, pw, ph, total_secs);
        }

        let image = ColorImage::from_rgba_unmultiplied([pw as usize, ph as usize], &pixels);
        match &mut self.preview_texture {
            Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.preview_texture = Some(ctx.load_texture(
                    "slide_preview",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }

    fn apply_post_process(
        &mut self,
        rgba: &mut [u8],
        width: u32,
        height: u32,
        total_secs: f32,
    ) {
        if self.gpu_post_processor.is_none() && self.gpu_error.is_none() {
            match GpuPostProcessor::new() {
                Ok(gpu) => self.gpu_post_processor = Some(gpu),
                Err(err) => self.gpu_error = Some(err),
            }
        }
        if let Some(gpu) = &mut self.gpu_post_processor {
            let params = frame_params_from_audio(
                self.audio_track.as_ref(),
                self.playhead_secs,
                total_secs,
                self.visualizer_sensitivity,
            );
            gpu.process_rgba(rgba, width, height, self.post_process, params);
        }
    }

    fn poll_export(&mut self) {
        let mut finished = false;
        if let Some(handle) = &self.export_handle {
            while let Ok(state) = handle.rx.try_recv() {
                match &state {
                    ExportState::Done(_) | ExportState::Cancelled | ExportState::Error(_) => {
                        finished = true;
                    }
                    _ => {}
                }
                self.export_status = Some(state);
            }
        }
        if finished {
            self.export_handle = None;
        }
    }
}

impl eframe::App for DiffuserApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_export();

        let windows = build_timeline(&self.deck.slides, &self.timing, &self.overrides);
        let total_secs = total_duration(&windows);

        // Handle Space to play/pause
        if ctx.input(|i| i.key_pressed(Key::Space)) && !ctx.egui_wants_keyboard_input() {
            self.set_playing(!self.playing, total_secs);
        }

        // Advance playback
        let now = ctx.input(|i| i.time);
        if self.playing {
            if let Some(prev) = self.last_frame_time {
                let dt = (now - prev) as f32;
                self.playhead_secs += dt;
                if self.playhead_secs >= total_secs {
                    self.playhead_secs = total_secs;
                    self.set_playing(false, total_secs);
                }
            }
            ctx.request_repaint();
        }
        self.last_frame_time = Some(now);

        self.update_preview_texture(&ctx, &windows, total_secs);

        // Top toolbar
        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open .md").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Markdown", &["md", "markdown"])
                        .pick_file()
                    {
                        self.load_deck_from_path(path);
                    }
                }

                let name = self
                    .deck_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("Sample Deck");
                ui.label(format!("{name} ({} slides)", self.deck.slides.len()));

                ui.separator();
                ui.label("Speed:");
                for preset in [SpeedPreset::Slow, SpeedPreset::Medium, SpeedPreset::Fast] {
                    let selected = self.timing.preset == preset;
                    if ui.selectable_label(selected, preset.label()).clicked() {
                        self.timing = TimingConfig::from_preset(preset);
                    }
                }

                let mut wpm = self.timing.wpm;
                if ui
                    .add(egui::Slider::new(&mut wpm, 60.0..=320.0).text("WPM"))
                    .changed()
                {
                    self.timing.wpm = wpm;
                    self.timing.preset = SpeedPreset::Custom;
                }

                let mut buf = self.timing.base_buffer_secs;
                if ui
                    .add(egui::Slider::new(&mut buf, 0.0..=5.0).text("Buffer s"))
                    .changed()
                {
                    self.timing.base_buffer_secs = buf;
                    self.timing.preset = SpeedPreset::Custom;
                }

                ui.separator();
                if ui.button("Audio...").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Audio", &["mp3", "wav", "flac", "ogg", "m4a", "aac"])
                        .pick_file()
                    {
                        self.load_audio_from_path(path);
                    }
                }
                if let Some(track) = &self.audio_track {
                    ui.label(format!("{} ({:.1}s)", track.name, track.duration_secs));
                    if ui
                        .add(egui::Slider::new(&mut self.audio_volume, 0.0..=1.0).text("Vol"))
                        .changed()
                    {
                        self.audio_player.set_volume(self.audio_volume);
                    }
                    if ui.small_button("×").on_hover_text("Remove background track").clicked() {
                        self.audio_track = None;
                        self.audio_player.stop();
                        self.last_preview_key = None;
                    }
                } else {
                    ui.weak("No audio");
                }
            });

            ui.horizontal_wrapped(|ui| {
                ui.label("Visualizer:");
                let prev_vis = self.visualizer;
                egui::ComboBox::from_id_salt("vis_combo")
                    .selected_text(self.visualizer.label())
                    .show_ui(ui, |ui| {
                        for vis in VisualizerKind::ALL {
                            ui.selectable_value(&mut self.visualizer, vis, vis.label());
                        }
                    });
                if self.visualizer != prev_vis {
                    if self.visualizer.is_active() != prev_vis.is_active() {
                        self.rebuild_preview_cache();
                    } else {
                        self.last_preview_key = None;
                    }
                }
                if self.visualizer.is_active()
                    && ui
                        .checkbox(&mut self.show_visualizer_header, "Header")
                        .changed()
                {
                    self.last_preview_key = None;
                }
                if self.visualizer.is_active()
                    && ui
                        .add(
                            egui::Slider::new(&mut self.visualizer_sensitivity, 0.0..=5.0)
                                .text("Sensitivity")
                                .suffix("x"),
                        )
                        .changed()
                {
                    self.last_preview_key = None;
                }

                ui.separator();
                ui.label("Shader:");
                let prev_effect = self.post_process.effect;
                egui::ComboBox::from_id_salt("shader_combo")
                    .selected_text(self.post_process.effect.label())
                    .show_ui(ui, |ui| {
                        for effect in PostProcessEffect::ALL {
                            ui.selectable_value(
                                &mut self.post_process.effect,
                                effect,
                                effect.label(),
                            );
                        }
                    });
                if self.post_process.effect != prev_effect {
                    self.last_preview_key = None;
                }
                if self.post_process.effect != PostProcessEffect::None {
                    if ui
                        .add(
                            egui::Slider::new(&mut self.post_process.intensity, 0.0..=1.0)
                                .text("Intensity"),
                        )
                        .changed()
                    {
                        self.last_preview_key = None;
                    }
                    if ui
                        .checkbox(&mut self.post_process.apply_to_slides, "Apply to Slides")
                        .changed()
                    {
                        self.last_preview_key = None;
                    }
                }

                ui.separator();
                ui.label("Aspect:");
                let prev_aspect = self.aspect_ratio;
                egui::ComboBox::from_id_salt("aspect_combo")
                    .selected_text(self.aspect_ratio.label())
                    .show_ui(ui, |ui| {
                        for aspect in AspectRatio::ALL {
                            ui.selectable_value(&mut self.aspect_ratio, aspect, aspect.label());
                        }
                    });
                if self.aspect_ratio != prev_aspect {
                    self.rebuild_preview_cache();
                }

                egui::ComboBox::from_id_salt("res_combo")
                    .selected_text(
                        self.resolution
                            .label_for(self.aspect_ratio, self.resolution_anchor),
                    )
                    .show_ui(ui, |ui| {
                        for res in [
                            ResolutionPreset::Hd720,
                            ResolutionPreset::FullHd1080,
                            ResolutionPreset::Uhd4K,
                        ] {
                            ui.selectable_value(
                                &mut self.resolution,
                                res,
                                res.label_for(self.aspect_ratio, self.resolution_anchor),
                            );
                        }
                    });

                ui.checkbox(&mut self.crossfade, "Crossfade");

                ui.separator();
                if let Some(handle) = &self.export_handle {
                    if ui.button("Cancel Export").clicked() {
                        handle.cancel.store(true, Ordering::Relaxed);
                    }
                    if let Some(ExportState::Encoding {
                        frames_done,
                        total_frames,
                    }) = &self.export_status
                    {
                        let frac = *frames_done as f32 / (*total_frames).max(1) as f32;
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(140.0)
                                .text(format!("{frames_done}/{total_frames}")),
                        );
                    } else {
                        ui.spinner();
                    }
                    ctx.request_repaint();
                } else {
                    egui::ComboBox::from_id_salt("compression_preset")
                        .selected_text(self.compression.label())
                        .width(105.0)
                        .show_ui(ui, |ui| {
                            for preset in CompressionPreset::ALL {
                                ui.selectable_value(&mut self.compression, preset, preset.label());
                            }
                        });
                    if cfg!(target_os = "macos") {
                        ui.checkbox(&mut self.hw_accel, "HW Accel")
                            .on_hover_text("Use macOS VideoToolbox hardware H.264 encoder when available");
                    }
                    if ui.button("Export MP4").clicked() {
                    if let Some(out_path) = rfd::FileDialog::new()
                        .add_filter("MP4 Video", &["mp4"])
                        .set_file_name("presentation.mp4")
                        .save_file()
                    {
                        let settings = ExportSettings {
                            resolution: self.resolution,
                            aspect_ratio: self.aspect_ratio,
                            resolution_anchor: self.resolution_anchor,
                            compression: self.compression,
                            hw_accel: self.hw_accel,
                            fps: 30,
                            transition_secs: if self.crossfade {
                                self.transition_secs
                            } else {
                                0.0
                            },
                            output_path: out_path,
                            visualizer: self.visualizer,
                            show_visualizer_header: self.show_visualizer_header,
                            visualizer_sensitivity: self.visualizer_sensitivity,
                            post_process: self.post_process,
                            audio_track: self.audio_track.clone(),
                            audio_volume: self.audio_volume,
                        };
                        self.export_handle =
                            Some(start_export(self.deck.clone(), windows.clone(), settings));
                        self.export_status = Some(ExportState::RenderingSlides);
                    }
                    }
                }
            });

            if let Some(err) = &self.audio_error {
                ui.colored_label(Color32::LIGHT_RED, format!("Audio error: {err}"));
            }
            if let Some(err) = &self.gpu_error {
                ui.colored_label(Color32::LIGHT_RED, format!("Shader error: {err}"));
            }

            if let Some(status) = &self.export_status {
                match status {
                    ExportState::Done(p) => {
                        ui.colored_label(
                            Color32::LIGHT_GREEN,
                            format!("Exported video to {}", p.display()),
                        );
                    }
                    ExportState::Error(e) => {
                        ui.colored_label(Color32::LIGHT_RED, format!("Export error: {e}"));
                    }
                    ExportState::Cancelled => {
                        ui.colored_label(Color32::YELLOW, "Export cancelled.");
                    }
                    _ => {}
                }
            }
        });

        // Left slide list & per-slide duration overrides
        egui::Panel::left("slides_panel")
            .default_size(260.0)
            .show(ui, |ui| {
                ui.heading("Slides");
                ui.separator();
                let active_idx = sample_timeline_at(&windows, self.playhead_secs, 0.0)
                    .map(|s| s.current_idx)
                    .unwrap_or(0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (i, slide) in self.deck.slides.iter().enumerate() {
                        let is_active = i == active_idx;
                        let auto_d = auto_duration(slide, &self.timing);
                        let ov = self.overrides.get(i).copied().flatten();
                        let eff_d = windows.get(i).map(|w| w.duration_secs).unwrap_or(auto_d);

                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        is_active,
                                        format!("{}. {}", i + 1, slide.title_snippet()),
                                    )
                                    .clicked()
                                {
                                    if let Some(w) = windows.get(i) {
                                        self.playhead_secs = w.start_secs;
                                        if self.playing {
                                            if let Some(track) = &self.audio_track {
                                                self.audio_player.play_from(
                                                    track,
                                                    self.playhead_secs,
                                                    self.audio_volume,
                                                );
                                            }
                                        }
                                    }
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.small(format!(
                                    "{}w, {} code",
                                    slide.word_count, slide.code_line_count
                                ));
                                let mut dur = eff_d;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut dur)
                                            .speed(0.1)
                                            .range(0.5..=120.0)
                                            .suffix("s"),
                                    )
                                    .changed()
                                    && i < self.overrides.len()
                                {
                                    self.overrides[i] = Some(dur);
                                }
                                if ov.is_some() && ui.small_button("Auto").clicked() {
                                    self.overrides[i] = None;
                                }
                            });
                        });
                    }
                });
            });

        // Bottom timeline scrubber
        egui::Panel::bottom("timeline_panel")
            .default_size(72.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let play_label = if self.playing { "Pause" } else { "Play" };
                    if ui.button(play_label).clicked() {
                        self.set_playing(!self.playing, total_secs);
                    }
                    ui.label(format!(
                        "{:.1}s / {:.1}s",
                        self.playhead_secs, total_secs
                    ));
                });

                let desired = Vec2::new(ui.available_width(), 28.0);
                let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 4.0, Color32::from_gray(32));

                if total_secs > 0.0 {
                    for (i, w) in windows.iter().enumerate() {
                        let x0 = rect.left() + (w.start_secs / total_secs) * rect.width();
                        let x1 = rect.left() + (w.end_secs() / total_secs) * rect.width();
                        let seg_rect = Rect::from_min_max(
                            Pos2::new(x0 + 1.0, rect.top() + 2.0),
                            Pos2::new((x1 - 1.0).max(x0 + 2.0), rect.bottom() - 2.0),
                        );
                        let color = if i % 2 == 0 {
                            Color32::from_rgb(69, 71, 90)
                        } else {
                            Color32::from_rgb(88, 91, 112)
                        };
                        painter.rect_filled(seg_rect, 3.0, color);
                    }

                    let play_x = rect.left()
                        + (self.playhead_secs / total_secs).clamp(0.0, 1.0) * rect.width();
                    painter.line_segment(
                        [Pos2::new(play_x, rect.top()), Pos2::new(play_x, rect.bottom())],
                        egui::Stroke::new(2.0, Color32::from_rgb(137, 180, 250)),
                    );

                    if response.clicked() || response.dragged() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let frac = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                            self.playhead_secs = frac * total_secs;
                            self.set_playing(false, total_secs);
                        }
                    }
                }
            });

        // Center live WYSIWYG slide preview
        let (pw, ph) = self.preview_dimensions();
        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let aspect = pw as f32 / ph as f32;
            let (w, h) = if avail.x / avail.y.max(1.0) > aspect {
                (avail.y * aspect, avail.y)
            } else {
                (avail.x, avail.x / aspect)
            };

            ui.centered_and_justified(|ui| {
                if let Some(tex) = &self.preview_texture {
                    ui.image((tex.id(), Vec2::new(w.max(1.0), h.max(1.0))));
                }
            });
        });
    }
}
