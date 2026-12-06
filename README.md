# Diffuser

![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange?logo=rust)
![Edition](https://img.shields.io/badge/Edition-2024-blue)
![GUI](https://img.shields.io/badge/GUI-egui%20%2F%20eframe-0.38-informational)
![GPU](https://img.shields.io/badge/GPU-wgpu%2030-blueviolet)
![2D](https://img.shields.io/badge/2D-tiny--skia%20%2B%20cosmic--text-teal)

**A Rust-based Markdown-to-Video presentation studio.** Diffuser parses [Represent](https://github.com/pulldown-cmark/pulldown-cmark)-flavored Markdown decks, renders slides with subpixel typography and audio-reactive visuals, applies GPU-accelerated WGSL post-processing, and exports timed MP4 videos—all from an interactive `egui` studio.

![Diffuser](docs/screenshot.png)

---

## Engineering Highlights

- **Hybrid CPU + GPU Rendering Pipeline:** Combines `tiny-skia` vector rasterization and `cosmic-text` layout/shaping on the CPU with a `wgpu` compute/fragment post-processing pass (`src/shaders/post_process.wgsl`) on the GPU.
- **Zero-Tempfile Video Export:** Streams raw RGBA frames directly into `ffmpeg` over `stdin` (`src/export.rs`), avoiding intermediate disk I/O during MP4 encoding.
- **Audio-Reactive Visuals:** Integrates `rodio` (`src/audio.rs`) with a real-time visualizer (`src/visualizer.rs`) synchronized to slide timing (`src/timing.rs`).
- **Modern Rust (Edition 2024):** Built with strict separation of concerns across parsing, timing, rendering, audio, GPU post-processing, and UI state.

---

## Architecture

```mermaid
flowchart LR
    MD["Represent Markdown"] --> Deck["deck.rs (pulldown-cmark)"]
    Deck --> Timing["timing.rs (Slide Timeline)"]
    Audio["audio.rs (rodio)"] --> Vis["visualizer.rs"]
    Timing --> Render["renderer.rs (tiny-skia + cosmic-text)"]
    Vis --> Render
    Render --> GPU["post_process.rs (wgpu / WGSL)"]
    GPU --> Studio["app.rs (egui / eframe Studio)"]
    GPU --> Export["export.rs (ffmpeg stdin pipe)"]
    Export --> MP4["Timed MP4 Video"]
```

---

## Module Breakdown

| Module | Responsibility |
| :--- | :--- |
| `src/main.rs` | Application entry point and `eframe` window initialization |
| `src/app.rs` | Interactive `egui` studio UI, playback controls, and live preview |
| `src/deck.rs` | Represent Markdown parsing via `pulldown-cmark` |
| `src/timing.rs` | Slide duration, transitions, and timeline synchronization |
| `src/renderer.rs` | 2D slide rasterization (`tiny-skia`) and text shaping (`cosmic-text`) |
| `src/audio.rs` | Audio playback and stream handling (`rodio`) |
| `src/visualizer.rs` | Audio-reactive visual overlays |
| `src/post_process.rs` | `wgpu` pipeline setup and frame post-processing |
| `src/shaders/post_process.wgsl` | Custom WGSL fragment/post-process shader |
| `src/export.rs` | Headless frame rendering piped to `ffmpeg` for MP4 output |
| `src/color.rs` | Color space and palette utilities |

---

## Quick Start

### Prerequisites

- **Rust 1.85+** (Edition 2024)
- **FFmpeg** available in your `PATH` (required for MP4 export)

### Build & Run

```bash
cargo run --release
```
