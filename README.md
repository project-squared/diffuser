# Diffuser

![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange?logo=rust)
![Edition](https://img.shields.io/badge/Edition-2024-blue)
![GUI](https://img.shields.io/badge/GUI-egui%20%2F%20eframe-0.38-informational)
![GPU](https://img.shields.io/badge/GPU-wgpu%2030-blueviolet)
![2D](https://img.shields.io/badge/2D-tiny--skia%20%2B%20cosmic--text-teal)

**Turn Markdown decks into viral, audio-reactive videos—no video editor required.**

Write your slides in plain [Represent](https://github.com/project-squared/represent)-flavored Markdown and let Diffuser handle the rest. Built in Rust, it pairs crisp subpixel typography with real-time audio-reactive visuals and GPU-accelerated WGSL shaders to transform any presentation or story into a studio-grade MP4—all from an interactive `egui` studio.

### Why Diffuser?
- **Markdown-to-MP4 in Seconds:** Skip timeline scrubbing and heavy video editors. Write a deck, preview it live, and export directly to timed MP4.
- **Built to Stand Out:** Subpixel text shaping (`cosmic-text`), vector-crisp slides (`tiny-skia`), and custom GPU post-processing (`wgpu`) make every frame pop.
- **Audio-Reactive Energy:** Syncs your slide timing with real-time audio visualizers (`rodio`) so your content feels alive and engaging.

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

## Installation on macOS

### Quick Install (One-Liner)

Download the pre-built Apple Silicon (`arm64`) binary for `v1.1.0` directly into `~/.local/bin/diffuser`:

```bash
mkdir -p ~/.local/bin && \
curl -fsSL https://github.com/project-squared/diffuser/releases/download/v1.1.0/diffuser -o ~/.local/bin/diffuser && \
chmod +x ~/.local/bin/diffuser
```

### PATH Setup

Ensure `~/.local/bin` is in your `$PATH` (for example, in `~/.zshrc`):

```bash
export PATH="$HOME/.local/bin:$PATH"
```

### macOS Gatekeeper Note

The pre-built binary is not notarized, so macOS may kill it on first run with `zsh: killed` / `SIGKILL`. Run this full sequence once after installing (macOS 15+ replaces the quarantine attribute with `com.apple.provenance`, so removing `com.apple.quarantine` alone often fails with `No such xattr`):

```bash
# Diagnose what macOS attached to the binary:
xattr -l ~/.local/bin/diffuser

# macOS 15+ (Sequoia): remove the provenance attribute
xattr -d com.apple.provenance ~/.local/bin/diffuser

# If still killed, ad-hoc re-sign (this is often the step that actually fixes it):
codesign -s - --force ~/.local/bin/diffuser

# Older macOS versions: remove the quarantine attribute instead
xattr -d com.apple.quarantine ~/.local/bin/diffuser
```

### Building from Source

Alternatively, build from source with Cargo:

```bash
cargo build --release
```

Or install straight from crates.io:

```bash
cargo install diffuser
```

---

## Quick Start

### Prerequisites

- **Rust 1.85+** (Edition 2024)
- **FFmpeg** available in your `PATH` (required for MP4 export)

### Build & Run

```bash
cargo run --release
```
