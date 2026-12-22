//! CommonMark + GFM rendering for Agent panel replies, styled with ZigZag's
//! palette and typography (`theme::pal_ui`, `theme::semibold`, `Monospace`).

use crate::icons::{self, Icon};
use crate::theme::{pal_ui, semibold, space};
use eframe::egui::{self, Color32, FontId, Margin, Rect, Sense, Stroke, Vec2};
use pulldown_cmark::{
    Alignment as CmarkAlign, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};

/// Column alignment in a GFM table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAlign {
    Left,
    Center,
    Right,
}

/// A styled inline run within a paragraph, heading, or table cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

/// One item in a bullet, numbered, or task list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

/// Parsed Markdown block ready to render into an `egui::Ui`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    Heading { level: u8, spans: Vec<Span> },
    CodeBlock { lang: Option<String>, code: String },
    List { start: Option<u64>, items: Vec<ListItem> },
    BlockQuote(Vec<Block>),
    Rule,
    Table {
        alignments: Vec<TableAlign>,
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

enum Container {
    Root(Vec<Block>),
    BlockQuote(Vec<Block>),
    List { start: Option<u64>, items: Vec<ListItem> },
    Item { task: Option<bool>, blocks: Vec<Block> },
}

impl Container {
    fn push_block(&mut self, block: Block) {
        match self {
            Container::Root(b) | Container::BlockQuote(b) | Container::Item { blocks: b, .. } => {
                b.push(block);
            }
            Container::List { items, .. } => {
                if let Some(last) = items.last_mut() {
                    last.blocks.push(block);
                }
            }
        }
    }
}

struct TableBuild {
    alignments: Vec<TableAlign>,
    header: Vec<Vec<Span>>,
    rows: Vec<Vec<Vec<Span>>>,
    current_row: Vec<Vec<Span>>,
    in_head: bool,
}

#[derive(Default)]
struct InlineStyle {
    bold: usize,
    italic: usize,
    strike: usize,
    links: Vec<String>,
}

impl InlineStyle {
    fn push_text(&self, spans: &mut Vec<Span>, text: &str, code: bool) {
        if text.is_empty() {
            return;
        }
        let bold = self.bold > 0;
        let italic = self.italic > 0;
        let strike = self.strike > 0;
        let link = self.links.last().cloned();
        if let Some(last) = spans.last_mut()
            && last.bold == bold
            && last.italic == italic
            && last.strike == strike
            && last.code == code
            && last.link == link
        {
            last.text.push_str(text);
            return;
        }
        spans.push(Span {
            text: text.to_string(),
            bold,
            italic,
            strike,
            code,
            link,
        });
    }
}

/// Parse CommonMark + GFM (`tables`, `strikethrough`, `tasklists`) into blocks.
pub fn parse(markdown: &str) -> Vec<Block> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let mut stack: Vec<Container> = vec![Container::Root(Vec::new())];
    let mut style = InlineStyle::default();
    let mut inline: Vec<Span> = Vec::new();
    let mut heading: Option<u8> = None;
    let mut code_block: Option<(Option<String>, String)> = None;
    let mut table: Option<TableBuild> = None;

    let flush_inline = |stack: &mut Vec<Container>, inline: &mut Vec<Span>| {
        if !inline.is_empty() {
            let spans = std::mem::take(inline);
            if let Some(top) = stack.last_mut() {
                top.push_block(Block::Paragraph(spans));
            }
        }
    };

    for event in Parser::new_ext(markdown, opts) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    flush_inline(&mut stack, &mut inline);
                }
                Tag::Heading { level, .. } => {
                    flush_inline(&mut stack, &mut inline);
                    heading = Some(heading_level(level));
                }
                Tag::CodeBlock(kind) => {
                    flush_inline(&mut stack, &mut inline);
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => {
                            let first = info.split_whitespace().next().unwrap_or("");
                            (!first.is_empty()).then(|| first.to_string())
                        }
                        CodeBlockKind::Indented => None,
                    };
                    code_block = Some((lang, String::new()));
                }
                Tag::BlockQuote(_) => {
                    flush_inline(&mut stack, &mut inline);
                    stack.push(Container::BlockQuote(Vec::new()));
                }
                Tag::List(start) => {
                    flush_inline(&mut stack, &mut inline);
                    stack.push(Container::List {
                        start,
                        items: Vec::new(),
                    });
                }
                Tag::Item => {
                    flush_inline(&mut stack, &mut inline);
                    stack.push(Container::Item {
                        task: None,
                        blocks: Vec::new(),
                    });
                }
                Tag::Table(aligns) => {
                    flush_inline(&mut stack, &mut inline);
                    let alignments = aligns
                        .into_iter()
                        .map(|a| match a {
                            CmarkAlign::Center => TableAlign::Center,
                            CmarkAlign::Right => TableAlign::Right,
                            CmarkAlign::Left | CmarkAlign::None => TableAlign::Left,
                        })
                        .collect();
                    table = Some(TableBuild {
                        alignments,
                        header: Vec::new(),
                        rows: Vec::new(),
                        current_row: Vec::new(),
                        in_head: false,
                    });
                }
                Tag::TableHead => {
                    if let Some(t) = &mut table {
                        t.in_head = true;
                        t.current_row.clear();
                    }
                }
                Tag::TableRow => {
                    if let Some(t) = &mut table {
                        t.in_head = false;
                        t.current_row.clear();
                    }
                }
                Tag::TableCell => {
                    inline.clear();
                }
                Tag::Strong => style.bold += 1,
                Tag::Emphasis => style.italic += 1,
                Tag::Strikethrough => style.strike += 1,
                Tag::Link { dest_url, .. } => style.links.push(dest_url.into_string()),
                Tag::Image { .. }
                | Tag::FootnoteDefinition(_)
                | Tag::HtmlBlock
                | Tag::MetadataBlock(_)
                | Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::Superscript
                | Tag::Subscript => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => {
                    flush_inline(&mut stack, &mut inline);
                }
                TagEnd::Heading(_) => {
                    let level = heading.take().unwrap_or(1);
                    let spans = std::mem::take(&mut inline);
                    if !spans.is_empty()
                        && let Some(top) = stack.last_mut()
                    {
                        top.push_block(Block::Heading { level, spans });
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, mut code)) = code_block.take() {
                        if code.ends_with('\n') {
                            code.pop();
                        }
                        if code.ends_with('\r') {
                            code.pop();
                        }
                        if let Some(top) = stack.last_mut() {
                            top.push_block(Block::CodeBlock { lang, code });
                        }
                    }
                }
                TagEnd::BlockQuote(_) => {
                    flush_inline(&mut stack, &mut inline);
                    if let Some(Container::BlockQuote(blocks)) = stack.pop()
                        && let Some(top) = stack.last_mut()
                    {
                        top.push_block(Block::BlockQuote(blocks));
                    }
                }
                TagEnd::Item => {
                    flush_inline(&mut stack, &mut inline);
                    if let Some(Container::Item { task, blocks }) = stack.pop()
                        && let Some(Container::List { items, .. }) = stack.last_mut()
                    {
                        items.push(ListItem { task, blocks });
                    }
                }
                TagEnd::List(_) => {
                    flush_inline(&mut stack, &mut inline);
                    if let Some(Container::List { start, items }) = stack.pop()
                        && let Some(top) = stack.last_mut()
                    {
                        top.push_block(Block::List { start, items });
                    }
                }
                TagEnd::TableCell => {
                    if let Some(t) = &mut table {
                        t.current_row.push(std::mem::take(&mut inline));
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = &mut table {
                        t.header = std::mem::take(&mut t.current_row);
                        t.in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = &mut table {
                        let row = std::mem::take(&mut t.current_row);
                        if t.in_head {
                            t.header = row;
                        } else {
                            t.rows.push(row);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(t) = table.take()
                        && let Some(top) = stack.last_mut()
                    {
                        top.push_block(Block::Table {
                            alignments: t.alignments,
                            header: t.header,
                            rows: t.rows,
                        });
                    }
                }
                TagEnd::Strong => style.bold = style.bold.saturating_sub(1),
                TagEnd::Emphasis => style.italic = style.italic.saturating_sub(1),
                TagEnd::Strikethrough => style.strike = style.strike.saturating_sub(1),
                TagEnd::Link => {
                    style.links.pop();
                }
                TagEnd::Image
                | TagEnd::FootnoteDefinition
                | TagEnd::HtmlBlock
                | TagEnd::MetadataBlock(_)
                | TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition
                | TagEnd::Superscript
                | TagEnd::Subscript => {}
            },
            Event::Text(text) => {
                if let Some((_, buf)) = &mut code_block {
                    buf.push_str(&text);
                } else {
                    style.push_text(&mut inline, &text, false);
                }
            }
            Event::Code(text) => {
                style.push_text(&mut inline, &text, true);
            }
            Event::SoftBreak => {
                if let Some((_, buf)) = &mut code_block {
                    buf.push('\n');
                } else {
                    style.push_text(&mut inline, " ", false);
                }
            }
            Event::HardBreak => {
                if let Some((_, buf)) = &mut code_block {
                    buf.push('\n');
                } else {
                    style.push_text(&mut inline, "\n", false);
                }
            }
            Event::Rule => {
                flush_inline(&mut stack, &mut inline);
                if let Some(top) = stack.last_mut() {
                    top.push_block(Block::Rule);
                }
            }
            Event::TaskListMarker(checked) => {
                if let Some(Container::Item { task, .. }) = stack.last_mut() {
                    *task = Some(checked);
                }
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                if let Some((_, buf)) = &mut code_block {
                    buf.push_str(&html);
                } else {
                    let trimmed = html.trim();
                    if !trimmed.is_empty() {
                        style.push_text(&mut inline, trimmed, false);
                    }
                }
            }
            Event::InlineMath(m) | Event::DisplayMath(m) => {
                style.push_text(&mut inline, &m, true);
            }
            Event::FootnoteReference(r) => {
                style.push_text(&mut inline, &format!("[{r}]"), false);
            }
        }
    }

    flush_inline(&mut stack, &mut inline);
    match stack.into_iter().next() {
        Some(Container::Root(blocks)) => blocks,
        _ => Vec::new(),
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn is_safe_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Render Markdown prose (e.g. an Agent panel reply) into `ui`.
pub fn show(ui: &mut egui::Ui, markdown: &str, base_pt: f32) {
    let blocks = parse(markdown);
    if blocks.is_empty() {
        return;
    }
    let p = pal_ui(ui);
    let mut seq = 0usize;
    render_blocks(ui, &blocks, base_pt, p.text, &mut seq);
}

fn render_blocks(
    ui: &mut egui::Ui,
    blocks: &[Block],
    base_pt: f32,
    text_color: Color32,
    seq: &mut usize,
) {
    for (idx, block) in blocks.iter().enumerate() {
        if idx > 0 {
            let gap = match block {
                Block::Heading { .. } => space::S + 2.0,
                Block::CodeBlock { .. } | Block::Table { .. } | Block::Rule => space::S,
                _ => space::XS + 2.0,
            };
            ui.add_space(gap);
        }
        render_block(ui, block, base_pt, text_color, seq);
    }
}

fn render_block(
    ui: &mut egui::Ui,
    block: &Block,
    base_pt: f32,
    text_color: Color32,
    seq: &mut usize,
) {
    let p = pal_ui(ui);
    match block {
        Block::Paragraph(spans) => {
            render_spans(ui, spans, base_pt, false, text_color);
        }
        Block::Heading { level, spans } => {
            let pt = match level {
                1 => base_pt + 3.0,
                2 => base_pt + 2.0,
                3 => base_pt + 1.0,
                _ => base_pt,
            };
            render_spans(ui, spans, pt, true, text_color);
        }
        Block::CodeBlock { lang, code } => {
            *seq += 1;
            let id = ui.make_persistent_id(("md-code", *seq));
            let fill = if p.dark { p.desk } else { p.header };
            egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0, p.separator))
                .corner_radius(6)
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width((ui.available_width()).max(40.0));
                    if let Some(lang) = lang {
                        ui.label(
                            egui::RichText::new(lang)
                                .size((base_pt - 1.5).max(9.5))
                                .color(p.tertiary),
                        );
                        ui.add_space(2.0);
                    }
                    egui::ScrollArea::horizontal()
                        .id_salt(id)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(code)
                                        .font(FontId::monospace((base_pt - 0.5).max(10.0)))
                                        .color(p.text),
                                )
                                .selectable(true),
                            );
                        });
                });
        }
        Block::List { start, items } => {
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    ui.add_space(space::XS);
                }
                let marker = start.map(|n| format!("{}.", n + i as u64));
                ui.horizontal_top(|ui| {
                    let gap = space::XS + 2.0;
                    ui.spacing_mut().item_spacing.x = gap;
                    let marker_w = if item.task.is_some() {
                        14.0
                    } else if let Some(m) = &marker {
                        (m.len() as f32 * 7.5).max(16.0)
                    } else {
                        10.0
                    };
                    if let Some(done) = item.task {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(marker_w, base_pt + 3.0), Sense::hover());
                        let box_r = Rect::from_center_size(r.center(), Vec2::splat(11.0));
                        ui.painter().rect(
                            box_r,
                            2.5,
                            if done { p.accent } else { Color32::TRANSPARENT },
                            Stroke::new(1.0, if done { p.accent } else { p.tertiary }),
                            egui::StrokeKind::Inside,
                        );
                        if done {
                            icons::paint(ui.painter(), box_r.shrink(2.0), Icon::Check, Color32::WHITE);
                        }
                    } else {
                        let label = marker.as_deref().unwrap_or("•");
                        ui.add_sized(
                            Vec2::new(marker_w, base_pt + 2.0),
                            egui::Label::new(
                                egui::RichText::new(label)
                                    .size(base_pt)
                                    .color(p.secondary),
                            ),
                        );
                    }
                    let content_w = (ui.available_width()).max(40.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(content_w);
                            render_blocks(ui, &item.blocks, base_pt, text_color, seq);
                        },
                    );
                });
            }
        }
        Block::BlockQuote(blocks) => {
            let indent = 10.0;
            let bar_x = ui.cursor().left() + 2.0;
            let top_y = ui.cursor().top();
            let avail_w = (ui.available_width() - indent).max(40.0);
            let resp = ui.horizontal(|ui| {
                ui.add_space(indent);
                ui.allocate_ui_with_layout(
                    Vec2::new(avail_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(avail_w);
                        render_blocks(ui, blocks, base_pt, p.secondary, seq);
                    },
                );
            });
            let bottom_y = resp.response.rect.bottom();
            let bar_color = if p.dark { p.tertiary } else { p.separator };
            ui.painter().line_segment(
                [egui::pos2(bar_x, top_y + 1.0), egui::pos2(bar_x, bottom_y - 1.0)],
                Stroke::new(2.0, bar_color),
            );
        }
        Block::Rule => {
            let w = ui.available_width();
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), Sense::hover());
            let y = r.center().y;
            ui.painter().line_segment(
                [egui::pos2(r.left(), y), egui::pos2(r.right(), y)],
                Stroke::new(1.0, p.separator),
            );
        }
        Block::Table {
            alignments,
            header,
            rows,
        } => {
            *seq += 1;
            render_table(ui, *seq, alignments, header, rows, base_pt, text_color);
        }
    }
}

fn render_table(
    ui: &mut egui::Ui,
    seq: usize,
    alignments: &[TableAlign],
    header: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
    base_pt: f32,
    text_color: Color32,
) {
    let p = pal_ui(ui);
    let cols = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if cols == 0 {
        return;
    }

    const PAD_X: f32 = 8.0;
    const COL_GAP: f32 = 12.0;
    const MIN_COL_W: f32 = 28.0;
    const MAX_NATURAL_COL_W: f32 = 180.0;

    // Measure each column's unwrapped natural width so headers and numbers
    // never get crushed mid-word inside a horizontal ScrollArea.
    let measure = |spans: &[Span], bold: bool| -> f32 {
        if spans.is_empty() {
            return 0.0;
        }
        let mut job = build_layout_job(ui, spans, base_pt, bold, text_color);
        job.wrap.max_width = f32::INFINITY;
        ui.fonts_mut(|f| f.layout_job(job).size().x).ceil() + 2.0
    };

    let mut col_w = vec![MIN_COL_W; cols];
    for (c, cell) in header.iter().enumerate() {
        col_w[c] = col_w[c].max(measure(cell, true).min(MAX_NATURAL_COL_W));
    }
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            col_w[c] = col_w[c].max(measure(cell, false).min(MAX_NATURAL_COL_W));
        }
    }

    let outer_w = ui.available_width().max(80.0);
    let inner_avail = (outer_w - 2.0 * PAD_X - 2.0).max(40.0);
    let gaps = COL_GAP * cols.saturating_sub(1) as f32;
    let natural_sum: f32 = col_w.iter().sum();
    let natural_total = natural_sum + gaps;
    if natural_total < inner_avail && natural_sum > 0.0 {
        // Stretch proportionally so the table fills the full sidebar width.
        let extra = inner_avail - natural_total;
        for w in &mut col_w {
            *w += extra * (*w / natural_sum);
        }
    }
    let content_w = col_w.iter().sum::<f32>() + gaps;
    let needs_scroll = content_w > inner_avail + 0.5;

    let id = ui.make_persistent_id(("md-table", seq));
    let draw_rows = |ui: &mut egui::Ui| {
        ui.set_min_width(content_w);
        ui.spacing_mut().item_spacing.y = 0.0;

        let draw_row = |ui: &mut egui::Ui,
                        cells: &[Vec<Span>],
                        is_header: bool,
                        stripe: bool| {
            let row_fill = if stripe {
                if p.dark {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 8)
                } else {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 7)
                }
            } else {
                Color32::TRANSPARENT
            };
            egui::Frame::new()
                .fill(row_fill)
                .inner_margin(Margin::symmetric(0, 4))
                .show(ui, |ui| {
                    ui.set_min_width(content_w);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = COL_GAP;
                        for (c, &w) in col_w.iter().enumerate() {
                            let align = alignments.get(c).copied().unwrap_or(TableAlign::Left);
                            let egui_align = match align {
                                TableAlign::Left => egui::Align::Min,
                                TableAlign::Center => egui::Align::Center,
                                TableAlign::Right => egui::Align::Max,
                            };
                            ui.allocate_ui_with_layout(
                                Vec2::new(w, 0.0),
                                egui::Layout::top_down(egui_align),
                                |ui| {
                                    ui.set_min_width(w);
                                    ui.set_max_width(w);
                                    if let Some(cell) = cells.get(c)
                                        && !cell.is_empty()
                                    {
                                        render_spans_aligned(
                                            ui,
                                            cell,
                                            base_pt,
                                            is_header,
                                            text_color,
                                            egui_align,
                                        );
                                    }
                                },
                            );
                        }
                    });
                });
        };

        if !header.is_empty() {
            draw_row(ui, header, true, false);
            let (r, _) = ui.allocate_exact_size(Vec2::new(content_w, 2.0), Sense::hover());
            let y = r.center().y;
            ui.painter().line_segment(
                [egui::pos2(r.left(), y), egui::pos2(r.right(), y)],
                Stroke::new(1.0, p.separator),
            );
        }
        for (ri, row) in rows.iter().enumerate() {
            draw_row(ui, row, false, ri % 2 == 1);
        }
    };

    egui::Frame::new()
        .stroke(Stroke::new(1.0, p.separator))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(PAD_X as i8, 4))
        .show(ui, |ui| {
            ui.set_min_width(inner_avail);
            if needs_scroll {
                egui::ScrollArea::horizontal()
                    .id_salt(id)
                    .max_width(inner_avail)
                    .show(ui, draw_rows);
            } else {
                draw_rows(ui);
            }
        });
}

fn text_format(
    ui: &egui::Ui,
    span: &Span,
    pt: f32,
    force_bold: bool,
    text_color: Color32,
) -> egui::TextFormat {
    let p = pal_ui(ui);
    let font_id = if span.code {
        FontId::monospace((pt - 0.5).max(10.0))
    } else if span.bold || force_bold {
        semibold(pt)
    } else {
        FontId::proportional(pt)
    };
    let color = if span.link.is_some() {
        p.accent
    } else if span.strike {
        p.secondary
    } else {
        text_color
    };
    let background = if span.code {
        if p.dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 18)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 14)
        }
    } else {
        Color32::TRANSPARENT
    };
    egui::TextFormat {
        font_id,
        color,
        background,
        italics: span.italic,
        underline: if span.link.is_some() {
            Stroke::new(1.0, p.accent)
        } else {
            Stroke::NONE
        },
        strikethrough: if span.strike {
            Stroke::new(1.0, p.secondary)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    }
}

fn build_layout_job(
    ui: &egui::Ui,
    spans: &[Span],
    pt: f32,
    force_bold: bool,
    text_color: Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for span in spans {
        job.append(&span.text, 0.0, text_format(ui, span, pt, force_bold, text_color));
    }
    job
}

fn render_spans(
    ui: &mut egui::Ui,
    spans: &[Span],
    pt: f32,
    force_bold: bool,
    text_color: Color32,
) {
    render_spans_aligned(ui, spans, pt, force_bold, text_color, egui::Align::Min);
}

fn render_spans_aligned(
    ui: &mut egui::Ui,
    spans: &[Span],
    pt: f32,
    force_bold: bool,
    text_color: Color32,
    halign: egui::Align,
) {
    let has_clickable_link = spans
        .iter()
        .any(|s| s.link.as_deref().is_some_and(is_safe_url));
    if !has_clickable_link {
        let mut job = build_layout_job(ui, spans, pt, force_bold, text_color);
        job.halign = halign;
        ui.add(egui::Label::new(job).wrap());
        return;
    }

    // Paragraph contains a clickable web link: emit non-link runs as LayoutJobs
    // and safe http(s) links as hyperlinks inside a wrapped horizontal flow.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut run: Vec<Span> = Vec::new();
        let flush = |ui: &mut egui::Ui, run: &mut Vec<Span>| {
            if !run.is_empty() {
                let mut job = build_layout_job(ui, run, pt, force_bold, text_color);
                job.halign = halign;
                ui.add(egui::Label::new(job).wrap());
                run.clear();
            }
        };
        for span in spans {
            if let Some(url) = span.link.as_deref().filter(|u| is_safe_url(u)) {
                flush(ui, &mut run);
                let mut job = build_layout_job(
                    ui,
                    std::slice::from_ref(span),
                    pt,
                    force_bold,
                    text_color,
                );
                job.halign = halign;
                ui.hyperlink_to(job, url).on_hover_text(url);
            } else {
                run.push(span.clone());
            }
        }
        flush(ui, &mut run);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inline_formatting_and_nested_styles() {
        let blocks = parse("Use **bold**, *italic*, ~~old~~, `satin`, and ***both***.");
        assert_eq!(blocks.len(), 1);
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("expected paragraph: {blocks:?}");
        };
        assert_eq!(spans[0].text, "Use ");
        assert!(spans[1].bold && !spans[1].italic && spans[1].text == "bold");
        assert!(spans[3].italic && !spans[3].bold && spans[3].text == "italic");
        assert!(spans[5].strike && spans[5].text == "old");
        assert!(spans[7].code && spans[7].text == "satin");
        assert!(spans[9].bold && spans[9].italic && spans[9].text == "both");
    }

    #[test]
    fn preserves_asterisks_in_math_and_escapes() {
        let blocks = parse(r"Size is 4 * 5 mm and \*literal\*.");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("expected paragraph: {blocks:?}");
        };
        let combined: String = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(combined, "Size is 4 * 5 mm and *literal*.");
        assert!(spans.iter().all(|s| !s.bold && !s.italic));
    }

    #[test]
    fn parses_headings_lists_code_quotes_rules_and_tables() {
        let md = "\
## Summary

- **Trims:** 4
  - Nested item
- [x] Checked step

1. First
2. Second

> Note on stitch density.

```svg
<rect width=\"10\" height=\"10\"/>
```

---

| Layer | Stitches |
| --- | --- |
| Sun | 264 |
";
        let blocks = parse(md);
        assert!(matches!(blocks[0], Block::Heading { level: 2, .. }));
        let Block::List { start: None, items } = &blocks[1] else {
            panic!("expected bullet list: {:?}", blocks[1]);
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].blocks.len(), 2, "tight item + nested list");
        assert_eq!(items[1].task, Some(true));
        assert!(matches!(blocks[2], Block::List { start: Some(1), .. }));
        assert!(matches!(blocks[3], Block::BlockQuote(_)));
        let Block::CodeBlock { lang, code } = &blocks[4] else {
            panic!("expected code block: {:?}", blocks[4]);
        };
        assert_eq!(lang.as_deref(), Some("svg"));
        assert_eq!(code, r#"<rect width="10" height="10"/>"#);
        assert_eq!(blocks[5], Block::Rule);
        let Block::Table {
            alignments,
            header,
            rows,
        } = &blocks[6]
        else {
            panic!("expected table: {:?}", blocks[6]);
        };
        assert_eq!(alignments, &[TableAlign::Left, TableAlign::Left]);
        assert_eq!(header.len(), 2);
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn parses_table_alignments_and_fills_panel_width() {
        let md = "\
| Layer | Alignment Test | Stitches | Stops |
| :--- | :---: | ---: | ---: |
| Outline | Center-out | 990 | 1 |
| Total | *All stages* | **17,464** | 2 |
";
        let blocks = parse(md);
        let Block::Table {
            alignments,
            header,
            rows,
        } = &blocks[0]
        else {
            panic!("expected table: {blocks:?}");
        };
        assert_eq!(
            alignments,
            &[
                TableAlign::Left,
                TableAlign::Center,
                TableAlign::Right,
                TableAlign::Right,
            ]
        );
        assert_eq!(header.len(), 4);
        assert_eq!(rows.len(), 2);

        // Render inside an Agent panel and verify columns don't collapse and
        // right-aligned values sit on the right side of the table.
        use crate::agent::Entry;
        use crate::app::Studio;
        use crate::dock::PanelId;
        use egui_kittest::kittest::Queryable;

        let mut s = Studio::with_file(None, None);
        s.dock.reveal(PanelId::Agent);
        s.agent.log = vec![Entry::Said(md.into())];
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        let layer = h.get_by_label("Layer").rect();
        let align_hdr = h.get_by_label("Alignment Test").rect();
        let stitches = h.get_by_label("Stitches").rect();
        let stops = h.get_by_label("Stops").rect();
        assert!(
            layer.height() < 26.0 && stitches.height() < 26.0 && stops.height() < 26.0,
            "headers should stay on a single line: layer={layer:?} stitches={stitches:?} stops={stops:?}"
        );
        assert!(
            layer.right() < align_hdr.left()
                && align_hdr.right() < stitches.left()
                && stitches.right() < stops.left(),
            "columns should sit left-to-right: {layer:?} {align_hdr:?} {stitches:?} {stops:?}"
        );
        let v1 = h.get_by_label("1").rect();
        let v2 = h.get_by_label("2").rect();
        assert!(
            (v1.right() - stops.right()).abs() < 4.0 && (v2.right() - stops.right()).abs() < 4.0,
            "right-aligned cells should line up on their right edge: stops={stops:?} v1={v1:?} v2={v2:?}"
        );
    }

    #[test]
    fn parses_links_and_filters_unsafe_schemes() {
        let blocks = parse("See [ZigZag](https://zigzag.diy) and [bad](javascript:alert(1)).");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("expected paragraph: {blocks:?}");
        };
        let urls: Vec<&str> = spans.iter().filter_map(|s| s.link.as_deref()).collect();
        assert_eq!(urls, vec!["https://zigzag.diy", "javascript:alert(1)"]);
        assert!(is_safe_url("https://zigzag.diy"));
        assert!(is_safe_url("http://example.com"));
        assert!(!is_safe_url("javascript:alert(1)"));
        assert!(!is_safe_url("file:///etc/passwd"));
    }

    #[test]
    fn renders_markdown_in_agent_panel_without_raw_markers() {
        use crate::agent::Entry;
        use crate::app::Studio;
        use crate::dock::PanelId;
        use egui_kittest::kittest::Queryable;

        let mut s = Studio::with_file(None, None);
        s.dock.reveal(PanelId::Agent);
        s.agent.log = vec![
            Entry::You("Tidy the star".into()),
            Entry::Said(
                "### Done\n\nI updated the **sun** and `swoosh` layers:\n\n- **Trims:** 4\n- *Density:* 0.40 mm\n"
                    .into(),
            ),
        ];
        let mut h = egui_kittest::Harness::builder()
            .with_size(Vec2::new(1360.0, 860.0))
            .build_ui_state(|ui, s: &mut Studio| s.frame(ui), s);
        h.run_steps(5);
        assert!(h.query_by_label("Done").is_some());
        assert!(
            h.query_by_label("I updated the sun and swoosh layers:").is_some(),
            "inline markdown renders without raw ** or ` markers"
        );
        assert!(h.query_by_label("Trims: 4").is_some());
        assert!(h.query_by_label("Density: 0.40 mm").is_some());
        assert!(h.query_by_label_contains("**").is_none());
    }
}
