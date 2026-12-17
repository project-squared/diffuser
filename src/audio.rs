use rodio::source::Source;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
use std::f32::consts::PI;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

pub const NUM_BANDS: usize = 16;
const FFT_SIZE: usize = 1024;
const PEAK_BUCKETS: usize = 256;

#[derive(Debug, Clone)]
pub struct AudioTrack {
    pub path: PathBuf,
    pub name: String,
    pub sample_rate: u32,
    pub duration_secs: f32,
    pub mono_samples: Arc<Vec<f32>>,
    pub waveform_peaks: Arc<Vec<f32>>,
}

#[derive(Debug, Clone)]
pub struct AudioFrameFeatures {
    pub rms: f32,
    pub bands: [f32; NUM_BANDS],
    pub track_progress: f32,
    pub track_time_secs: f32,
    pub track_duration_secs: f32,
}

impl AudioTrack {
    pub fn load(path: PathBuf) -> Result<Self, String> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("audio")
            .to_string();

        let (sample_rate, mono_samples) = match decode_with_rodio(&path) {
            Ok(decoded) => decoded,
            Err(rodio_err) => decode_with_ffmpeg(&path).map_err(|ff_err| {
                format!("Failed to decode audio ({rodio_err}; ffmpeg fallback: {ff_err})")
            })?,
        };

        if mono_samples.is_empty() || sample_rate == 0 {
            return Err("Audio file contains no samples.".to_string());
        }

        let duration_secs = mono_samples.len() as f32 / sample_rate as f32;
        let waveform_peaks = compute_waveform_peaks(&mono_samples, PEAK_BUCKETS);

        Ok(Self {
            path,
            name,
            sample_rate,
            duration_secs,
            mono_samples: Arc::new(mono_samples),
            waveform_peaks: Arc::new(waveform_peaks),
        })
    }
}

fn decode_with_rodio(path: &Path) -> Result<(u32, Vec<f32>), String> {
    let file = File::open(path).map_err(|e| format!("Could not open file: {e}"))?;
    let decoder = Decoder::new(BufReader::new(file))
        .map_err(|e| format!("Unsupported or invalid audio: {e}"))?;
    let channels = decoder.channels().max(1) as usize;
    let sample_rate = decoder.sample_rate();

    let mut mono = Vec::new();
    let mut acc = 0.0f32;
    let mut ch = 0usize;

    for sample in decoder.convert_samples::<f32>() {
        acc += sample;
        ch += 1;
        if ch == channels {
            mono.push((acc / channels as f32).clamp(-1.0, 1.0));
            acc = 0.0;
            ch = 0;
        }
    }

    Ok((sample_rate, mono))
}

fn decode_with_ffmpeg(path: &Path) -> Result<(u32, Vec<f32>), String> {
    const TARGET_SR: u32 = 44100;
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-ac", "1", "-ar", "44100", "-"])
        .output()
        .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg failed: {stderr}"));
    }

    let samples: Vec<f32> = output
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).clamp(-1.0, 1.0))
        .collect();

    Ok((TARGET_SR, samples))
}

fn compute_waveform_peaks(samples: &[f32], buckets: usize) -> Vec<f32> {
    if samples.is_empty() || buckets == 0 {
        return vec![0.0; buckets];
    }
    let chunk_len = (samples.len() as f32 / buckets as f32).max(1.0);
    let mut peaks = Vec::with_capacity(buckets);
    for i in 0..buckets {
        let start = (i as f32 * chunk_len) as usize;
        let end = (((i + 1) as f32 * chunk_len) as usize).min(samples.len());
        let peak = if start < end {
            samples[start..end]
                .iter()
                .fold(0.0f32, |m, &s| m.max(s.abs()))
        } else {
            0.0
        };
        peaks.push(peak.clamp(0.0, 1.0));
    }
    peaks
}

/// Samples audio RMS and 16 log-spaced frequency bands at `t_secs`.
/// When `track` is `None`, returns a gentle time-based fallback animation driven by presentation progress.
pub fn sample_audio_features(
    track: Option<&AudioTrack>,
    t_secs: f32,
    total_secs: f32,
) -> AudioFrameFeatures {
    let safe_total = total_secs.max(0.001);
    let Some(track) = track else {
        let progress = (t_secs / safe_total).clamp(0.0, 1.0);
        let mut bands = [0.0f32; NUM_BANDS];
        for (i, b) in bands.iter_mut().enumerate() {
            let phase = t_secs * 3.2 + i as f32 * 0.45;
            *b = (0.25 + 0.2 * phase.sin().abs()).clamp(0.0, 1.0);
        }
        let rms = (0.25 + 0.15 * (t_secs * 2.5).sin().abs()).clamp(0.0, 1.0);
        return AudioFrameFeatures {
            rms,
            bands,
            track_progress: progress,
            track_time_secs: t_secs.clamp(0.0, safe_total),
            track_duration_secs: safe_total,
        };
    };

    let dur = track.duration_secs.max(0.001);
    let looped_t = if t_secs <= 0.0 { 0.0 } else { t_secs % dur };
    let track_progress = (t_secs / safe_total).clamp(0.0, 1.0);

    let center_idx = ((looped_t * track.sample_rate as f32) as usize)
        .min(track.mono_samples.len().saturating_sub(1));
    let half = FFT_SIZE / 2;

    let mut re = [0.0f32; FFT_SIZE];
    let mut im = [0.0f32; FFT_SIZE];
    let mut sum_sq = 0.0f32;

    for (i, slot) in re.iter_mut().enumerate() {
        let src_idx = (center_idx + i).saturating_sub(half);
        let sample = if src_idx < track.mono_samples.len() {
            track.mono_samples[src_idx]
        } else {
            0.0
        };
        sum_sq += sample * sample;
        let hann = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
        *slot = sample * hann;
    }

    let rms = ((sum_sq / FFT_SIZE as f32).sqrt() * 2.4).clamp(0.0, 1.0);
    fft_radix2(&mut re, &mut im);

    let nyquist_bins = FFT_SIZE / 2;
    let mut bands = [0.0f32; NUM_BANDS];
    let min_bin = 1.0f32;
    let max_bin = (nyquist_bins - 1) as f32;

    for (b_idx, band) in bands.iter_mut().enumerate() {
        let f0 = min_bin * (max_bin / min_bin).powf(b_idx as f32 / NUM_BANDS as f32);
        let f1 = min_bin * (max_bin / min_bin).powf((b_idx + 1) as f32 / NUM_BANDS as f32);
        let bin_start = (f0.floor() as usize).max(1).min(nyquist_bins - 1);
        let bin_end = (f1.ceil() as usize).max(bin_start + 1).min(nyquist_bins);

        let mut mag_sum = 0.0f32;
        for k in bin_start..bin_end {
            let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() / (FFT_SIZE as f32 * 0.25);
            mag_sum += mag;
        }
        let avg_mag = mag_sum / (bin_end - bin_start) as f32;
        // Log-compress for pleasing visual response across quiet and loud passages
        *band = (avg_mag * 6.0).ln_1p() / 2.6;
        *band = band.clamp(0.0, 1.0);
    }

    AudioFrameFeatures {
        rms,
        bands,
        track_progress,
        track_time_secs: t_secs.clamp(0.0, safe_total),
        track_duration_secs: safe_total,
    }
}

fn fft_radix2(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let angle = -2.0 * PI / len as f32;
        let wlen_re = angle.cos();
        let wlen_im = angle.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_w_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_w_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

struct LoopingPcmSource {
    samples: Arc<Vec<f32>>,
    sample_rate: u32,
    pos: usize,
}

impl Iterator for LoopingPcmSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.samples.is_empty() {
            return None;
        }
        let s = self.samples[self.pos];
        self.pos += 1;
        if self.pos >= self.samples.len() {
            self.pos = 0;
        }
        Some(s)
    }
}

impl Source for LoopingPcmSource {
    fn current_frame_len(&self) -> Option<usize> {
        Some(self.samples.len().saturating_sub(self.pos))
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub struct AudioPlayer {
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
}

impl Default for AudioPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioPlayer {
    pub fn new() -> Self {
        match OutputStream::try_default() {
            Ok((stream, handle)) => Self {
                _stream: Some(stream),
                handle: Some(handle),
                sink: None,
            },
            Err(_) => Self {
                _stream: None,
                handle: None,
                sink: None,
            },
        }
    }

    pub fn play_from(&mut self, track: &AudioTrack, t_secs: f32, volume: f32) {
        self.stop();
        let Some(handle) = &self.handle else {
            return;
        };

        let Ok(sink) = Sink::try_new(handle) else {
            return;
        };
        sink.set_volume(volume.clamp(0.0, 1.0));

        let len = track.mono_samples.len().max(1);
        let start_sample = ((t_secs.max(0.0) * track.sample_rate as f32) as usize) % len;
        let source = LoopingPcmSource {
            samples: Arc::clone(&track.mono_samples),
            sample_rate: track.sample_rate,
            pos: start_sample,
        };
        sink.append(source);
        sink.play();
        self.sink = Some(sink);
    }

    pub fn set_volume(&self, volume: f32) {
        if let Some(sink) = &self.sink {
            sink.set_volume(volume.clamp(0.0, 1.0));
        }
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_sine_wave_energy() {
        let sr = 44100u32;
        let freq = 440.0f32;
        let samples: Vec<f32> = (0..sr)
            .map(|i| (2.0 * PI * freq * i as f32 / sr as f32).sin() * 0.8)
            .collect();
        let track = AudioTrack {
            path: PathBuf::from("test.wav"),
            name: "test.wav".to_string(),
            sample_rate: sr,
            duration_secs: 1.0,
            waveform_peaks: Arc::new(compute_waveform_peaks(&samples, PEAK_BUCKETS)),
            mono_samples: Arc::new(samples),
        };

        let feat = sample_audio_features(Some(&track), 0.5, 5.0);
        assert!(feat.rms > 0.3, "expected nonzero rms, got {}", feat.rms);
        let max_band = feat.bands.iter().copied().fold(0.0f32, f32::max);
        assert!(max_band > 0.2, "expected nonzero band peak, got {max_band}");
        assert!((feat.track_progress - 0.1).abs() < 0.01);
    }

    #[test]
    fn loop_wrap_around_in_features() {
        let track = AudioTrack {
            path: PathBuf::from("loop.wav"),
            name: "loop.wav".to_string(),
            sample_rate: 1000,
            duration_secs: 2.0,
            mono_samples: Arc::new(vec![0.1; 2000]),
            waveform_peaks: Arc::new(vec![0.1; PEAK_BUCKETS]),
        };

        let feat = sample_audio_features(Some(&track), 2.5, 10.0);
        assert!((feat.track_time_secs - 2.5).abs() < 0.01);
        assert!((feat.track_duration_secs - 10.0).abs() < 0.01);
        assert!((feat.track_progress - 0.25).abs() < 0.01);
        assert!(feat.rms > 0.0);
    }
}
