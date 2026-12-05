use crate::color::{parse_color, RgbaColor, DEFAULT_BG};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HorizontalAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl HorizontalAlign {
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "center" => Some(Self::Center),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerticalAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

impl VerticalAlign {
    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "top" => Some(Self::Top),
            "center" => Some(Self::Center),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeckMetadata {
    pub background: Option<String>,
    pub align: HorizontalAlign,
    pub valign: VerticalAlign,
}

impl DeckMetadata {
    pub fn background_color(&self) -> RgbaColor {
        self.background
            .as_deref()
            .and_then(parse_color)
            .unwrap_or(DEFAULT_BG)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlideBlock {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph {
        spans: Vec<Span>,
    },
    ListItem {
        ordered_index: Option<u64>,
        depth: usize,
        spans: Vec<Span>,
    },
    BlockQuote {
        spans: Vec<Span>,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slide {
    pub index: usize,
    pub markdown: String,
    pub blocks: Vec<SlideBlock>,
    pub word_count: usize,
    pub code_line_count: usize,
}

impl Slide {
    pub fn title_snippet(&self) -> String {
        for line in self.markdown.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let cleaned = trimmed.trim_start_matches('#').trim();
            if !cleaned.is_empty() {
                return cleaned.chars().take(40).collect();
            }
        }
        format!("Slide {}", self.index + 1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deck {
    pub metadata: DeckMetadata,
    pub slides: Vec<Slide>,
}

impl Deck {
    /// Parses a Represent-compatible Markdown presentation deck.
    pub fn parse(input: &str) -> Self {
        let (metadata, body) = parse_frontmatter(input);
        let raw_slides = split_slides(body);

        let slides = raw_slides
            .into_iter()
            .enumerate()
            .map(|(index, markdown)| {
                let blocks = parse_blocks(&markdown);
                let (word_count, code_line_count) = count_slide_metrics(&blocks);
                Slide {
                    index,
                    markdown,
                    blocks,
                    word_count,
                    code_line_count,
                }
            })
            .collect();

        Self { metadata, slides }
    }
}

fn parse_frontmatter(input: &str) -> (DeckMetadata, &str) {
    let mut metadata = DeckMetadata::default();
    let trimmed = input.strip_prefix('\u{feff}').unwrap_or(input);
    let Some(after_open) = trimmed.strip_prefix("---\n").or_else(|| trimmed.strip_prefix("---\r\n")) else {
        return (metadata, trimmed);
    };

    let mut offset = 0;
    let mut found_close = false;
    for line in after_open.split_inclusive('\n') {
        let clean = line.trim_end_matches(&['\r', '\n'][..]).trim();
        offset += line.len();
        if clean == "---" {
            found_close = true;
            break;
        }
        if let Some((key, val)) = clean.split_once(':') {
            let key = key.trim().to_ascii_lowercase();
            let val = val.trim().trim_matches('"').trim_matches('\'');
            match key.as_str() {
                "background" => {
                    if !val.is_empty() {
                        metadata.background = Some(val.to_string());
                    }
                }
                "align" => {
                    if let Some(a) = HorizontalAlign::from_str_opt(val) {
                        metadata.align = a;
                    }
                }
                "valign" => {
                    if let Some(v) = VerticalAlign::from_str_opt(val) {
                        metadata.valign = v;
                    }
                }
                _ => {}
            }
        }
    }

    if found_close {
        (metadata, &after_open[offset..])
    } else {
        (DeckMetadata::default(), trimmed)
    }
}

fn split_slides(body: &str) -> Vec<String> {
    let mut slides = Vec::new();
    let mut current = String::new();
    let mut in_fence = false;
    let mut fence_char = '`';

    for line in body.split_inclusive('\n') {
        let trimmed = line.trim();
        if !in_fence {
            if trimmed.starts_with("```") {
                in_fence = true;
                fence_char = '`';
            } else if trimmed.starts_with("~~~") {
                in_fence = true;
                fence_char = '~';
            } else if trimmed == "---" {
                slides.push(current.trim().to_string());
                current.clear();
                continue;
            }
        } else if (fence_char == '`' && trimmed.starts_with("```"))
            || (fence_char == '~' && trimmed.starts_with("~~~"))
        {
            in_fence = false;
        }
        current.push_str(line);
    }

    let tail = current.trim().to_string();
    if !tail.is_empty() || slides.is_empty() {
        slides.push(tail);
    }
    slides
}

fn parse_blocks(md: &str) -> Vec<SlideBlock> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);

    let parser = Parser::new_ext(md, options);
    let mut blocks = Vec::new();
    let mut spans: Vec<Span> = Vec::new();

    let mut bold = false;
    let mut italic = false;
    let mut strike = false;
    let mut link: Option<String> = None;

    let mut heading_level: Option<u8> = None;
    let mut in_blockquote = false;
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();

    let mut list_stack: Vec<(bool, u64)> = Vec::new();
    let mut current_item_index: Option<u64> = None;

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    heading_level = Some(match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        _ => 4,
                    });
                }
                Tag::BlockQuote(_) => in_blockquote = true,
                Tag::CodeBlock(kind) => {
                    in_code_block = true;
                    code_buf.clear();
                    code_lang = match kind {
                        CodeBlockKind::Fenced(lang) => lang.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                }
                Tag::List(start) => {
                    list_stack.push((start.is_some(), start.unwrap_or(1)));
                }
                Tag::Item => {
                    if let Some((ordered, num)) = list_stack.last_mut() {
                        if *ordered {
                            current_item_index = Some(*num);
                            *num += 1;
                        } else {
                            current_item_index = None;
                        }
                    }
                }
                Tag::Strong => bold = true,
                Tag::Emphasis => italic = true,
                Tag::Strikethrough => strike = true,
                Tag::Link { dest_url, .. } => link = Some(dest_url.to_string()),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    let level = heading_level.take().unwrap_or(1);
                    let s = std::mem::take(&mut spans);
                    if !s.is_empty() {
                        blocks.push(SlideBlock::Heading { level, spans: s });
                    }
                }
                TagEnd::Paragraph => {
                    let s = std::mem::take(&mut spans);
                    if !s.is_empty() {
                        if in_blockquote {
                            blocks.push(SlideBlock::BlockQuote { spans: s });
                        } else if !list_stack.is_empty() {
                            blocks.push(SlideBlock::ListItem {
                                ordered_index: current_item_index.take(),
                                depth: list_stack.len().saturating_sub(1),
                                spans: s,
                            });
                        } else {
                            blocks.push(SlideBlock::Paragraph { spans: s });
                        }
                    }
                }
                TagEnd::BlockQuote(_) => in_blockquote = false,
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    let code = std::mem::take(&mut code_buf);
                    blocks.push(SlideBlock::CodeBlock {
                        lang: std::mem::take(&mut code_lang),
                        code: code.trim_end_matches('\n').to_string(),
                    });
                }
                TagEnd::List(_) => {
                    list_stack.pop();
                }
                TagEnd::Item => {
                    let s = std::mem::take(&mut spans);
                    if !s.is_empty() {
                        blocks.push(SlideBlock::ListItem {
                            ordered_index: current_item_index.take(),
                            depth: list_stack.len().saturating_sub(1),
                            spans: s,
                        });
                    }
                }
                TagEnd::Strong => bold = false,
                TagEnd::Emphasis => italic = false,
                TagEnd::Strikethrough => strike = false,
                TagEnd::Link => link = None,
                _ => {}
            },
            Event::Text(t) => {
                if in_code_block {
                    code_buf.push_str(&t);
                } else {
                    spans.push(Span {
                        text: t.to_string(),
                        bold,
                        italic,
                        strike,
                        code: false,
                        link: link.clone(),
                    });
                }
            }
            Event::Code(c) => {
                spans.push(Span {
                    text: c.to_string(),
                    bold,
                    italic,
                    strike,
                    code: true,
                    link: link.clone(),
                });
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    spans.push(Span {
                        text: " ".to_string(),
                        bold,
                        italic,
                        strike,
                        code: false,
                        link: link.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    blocks
}

fn count_slide_metrics(blocks: &[SlideBlock]) -> (usize, usize) {
    let mut words = 0usize;
    let mut code_lines = 0usize;

    let count_spans = |spans: &[Span]| -> usize {
        spans
            .iter()
            .map(|s| s.text.split_whitespace().count())
            .sum()
    };

    for block in blocks {
        match block {
            SlideBlock::Heading { spans, .. }
            | SlideBlock::Paragraph { spans }
            | SlideBlock::ListItem { spans, .. }
            | SlideBlock::BlockQuote { spans } => {
                words += count_spans(spans);
            }
            SlideBlock::CodeBlock { code, .. } => {
                code_lines += code.lines().filter(|l| !l.trim().is_empty()).count();
            }
        }
    }

    (words, code_lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_and_slides() {
        let md = r##"---
background: "#1e1e2e"
align: center
valign: center
---

# Title Slide

Hello world

---

## Code Slide

```rust
---
fn main() {}
```
"##;
        let deck = Deck::parse(md);
        assert_eq!(deck.metadata.background.as_deref(), Some("#1e1e2e"));
        assert_eq!(deck.metadata.align, HorizontalAlign::Center);
        assert_eq!(deck.metadata.valign, VerticalAlign::Center);
        assert_eq!(deck.slides.len(), 2);
        assert_eq!(deck.slides[0].word_count, 4);
        assert_eq!(deck.slides[1].word_count, 2);
        assert_eq!(deck.slides[1].code_line_count, 2);
    }
}
