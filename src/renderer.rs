use crate::color::{
    accent_color, code_surface_color, contrasting_text_color, muted_text_color, RgbaColor,
};
use crate::deck::{DeckMetadata, HorizontalAlign, Slide, SlideBlock, Span, VerticalAlign};
use cosmic_text::{
    Align, Attrs, Buffer, Color as CosmicColor, Family, FontSystem, Metrics, Shaping, Style,
    SwashCache, Weight,
};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, Rect, Transform};

pub struct RenderEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
}

impl Default for RenderEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderEngine {
    pub fn new() -> Self {
        Self {
            font_system: FontSystem::new(),
            swash_cache: SwashCache::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_text_line(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        max_w: f32,
        font_size: f32,
        color: RgbaColor,
        align: Option<Align>,
    ) {
        let line_height = font_size * 1.25;
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(font_size, line_height));
        buffer.set_size(&mut self.font_system, Some(max_w), None);
        let attrs = Attrs::new()
            .family(Family::SansSerif)
            .color(CosmicColor::rgba(color.r, color.g, color.b, color.a));
        buffer.set_text(&mut self.font_system, text, attrs, Shaping::Advanced);
        for line in buffer.lines.iter_mut() {
            line.set_align(align);
        }
        buffer.shape_until_scroll(&mut self.font_system, false);
        draw_buffer_to_pixmap(
            &mut self.font_system,
            &mut self.swash_cache,
            &buffer,
            pixmap,
            x,
            y,
            color,
        );
    }

    /// Renders a slide to an RGBA8 byte buffer of size `width * height * 4`.
    pub fn render_slide(
        &mut self,
        slide: &Slide,
        meta: &DeckMetadata,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        let mut pixmap = Pixmap::new(width, height).expect("valid pixmap dimensions");
        let bg = meta.background_color();
        pixmap.fill(Color::from_rgba8(bg.r, bg.g, bg.b, 255));

        let scale = width.min(height) as f32 / 1080.0;
        let pad_x = (120.0 * scale).round();
        let pad_y = (80.0 * scale).round();
        let content_width = (width as f32 - pad_x * 2.0).max(100.0);

        let fg = contrasting_text_color(bg);
        let muted = muted_text_color(bg);
        let accent = accent_color(bg);
        let code_bg = code_surface_color(bg);

        let cosmic_align = match meta.align {
            HorizontalAlign::Left => Some(Align::Left),
            HorizontalAlign::Center => Some(Align::Center),
            HorizontalAlign::Right => Some(Align::Right),
        };

        // First pass: lay out each block into a cosmic-text Buffer and measure total height.
        struct LaidOutBlock {
            buffer: Buffer,
            height: f32,
            spacing_after: f32,
            is_blockquote: bool,
            is_code_block: bool,
            indent: f32,
        }

        let mut laid_out = Vec::with_capacity(slide.blocks.len());
        let mut total_height = 0.0f32;

        for block in &slide.blocks {
            match block {
                SlideBlock::Heading { level, spans } => {
                    let font_size = match level {
                        1 => 76.0 * scale,
                        2 => 56.0 * scale,
                        3 => 44.0 * scale,
                        _ => 36.0 * scale,
                    };
                    let line_height = font_size * 1.25;
                    let mut buf = self.build_rich_buffer(
                        spans,
                        content_width,
                        font_size,
                        line_height,
                        fg,
                        accent,
                        true,
                        cosmic_align,
                    );
                    let h = measure_buffer_height(&mut buf, line_height);
                    let spacing = 28.0 * scale;
                    total_height += h + spacing;
                    laid_out.push(LaidOutBlock {
                        buffer: buf,
                        height: h,
                        spacing_after: spacing,
                        is_blockquote: false,
                        is_code_block: false,
                        indent: 0.0,
                    });
                }
                SlideBlock::Paragraph { spans } => {
                    let font_size = 34.0 * scale;
                    let line_height = font_size * 1.4;
                    let mut buf = self.build_rich_buffer(
                        spans,
                        content_width,
                        font_size,
                        line_height,
                        fg,
                        accent,
                        false,
                        cosmic_align,
                    );
                    let h = measure_buffer_height(&mut buf, line_height);
                    let spacing = 22.0 * scale;
                    total_height += h + spacing;
                    laid_out.push(LaidOutBlock {
                        buffer: buf,
                        height: h,
                        spacing_after: spacing,
                        is_blockquote: false,
                        is_code_block: false,
                        indent: 0.0,
                    });
                }
                SlideBlock::ListItem {
                    ordered_index,
                    depth,
                    spans,
                } => {
                    let font_size = 32.0 * scale;
                    let line_height = font_size * 1.4;
                    let indent = (*depth as f32 + 1.0) * 36.0 * scale;
                    let prefix = match ordered_index {
                        Some(n) => format!("{n}. "),
                        None => "• ".to_string(),
                    };
                    let mut prefixed_spans = Vec::with_capacity(spans.len() + 1);
                    prefixed_spans.push(Span {
                        text: prefix,
                        bold: true,
                        italic: false,
                        strike: false,
                        code: false,
                        link: None,
                    });
                    prefixed_spans.extend(spans.iter().cloned());

                    let mut buf = self.build_rich_buffer(
                        &prefixed_spans,
                        (content_width - indent).max(80.0),
                        font_size,
                        line_height,
                        fg,
                        accent,
                        false,
                        cosmic_align,
                    );
                    let h = measure_buffer_height(&mut buf, line_height);
                    let spacing = 14.0 * scale;
                    total_height += h + spacing;
                    laid_out.push(LaidOutBlock {
                        buffer: buf,
                        height: h,
                        spacing_after: spacing,
                        is_blockquote: false,
                        is_code_block: false,
                        indent,
                    });
                }
                SlideBlock::BlockQuote { spans } => {
                    let font_size = 32.0 * scale;
                    let line_height = font_size * 1.4;
                    let indent = 28.0 * scale;
                    let mut buf = self.build_rich_buffer(
                        spans,
                        (content_width - indent).max(80.0),
                        font_size,
                        line_height,
                        muted,
                        accent,
                        false,
                        cosmic_align,
                    );
                    let h = measure_buffer_height(&mut buf, line_height);
                    let spacing = 22.0 * scale;
                    total_height += h + spacing;
                    laid_out.push(LaidOutBlock {
                        buffer: buf,
                        height: h,
                        spacing_after: spacing,
                        is_blockquote: true,
                        is_code_block: false,
                        indent,
                    });
                }
                SlideBlock::CodeBlock { code, .. } => {
                    let font_size = 24.0 * scale;
                    let line_height = font_size * 1.4;
                    let code_pad = 20.0 * scale;
                    let mut buf = Buffer::new(
                        &mut self.font_system,
                        Metrics::new(font_size, line_height),
                    );
                    buf.set_size(
                        &mut self.font_system,
                        Some((content_width - code_pad * 2.0).max(80.0)),
                        None,
                    );
                    let attrs = Attrs::new()
                        .family(Family::Monospace)
                        .color(CosmicColor::rgba(fg.r, fg.g, fg.b, 255));
                    buf.set_text(&mut self.font_system, code, attrs, Shaping::Advanced);
                    buf.shape_until_scroll(&mut self.font_system, false);

                    let text_h = measure_buffer_height(&mut buf, line_height);
                    let h = text_h + code_pad * 2.0;
                    let spacing = 24.0 * scale;
                    total_height += h + spacing;
                    laid_out.push(LaidOutBlock {
                        buffer: buf,
                        height: h,
                        spacing_after: spacing,
                        is_blockquote: false,
                        is_code_block: true,
                        indent: code_pad,
                    });
                }
            }
        }

        if let Some(last) = laid_out.last() {
            total_height -= last.spacing_after;
        }

        let avail_h = (height as f32 - pad_y * 2.0).max(50.0);
        let mut cursor_y = match meta.valign {
            VerticalAlign::Top => pad_y,
            VerticalAlign::Center => pad_y + ((avail_h - total_height) * 0.5).max(0.0),
            VerticalAlign::Bottom => pad_y + (avail_h - total_height).max(0.0),
        };

        for item in &laid_out {
            if item.is_code_block {
                if let Some(rect) = Rect::from_xywh(pad_x, cursor_y, content_width, item.height) {
                    fill_rounded_rect(&mut pixmap, rect, 12.0 * scale, code_bg);
                }
                draw_buffer_to_pixmap(
                    &mut self.font_system,
                    &mut self.swash_cache,
                    &item.buffer,
                    &mut pixmap,
                    pad_x + item.indent,
                    cursor_y + item.indent,
                    fg,
                );
            } else {
                if item.is_blockquote {
                    if let Some(bar) =
                        Rect::from_xywh(pad_x, cursor_y, 6.0 * scale, item.height)
                    {
                        fill_rect(&mut pixmap, bar, accent);
                    }
                }
                draw_buffer_to_pixmap(
                    &mut self.font_system,
                    &mut self.swash_cache,
                    &item.buffer,
                    &mut pixmap,
                    pad_x + item.indent,
                    cursor_y,
                    fg,
                );
            }
            cursor_y += item.height + item.spacing_after;
        }

        pixmap.take()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_rich_buffer(
        &mut self,
        spans: &[Span],
        max_width: f32,
        font_size: f32,
        line_height: f32,
        default_fg: RgbaColor,
        accent: RgbaColor,
        force_bold: bool,
        align: Option<Align>,
    ) -> Buffer {
        let mut buf = Buffer::new(&mut self.font_system, Metrics::new(font_size, line_height));
        buf.set_size(&mut self.font_system, Some(max_width), None);

        let rich_spans: Vec<(&str, Attrs)> = spans
            .iter()
            .map(|s| {
                let color = if s.link.is_some() { accent } else { default_fg };
                let mut attrs = Attrs::new().color(CosmicColor::rgba(color.r, color.g, color.b, 255));
                if s.bold || force_bold {
                    attrs = attrs.weight(Weight::BOLD);
                }
                if s.italic {
                    attrs = attrs.style(Style::Italic);
                }
                if s.code {
                    attrs = attrs.family(Family::Monospace);
                }
                (s.text.as_str(), attrs)
            })
            .collect();

        let base_attrs = Attrs::new().color(CosmicColor::rgba(
            default_fg.r,
            default_fg.g,
            default_fg.b,
            255,
        ));
        buf.set_rich_text(
            &mut self.font_system,
            rich_spans,
            base_attrs,
            Shaping::Advanced,
        );
        if let Some(a) = align {
            for line in buf.lines.iter_mut() {
                line.set_align(Some(a));
            }
        }
        buf.shape_until_scroll(&mut self.font_system, false);
        buf
    }
}

fn measure_buffer_height(buf: &mut Buffer, line_height: f32) -> f32 {
    let count = buf.layout_runs().count().max(1);
    count as f32 * line_height
}

fn fill_rect(pixmap: &mut Pixmap, rect: Rect, color: RgbaColor) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
}

pub(crate) fn fill_rounded_rect(pixmap: &mut Pixmap, rect: Rect, radius: f32, color: RgbaColor) {
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let x = rect.x();
    let y = rect.y();
    let w = rect.width();
    let h = rect.height();

    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();

    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color.r, color.g, color.b, color.a);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_buffer_to_pixmap(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    buffer: &Buffer,
    pixmap: &mut Pixmap,
    offset_x: f32,
    offset_y: f32,
    default_fg: RgbaColor,
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pixels = pixmap.data_mut();

    for run in buffer.layout_runs() {
        for glyph in run.glyphs.iter() {
            let physical = glyph.physical((offset_x, offset_y + run.line_y), 1.0);
            let color = glyph.color_opt.unwrap_or(CosmicColor::rgba(
                default_fg.r,
                default_fg.g,
                default_fg.b,
                255,
            ));
            let (cr, cg, cb, ca) = (color.r(), color.g(), color.b(), color.a());

            swash_cache.with_pixels(font_system, physical.cache_key, color, |gx, gy, cov| {
                let px = physical.x + gx;
                let py = physical.y + gy;
                if px < 0 || py < 0 || px >= pw || py >= ph {
                    return;
                }
                let alpha = (cov.a() as u32 * ca as u32) / 255;
                if alpha == 0 {
                    return;
                }
                let idx = ((py * pw + px) * 4) as usize;
                let inv = 255 - alpha;
                pixels[idx] = ((cr as u32 * alpha + pixels[idx] as u32 * inv) / 255) as u8;
                pixels[idx + 1] = ((cg as u32 * alpha + pixels[idx + 1] as u32 * inv) / 255) as u8;
                pixels[idx + 2] = ((cb as u32 * alpha + pixels[idx + 2] as u32 * inv) / 255) as u8;
                pixels[idx + 3] = 255;
            });
        }
    }
}

/// Linearly blends two equal-sized RGBA8 buffers into `out`.
pub fn blend_frames(a: &[u8], b: &[u8], t: f32, out: &mut [u8]) {
    let alpha = (t.clamp(0.0, 1.0) * 256.0) as u32;
    let inv = 256 - alpha;
    for ((dst, &pa), &pb) in out.iter_mut().zip(a.iter()).zip(b.iter()) {
        *dst = ((pa as u32 * inv + pb as u32 * alpha) >> 8) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::Deck;

    #[test]
    fn renders_slide_to_expected_rgba_size() {
        let deck = Deck::parse("# Hello\n\nWorld\n\n```rust\nlet x = 1;\n```");
        let mut engine = RenderEngine::new();
        let rgba = engine.render_slide(&deck.slides[0], &deck.metadata, 640, 360);
        assert_eq!(rgba.len(), 640 * 360 * 4);
        assert!(rgba.iter().any(|&b| b != 0));
    }
}
