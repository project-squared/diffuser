use crate::deck::Slide;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeedPreset {
    Slow,
    Medium,
    Fast,
    Custom,
}

impl SpeedPreset {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Slow => "Slow",
            Self::Medium => "Medium",
            Self::Fast => "Fast",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimingConfig {
    pub preset: SpeedPreset,
    pub wpm: f32,
    pub base_buffer_secs: f32,
    pub min_duration_secs: f32,
    pub code_line_word_weight: f32,
}

impl Default for TimingConfig {
    fn default() -> Self {
        Self::from_preset(SpeedPreset::Medium)
    }
}

impl TimingConfig {
    pub fn from_preset(preset: SpeedPreset) -> Self {
        match preset {
            SpeedPreset::Slow => Self {
                preset,
                wpm: 100.0,
                base_buffer_secs: 2.0,
                min_duration_secs: 3.0,
                code_line_word_weight: 5.0,
            },
            SpeedPreset::Medium => Self {
                preset,
                wpm: 150.0,
                base_buffer_secs: 1.5,
                min_duration_secs: 2.5,
                code_line_word_weight: 5.0,
            },
            SpeedPreset::Fast => Self {
                preset,
                wpm: 220.0,
                base_buffer_secs: 1.0,
                min_duration_secs: 2.0,
                code_line_word_weight: 5.0,
            },
            SpeedPreset::Custom => Self {
                preset,
                wpm: 150.0,
                base_buffer_secs: 1.5,
                min_duration_secs: 2.0,
                code_line_word_weight: 5.0,
            },
        }
    }
}

/// Computes the automatic duration (in seconds) for a slide based on its text & code.
pub fn auto_duration(slide: &Slide, config: &TimingConfig) -> f32 {
    let effective_words =
        slide.word_count as f32 + (slide.code_line_count as f32 * config.code_line_word_weight);
    let reading_secs = (effective_words / config.wpm.max(30.0)) * 60.0;
    (reading_secs + config.base_buffer_secs).max(config.min_duration_secs)
}

/// Returns the overridden duration if set, otherwise the automatic duration.
pub fn effective_duration(slide: &Slide, config: &TimingConfig, override_secs: Option<f32>) -> f32 {
    match override_secs {
        Some(d) => d.max(0.5),
        None => auto_duration(slide, config),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlideWindow {
    pub index: usize,
    pub start_secs: f32,
    pub duration_secs: f32,
}

impl SlideWindow {
    pub fn end_secs(&self) -> f32 {
        self.start_secs + self.duration_secs
    }
}

pub fn build_timeline(
    slides: &[Slide],
    config: &TimingConfig,
    overrides: &[Option<f32>],
) -> Vec<SlideWindow> {
    let mut windows = Vec::with_capacity(slides.len());
    let mut cursor = 0.0f32;
    for (i, slide) in slides.iter().enumerate() {
        let ov = overrides.get(i).copied().flatten();
        let dur = effective_duration(slide, config, ov);
        windows.push(SlideWindow {
            index: i,
            start_secs: cursor,
            duration_secs: dur,
        });
        cursor += dur;
    }
    windows
}

pub fn total_duration(windows: &[SlideWindow]) -> f32 {
    windows.last().map(|w| w.end_secs()).unwrap_or(0.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineSample {
    pub current_idx: usize,
    pub next_idx: Option<usize>,
    pub blend_alpha: f32,
}

/// Samples the timeline at timestamp `t` (seconds), returning the active slide
/// and optional crossfade blend factor `[0.0, 1.0]` into the next slide.
pub fn sample_timeline_at(
    windows: &[SlideWindow],
    t: f32,
    transition_secs: f32,
) -> Option<TimelineSample> {
    if windows.is_empty() {
        return None;
    }
    let total = total_duration(windows);
    let t = t.clamp(0.0, total);

    let mut active = windows.len() - 1;
    for (i, w) in windows.iter().enumerate() {
        if t < w.end_secs() || i == windows.len() - 1 {
            active = i;
            break;
        }
    }

    let w = windows[active];
    let mut next_idx = None;
    let mut blend_alpha = 0.0;

    if transition_secs > 0.0 && active + 1 < windows.len() {
        let eff_trans = transition_secs.min(w.duration_secs * 0.5);
        let trans_start = w.end_secs() - eff_trans;
        if t >= trans_start && eff_trans > 0.0 {
            next_idx = Some(active + 1);
            blend_alpha = ((t - trans_start) / eff_trans).clamp(0.0, 1.0);
        }
    }

    Some(TimelineSample {
        current_idx: active,
        next_idx,
        blend_alpha,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::Deck;

    #[test]
    fn presets_scale_duration_with_text_length() {
        let deck = Deck::parse("# Short\n\n---\n\n# Long\n\n".to_string().as_str());
        let short_slide = &deck.slides[0];
        let mut long_slide = deck.slides[1].clone();
        long_slide.word_count = 150;

        let slow = TimingConfig::from_preset(SpeedPreset::Slow);
        let med = TimingConfig::from_preset(SpeedPreset::Medium);
        let fast = TimingConfig::from_preset(SpeedPreset::Fast);

        assert!(auto_duration(&long_slide, &slow) > auto_duration(&long_slide, &med));
        assert!(auto_duration(&long_slide, &med) > auto_duration(&long_slide, &fast));
        assert_eq!(auto_duration(short_slide, &fast), fast.min_duration_secs);
    }

    #[test]
    fn override_replaces_auto_duration() {
        let deck = Deck::parse("# Slide 1");
        let cfg = TimingConfig::default();
        assert_eq!(effective_duration(&deck.slides[0], &cfg, Some(7.5)), 7.5);
    }

    #[test]
    fn timeline_sampling_handles_crossfade() {
        let deck = Deck::parse("# One\n\n---\n\n# Two");
        let cfg = TimingConfig::from_preset(SpeedPreset::Fast);
        let windows = build_timeline(&deck.slides, &cfg, &[]);
        // Slide 0 is 2.0s; with 0.4s transition, at 1.8s we should be 50% blended
        let sample = sample_timeline_at(&windows, 1.8, 0.4).unwrap();
        assert_eq!(sample.current_idx, 0);
        assert_eq!(sample.next_idx, Some(1));
        assert!((sample.blend_alpha - 0.5).abs() < 0.01);
    }
}
