//! A chat as a file to keep or to give to someone: a web page, which opens anywhere as it was seen, or Markdown, which is
//! what the model writes. It has the questions and the replies; the thinking stays out.

use crate::history::Saved;
use crate::i18n::{t, Lang};
use crate::math;
use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};
use std::path::Path;

pub struct Chat {
    pub title: String,
    /// "2026-12-14 13:07:20"
    pub at: String,
    pub model: String,
    pub messages: Vec<Saved>,
    pub lang: Lang,
}

/// Writes it with the format its name asks for.
pub fn write(path: &Path, chat: &Chat) -> std::io::Result<()> {
    let page = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    std::fs::write(path, if page { chat.page() } else { chat.markdown() })
}

/// The title as the name of a file.
pub fn file_name(title: &str) -> String {
    let clean: String = title.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let words: Vec<&str> = clean.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(60).collect();
    let name = short.trim_matches(|c| c == ' ' || c == '.');
    if name.is_empty() { "chat".into() } else { name.into() }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A link that only opens a page or writes a mail.
fn safe(url: CowStr) -> CowStr {
    let url_low = url.to_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|s| url_low.starts_with(s)) { url } else { "".into() }
}

fn reply_to_html(text: &str) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_MATH;
    let events = Parser::new_ext(text, options).map(|e| match e {
        // what the model writes is never a part of the page itself; nor is an image fetched from somewhere
        Event::InlineHtml(tag) if tag.to_lowercase().starts_with("<br") => Event::HardBreak,
        Event::Html(x) | Event::InlineHtml(x) => Event::Text(x),
        Event::SoftBreak => Event::HardBreak,
        // "$5-$10" is money (see `markdown.rs`)
        Event::InlineMath(x) if x.chars().all(|c| !c.is_alphabetic() && !matches!(c, '\\' | '^' | '_' | '=')) => Event::Text(format!("${x}$").into()),
        Event::InlineMath(x) | Event::DisplayMath(x) => Event::Text(math::plain(&x).into()),
        Event::Start(Tag::Link { link_type, dest_url, title, id } | Tag::Image { link_type, dest_url, title, id }) => {
            Event::Start(Tag::Link { link_type, dest_url: safe(dest_url), title, id })
        }
        Event::End(TagEnd::Image) => Event::End(TagEnd::Link),
        e => e,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

impl Chat {
    /// Who wrote a message.
    fn who<'a>(&'a self, m: &'a Saved) -> &'a str {
        match (m.mine, m.model.trim_end_matches(".basalt")) {
            (true, _) => t(self.lang, "export_you"),
            (_, "") if self.model.is_empty() => "Magma",
            (_, "") => &self.model,
            (_, model) => model,
        }
    }

    /// The files that went with a question, or those that a reply changed.
    fn files(&self, m: &Saved) -> Option<String> {
        let mut names: Vec<&str> = m.files.iter().map(|f| f.name.as_str()).collect();
        for s in m.steps.iter().filter(|s| s.change.is_some() && !s.undone) {
            if !names.contains(&s.path.as_str()) {
                names.push(&s.path);
            }
        }
        let key = if m.mine { "export_files" } else { "export_changed" };
        (!names.is_empty()).then(|| format!("{}: {}", t(self.lang, key), names.join(", ")))
    }

    fn date(&self) -> &str {
        self.at.get(..16).unwrap_or(&self.at)
    }

    pub fn markdown(&self) -> String {
        let mut out = format!("# {}\n\n{} · Magma\n", self.title, self.date());
        for m in &self.messages {
            out += &format!("\n---\n\n**{}**\n\n", self.who(m));
            if let Some(files) = self.files(m) {
                out += &format!("*{files}*\n\n");
            }
            out += m.text.trim();
            out.push('\n');
        }
        out
    }

    pub fn page(&self) -> String {
        let mut body = String::new();
        for m in &self.messages {
            let class = if m.mine { "mine" } else { "reply" };
            body += &format!("<section class=\"{class}\">\n<p class=\"who\">{}</p>\n", escape(self.who(m)));
            if let Some(files) = self.files(m) {
                body += &format!("<p class=\"files\">{}</p>\n", escape(&files));
            }
            // a question is shown as it was written
            body += &if m.mine { format!("<p class=\"text\">{}</p>\n", escape(m.text.trim())) } else { reply_to_html(&m.text) };
            body += "</section>\n";
        }
        let lang = if self.lang == Lang::Es { "es" } else { "en" };
        let title = escape(&self.title);
        format!(
            "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<header>\n<h1>{title}</h1>\n<p>{} · Magma</p>\n</header>\n{body}</body>\n</html>\n",
            escape(self.date())
        )
    }
}

/// Dark or light as the system of who reads it, and light on paper.
const STYLE: &str = "
:root{color-scheme:light dark;--bg:#f8f2e6;--fg:#29231b;--dim:#74695a;--rule:#cdbd9f;--code:#ece2cf;--accent:#b8450f}
@media (prefers-color-scheme:dark){:root{--bg:#0e1114;--fg:#e9ecee;--dim:#9aa4ad;--rule:#28313a;--code:#171c21;--accent:#ff7a3d}}
@media print{:root{--bg:#fff;--fg:#111;--dim:#555;--rule:#ccc;--code:#f3f3f3;--accent:#b8450f}}
body{max-width:46rem;margin:0 auto;padding:2rem 1.2rem 4rem;background:var(--bg);color:var(--fg);font:16px/1.6 'Segoe UI',system-ui,sans-serif;overflow-wrap:anywhere}
header{border-bottom:1px solid var(--rule);margin-bottom:1.5rem}h1{font-size:1.6rem;line-height:1.3;margin:0}header p,.who,.files{color:var(--dim);font-size:.85rem}
section{margin:0 0 1.8rem}.who{margin:0 0 .3rem;font-weight:600}.files{margin:.2rem 0}
.mine{border-left:3px solid var(--accent);padding-left:1rem}.mine .text{white-space:pre-wrap;font-weight:600;margin:0}
a{color:var(--accent)}pre,code{background:var(--code);border-radius:6px;font:.88em/1.5 Consolas,ui-monospace,monospace}code{padding:.1em .3em}
pre{padding:.9rem 1rem;overflow-x:auto;overflow-wrap:normal}pre code{padding:0;font-size:1em}
table{border-collapse:collapse;display:block;overflow-x:auto}th,td{border:1px solid var(--rule);padding:.35rem .7rem;text-align:left}
blockquote{margin:0;padding-left:1rem;border-left:3px solid var(--rule);color:var(--dim)}hr{border:0;border-top:1px solid var(--rule)}
";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::{Attached, Kind};

    fn chat(question: &str, reply: &str) -> Chat {
        let file = Attached { path: "C:/secret/budget.pdf".into(), name: "budget.pdf".into(), size: 1, kind: Kind::Document };
        let mine = Saved { mine: true, text: question.into(), files: vec![file], ..Default::default() };
        let reply = Saved { text: reply.into(), thoughts: "hidden thinking".into(), model: "Qwen4".into(), ..Default::default() };
        Chat { title: "A <title>".into(), at: "2026-12-14 13:07:20".into(), model: "Other".into(), messages: vec![mine, reply], lang: Lang::En }
    }

    #[test]
    fn both_formats() {
        let c = chat("1 < 2?\nyes", "**Yes**:\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nlet x = 1 < 2;\n```\n\nIt is $x^2$, and costs $5-$10.");
        let md = c.markdown();
        assert!(md.starts_with("# A <title>\n\n2026-12-14 13:07 · Magma\n"));
        assert!(md.contains("**You**\n\n*Files: budget.pdf*\n\n1 < 2?\nyes") && md.contains("**Qwen4**\n\n**Yes**:"));
        let page = c.page();
        assert!(page.contains("<title>A &lt;title&gt;</title>") && page.contains("1 &lt; 2?\nyes"));
        assert!(page.contains("<strong>Yes</strong>") && page.contains("<td>1</td>") && page.contains("let x = 1 &lt; 2;"));
        assert!(page.contains("x²") && page.contains("$5-$10"));
        for text in [md, page] {
            assert!(!text.contains("hidden thinking") && !text.contains("secret"), "only what was said");
        }
    }

    #[test]
    fn a_reply_cannot_change_the_page() {
        let page = chat("<script>a()</script>", "<script>b()</script>\n\nHi <img src=x onerror=c()> [x](javascript:d()) ![y](file:///e)").page();
        assert!(!page.contains("<script") && !page.contains("<img") && !page.contains("javascript:") && !page.contains("file:///"), "{page}");
    }

    #[test]
    fn names_of_files() {
        assert_eq!(file_name("¿Por qué: a/b?  Sí."), "¿Por qué a b Sí");
        assert_eq!((file_name("..."), file_name("")), ("chat".into(), "chat".into()));
        assert_eq!(file_name(&"a".repeat(100)).len(), 60);
    }
}
