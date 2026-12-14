//! The Markdown of a reply as a flat list of blocks, each with the height it had when it was last seen: so the window only
//! lays out what can be seen, and a text that grows only reads its last block again.

use crate::math;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    /// Position in `Doc::links`.
    pub link: Option<usize>,
}

pub type Spans = Vec<(String, Style)>;

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    /// `marker`: what goes before an item of a list ("•", "3.").
    Text { spans: Spans, indent: usize, marker: String, quote: bool },
    Heading(usize, Spans),
    /// Some lines of the code `whole` (position in `Doc::codes`): a long one is several blocks.
    Code { language: String, text: String, first: bool, last: bool, whole: usize },
    /// The first row is the header.
    Table { align: Vec<Align>, rows: Vec<Vec<Spans>> },
    Rule,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub struct Block {
    pub kind: Kind,
    /// 0 until it is drawn.
    pub height: f32,
}

/// Lines of code in a block.
const CODE_PART: usize = 24;

/// How many there are of each thing.
#[derive(Clone, Copy, Default)]
struct Count {
    blocks: usize,
    codes: usize,
    links: usize,
}

#[derive(Default)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Each code whole, to copy it.
    pub codes: Vec<String>,
    pub links: Vec<String>,
    /// It has formulas, so it needs the font of the symbols.
    pub formulas: bool,
    /// Up to here (bytes of the text, and what came out of them) nothing will change any more.
    fixed: usize,
    fixed_count: Count,
}

impl Doc {
    /// `text` is the same as before with something more at the end.
    pub fn follow(&mut self, text: &str) {
        let old = self.blocks.split_off(self.fixed_count.blocks);
        self.codes.truncate(self.fixed_count.codes);
        self.links.truncate(self.fixed_count.links);
        let (start, kept) = (self.fixed, self.blocks.len());
        if let Some((offset, count)) = self.read(&text[start..]) {
            self.fixed = start + offset;
            self.fixed_count = count;
        }
        for (new, old) in self.blocks[kept..].iter_mut().zip(old) {
            if new.kind == old.kind {
                new.height = old.height;
            }
        }
    }

    fn count(&self) -> Count {
        Count { blocks: self.blocks.len(), codes: self.codes.len(), links: self.links.len() }
    }

    fn push(&mut self, kind: Kind) {
        self.blocks.push(Block { kind, height: 0.0 });
    }

    /// Adds the blocks of `text`. Returns where its last part begins, and what there was before it: only that part can still
    /// change when more text comes.
    fn read(&mut self, text: &str) -> Option<(usize, Count)> {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_MATH;
        let mut last = None;
        let mut depth = 0;
        let mut now = Inline::default();
        let mut code: Option<(String, String)> = None;
        let (mut align, mut rows) = (vec![], vec![]);
        for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
            // (half a line may still turn out to be a part of what comes before, like the row of a table)
            if depth == 0 && !matches!(event, Event::End(_)) && text[range.start..].contains('\n') {
                last = Some((range.start, self.count()));
            }
            match event {
                Event::Start(tag) => {
                    depth += 1;
                    match tag {
                        Tag::Strong => now.style.bold = true,
                        Tag::Emphasis => now.style.italic = true,
                        Tag::Strikethrough => now.style.strike = true,
                        Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                            now.style.link = Some(self.links.len());
                            self.links.push(dest_url.to_string());
                        }
                        Tag::BlockQuote(_) => now.quotes += 1,
                        Tag::List(number) => {
                            now.end(self); // the text of the item that holds it
                            now.lists.push(number);
                        }
                        Tag::Item => {
                            now.marker = match now.lists.last_mut() {
                                Some(Some(n)) => {
                                    *n += 1;
                                    format!("{}.", *n - 1)
                                }
                                _ => "•".into(),
                            }
                        }
                        Tag::CodeBlock(kind) => {
                            now.end(self);
                            let language = match &kind {
                                CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next().unwrap_or_default(),
                                CodeBlockKind::Indented => "",
                            };
                            code = Some((language.to_string(), String::new()));
                        }
                        Tag::Table(columns) => {
                            now.end(self);
                            align = columns
                                .iter()
                                .map(|a| match a {
                                    Alignment::Right => Align::Right,
                                    Alignment::Center => Align::Center,
                                    _ => Align::Left,
                                })
                                .collect();
                        }
                        Tag::TableHead | Tag::TableRow => rows.push(vec![]),
                        _ => {}
                    }
                }
                Event::End(tag) => {
                    depth -= 1;
                    match tag {
                        TagEnd::Strong => now.style.bold = false,
                        TagEnd::Emphasis => now.style.italic = false,
                        TagEnd::Strikethrough => now.style.strike = false,
                        TagEnd::Link | TagEnd::Image => now.style.link = None,
                        TagEnd::Heading(level) => {
                            let level = match level {
                                HeadingLevel::H1 => 1,
                                HeadingLevel::H2 => 2,
                                HeadingLevel::H3 => 3,
                                _ => 4,
                            };
                            self.push(Kind::Heading(level, std::mem::take(&mut now.spans)));
                        }
                        TagEnd::Paragraph | TagEnd::Item | TagEnd::HtmlBlock => now.end(self),
                        TagEnd::BlockQuote(_) => {
                            now.end(self);
                            now.quotes -= 1;
                        }
                        TagEnd::List(_) => {
                            now.lists.pop();
                        }
                        TagEnd::TableCell => {
                            if let Some(row) = rows.last_mut() {
                                row.push(std::mem::take(&mut now.spans));
                            }
                        }
                        TagEnd::Table => self.push(Kind::Table { align: std::mem::take(&mut align), rows: std::mem::take(&mut rows) }),
                        TagEnd::CodeBlock => {
                            if let Some((language, text)) = code.take() {
                                self.push_code(&language, text.trim_end_matches('\n'));
                            }
                        }
                        _ => {}
                    }
                }
                Event::Text(text) => match &mut code {
                    Some((_, code)) => code.push_str(&text),
                    None => now.add(&text),
                },
                Event::Code(text) => now.spans.push((text.to_string(), Style { code: true, ..now.style })),
                // "$5-$10" is money
                Event::InlineMath(text) if text.chars().all(|c| !c.is_alphabetic() && !matches!(c, '\\' | '^' | '_' | '=')) => now.add(&format!("${text}$")),
                Event::InlineMath(text) => {
                    self.formulas = true;
                    now.add(&math::plain(&text));
                }
                // on a line of its own
                Event::DisplayMath(text) => {
                    self.formulas = true;
                    if !now.spans.is_empty() && !now.ends_line() {
                        now.add("\n");
                    }
                    now.add(&math::plain(&text));
                    now.line_due = true;
                }
                Event::InlineHtml(tag) if tag.to_lowercase().starts_with("<br") => now.add("\n"),
                Event::InlineHtml(text) | Event::Html(text) => now.add(&text),
                // (strictly a soft one is a space, but a model that changes line means it: verses, addresses…)
                Event::SoftBreak | Event::HardBreak => now.add("\n"),
                Event::TaskListMarker(done) => now.marker = if done { "☑" } else { "☐" }.into(),
                Event::Rule => self.push(Kind::Rule),
                _ => {}
            }
        }
        last
    }

    fn push_code(&mut self, language: &str, text: &str) {
        let lines: Vec<&str> = text.split('\n').collect();
        let parts = lines.len().div_ceil(CODE_PART);
        for (i, part) in lines.chunks(CODE_PART).enumerate() {
            let (first, last) = (i == 0, i + 1 == parts);
            self.push(Kind::Code { language: language.into(), text: part.join("\n"), first, last, whole: self.codes.len() });
        }
        self.codes.push(text.to_string());
    }
}

/// The text being read and where it is.
#[derive(Default)]
struct Inline {
    spans: Spans,
    style: Style,
    marker: String,
    quotes: usize,
    /// What comes next goes on another line.
    line_due: bool,
    /// Number of the next item of each list, one inside the other.
    lists: Vec<Option<u64>>,
}

impl Inline {
    fn ends_line(&self) -> bool {
        self.spans.last().is_some_and(|s| s.0.ends_with('\n'))
    }

    fn add(&mut self, text: &str) {
        if std::mem::take(&mut self.line_due) && !text.starts_with('\n') {
            self.add("\n");
            return self.add(text.trim_start());
        }
        // what joins and colours emojis cannot be seen, and would leave a gap
        let shown = text.chars().filter(|c| !matches!(c, '\u{200d}' | '\u{20e3}' | '\u{fe0e}' | '\u{fe0f}'));
        match self.spans.last_mut() {
            Some((last, style)) if *style == self.style => last.extend(shown),
            _ => self.spans.push((shown.collect(), self.style)),
        }
    }

    fn end(&mut self, doc: &mut Doc) {
        self.line_due = false;
        if self.spans.is_empty() && self.marker.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        doc.push(Kind::Text { spans, indent: self.lists.len(), marker: std::mem::take(&mut self.marker), quote: self.quotes > 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Título\n\nUn *texto* con **negrita**, `código` y [enlace](https://example.com/a).\nMisma línea.  \nOtra.\n\n\
        1. uno\n2. dos\n   - dentro **x**\n   - más\n\n   suelto\n3. tres\n\n\
        ```python\nprint('hola')\n\nx = 1\n```\n\n\
        | A | B |\n|:--|--:|\n| `a` | 1<br>2 |\n| c | [d](http://d) |\n\n\
        > cita\n> sigue\n\n- [x] hecho\n- [ ] no\n\n---\n\n<div>html</div>\n\n~~fuera~~ fin ñ 日本 ⚠\u{fe0f}\n\nFinal\n=====\n\n\
        ```\nsin cerrar";

    fn doc(text: &str) -> Doc {
        let mut d = Doc::default();
        d.follow(text);
        d
    }

    fn plain(spans: &Spans) -> String {
        spans.iter().map(|s| s.0.as_str()).collect()
    }

    /// One line for each block.
    fn outline(d: &Doc) -> Vec<String> {
        d.blocks
            .iter()
            .map(|b| match &b.kind {
                Kind::Text { spans, indent, marker, quote } => format!("{}{}{marker} {}", if *quote { ">" } else { "" }, "-".repeat(*indent), plain(spans)),
                Kind::Heading(level, spans) => format!("h{level} {}", plain(spans)),
                Kind::Code { language, text, whole, .. } => format!("code {whole} {language} {text}"),
                Kind::Table { rows, .. } => format!("table {}", rows.iter().map(|r| r.iter().map(plain).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join("/")),
                Kind::Rule => "rule".into(),
            })
            .collect()
    }

    #[test]
    fn every_kind_of_block() {
        let d = doc(SAMPLE);
        let expected = [
            "h1 Título",
            " Un texto con negrita, código y enlace.\nMisma línea.\nOtra.",
            "-1. uno",
            "-2. dos",
            "--• dentro x",
            "--• más",
            "- suelto",
            "-3. tres",
            "code 0 python print('hola')\n\nx = 1",
            "table A|B/a|1\n2/c|d",
            "> cita\nsigue",
            "-☑ hecho",
            "-☐ no",
            "rule",
            " <div>html</div>\n",
            " fuera fin ñ 日本 ⚠",
            "h1 Final",
            "code 1  sin cerrar",
        ];
        assert_eq!(outline(&d), expected);
        assert_eq!(d.links, ["https://example.com/a", "http://d"]);
        let Kind::Text { spans, .. } = &d.blocks[1].kind else { panic!() };
        let of = |t: &str| spans.iter().find(|s| s.0 == t).unwrap().1;
        assert!(of("texto").italic && of("negrita").bold && of("código").code && of("enlace").link == Some(0));
        let Kind::Table { align, .. } = &d.blocks[9].kind else { panic!() };
        assert_eq!(align, &[Align::Left, Align::Right]);
    }

    #[test]
    fn formulas_and_money() {
        let d = doc("Si $p_1, p_2$ y $x \\in \\mathbb{Z}$, entonces $$x^2 = 4$$ y ya.\n\n$$\\frac{1}{2}$$\n\nCuesta $5-$10 o `$x$`.");
        assert_eq!(outline(&d), [" Si p₁, p₂ y x ∈ ℤ, entonces \nx² = 4\ny ya.", " 1/2", " Cuesta $5-$10 o $x$."]);
        assert!(d.formulas && !doc("$5 y $10").formulas);
    }

    #[test]
    fn arriving_little_by_little_ends_the_same() {
        for step in [1, 3, 7] {
            let mut d = Doc::default();
            let ends: Vec<usize> = SAMPLE.char_indices().map(|c| c.0).skip(1).step_by(step).chain([SAMPLE.len()]).collect();
            for end in ends {
                d.follow(&SAMPLE[..end]);
            }
            let whole = doc(SAMPLE);
            assert_eq!(outline(&d), outline(&whole), "by {step}");
            assert!(d.blocks.iter().zip(&whole.blocks).all(|(a, b)| a.kind == b.kind));
            assert_eq!((d.links, d.codes), (whole.links, whole.codes));
        }
    }

    #[test]
    fn what_does_not_change_keeps_its_height() {
        let code = |n: usize| format!("Hi\n\n```\n{}", (0..n).map(|i| format!("line {i}\n")).collect::<String>());
        let mut d = doc(&code(60));
        assert_eq!(d.blocks.len(), 4, "a paragraph and three parts of code");
        d.blocks.iter_mut().for_each(|b| b.height = 9.0);
        d.follow(&code(61));
        let heights: Vec<f32> = d.blocks.iter().map(|b| b.height).collect();
        assert_eq!(heights, [9.0, 9.0, 9.0, 0.0]);
        assert_eq!(d.codes[0].lines().count(), 61);
    }
}
