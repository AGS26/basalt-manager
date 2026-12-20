//! A chat as a file to keep or to give to someone: a web page, which opens anywhere as it was seen, or Markdown, which is
//! what the model writes. It has the questions and the replies; the thinking stays out. Both can be read back: the page
//! carries the messages as data that is not shown, and the Markdown, comments that say where each one begins.

use crate::history::Saved;
use crate::i18n::{t, Lang};
use crate::math;
use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub struct Chat {
    pub title: String,
    /// "2026-12-14 13:07:20"
    pub at: String,
    pub model: String,
    /// Tokens of the context it takes.
    pub used: u64,
    pub messages: Vec<Saved>,
    pub lang: Lang,
}

/// What can be read back.
#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Portable {
    pub used: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Line>,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Line {
    pub mine: bool,
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
}

const DATA: (&str, &str) = ("<script type=\"application/json\" id=\"magma-chat\">", "</script>");
const HEADER: &str = "<!-- magma-markdown ";
const PREFIX: &str = "<!-- magma";
const SUFFIX: &str = " -->";
/// More than any chat, so that a wrong file does not fill the memory.
const MAX_SIZE: u64 = 64 << 20;

/// The chat of a file written by `write`, and the context it took. None if it is not one.
pub fn read(path: &Path) -> Option<(Vec<Saved>, u64)> {
    if std::fs::metadata(path).ok()?.len() > MAX_SIZE {
        return None;
    }
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).replace("\r\n", "\n");
    let chat = parse(&text)?;
    let saved = |l: Line| Saved { mine: l.mine, text: l.text, model: l.model, ..Default::default() };
    Some((chat.messages.into_iter().map(saved).collect(), chat.used))
}

fn parse(text: &str) -> Option<Portable> {
    let mut chat = if let Some(header) = text.strip_prefix(HEADER) {
        let (id, body) = header.split_once('\n')?;
        let id = id.strip_suffix(SUFFIX)?.parse::<usize>().ok()?;
        from_markdown(body, &format!("{PREFIX}-{id}"))
    } else if let Some((_, rest)) = text.split_once(DATA.0).filter(|_| !text.starts_with("# ")) {
        serde_json::from_str(rest.split_once(DATA.1)?.0).ok()?
    } else {
        from_markdown(text, PREFIX)
    };
    chat.messages.retain(|m| !m.text.trim().is_empty());
    chat.messages.iter().any(|m| m.mine).then_some(chat)
}

fn from_markdown(text: &str, prefix: &str) -> Portable {
    let question = format!("{prefix}: question{SUFFIX}");
    let reply = format!("{prefix}: reply{SUFFIX}");
    let footer = format!("{prefix}-chat ");
    let mut chat = Portable::default();
    let mut body: Vec<&str> = vec![];
    let close = |chat: &mut Portable, body: &mut Vec<&str>| {
        let Some(m) = chat.messages.last_mut() else { return body.clear() };
        let who = body.first().map_or("", |l| l.trim().trim_matches('*'));
        let all = body.get(1..).unwrap_or_default().join("\n");
        let all = all.trim();
        // (the line between two messages)
        m.text = all.strip_suffix("---").filter(|t| t.ends_with("\n\n")).unwrap_or(all).trim().to_string();
        m.model = if m.mine { String::new() } else { who.to_string() };
        body.clear();
    };
    for line in text.lines() {
        let mark = line.trim_end();
        if mark == question || mark == reply {
            close(&mut chat, &mut body);
            chat.messages.push(Line { mine: mark == question, ..Default::default() });
        } else if let Some(end) = mark.strip_prefix(&footer).and_then(|x| x.strip_suffix(SUFFIX)) {
            chat.used = serde_json::from_str::<Portable>(end).unwrap_or_default().used;
            break;
        } else {
            body.push(line);
        }
    }
    close(&mut chat, &mut body);
    chat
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

    // Keep the original format unless a literal comment could be mistaken for a marker.
    // A quoted export may already use numbered markers.
    fn marker_id(&self, title: &str) -> Option<usize> {
        let mut used = std::collections::HashSet::new();
        let mut needs_id = false;
        let mut check = |text: &str| {
            for rest in text.lines().filter_map(|line| line.strip_prefix(PREFIX)) {
                needs_id = true;
                if let Some(id) = rest.strip_prefix('-').and_then(|s| s.split([':', '-']).next()?.parse::<usize>().ok()) {
                    used.insert(id);
                }
            }
        };
        check(title);
        for m in &self.messages {
            check(self.who(m));
            check(&self.files(m).unwrap_or_default());
            check(m.text.trim());
        }
        if needs_id { (0..).find(|n| !used.contains(n)) } else { None }
    }

    pub fn markdown(&self) -> String {
        let title = format!("# {}\n\n{} · Magma\n", self.title, self.date());
        let (mut out, prefix) = if let Some(id) = self.marker_id(&title) {
            (format!("{HEADER}{id}{SUFFIX}\n{title}"), format!("{PREFIX}-{id}"))
        } else {
            (title, PREFIX.to_owned())
        };
        for m in &self.messages {
            let role = if m.mine { "question" } else { "reply" };
            out += &format!("\n---\n\n{prefix}: {role}{SUFFIX}\n**{}**\n\n", self.who(m));
            if let Some(files) = self.files(m) {
                out += &format!("*{files}*\n\n");
            }
            out += m.text.trim();
            out.push('\n');
        }
        out + &format!("\n{prefix}-chat {}{SUFFIX}\n", self.data(false))
    }

    /// The chat to read it back, as JSON that cannot close what it is inside of. The files of a message are only a line of
    /// its text: they may not be in the other computer.
    fn data(&self, whole: bool) -> String {
        let line = |m: &Saved| {
            let files = self.files(m).map(|f| format!("*{f}*\n\n")).unwrap_or_default();
            Line { mine: m.mine, text: files + m.text.trim(), model: if m.mine { String::new() } else { self.who(m).into() } }
        };
        let messages = if whole { self.messages.iter().map(line).collect() } else { vec![] };
        let json = serde_json::to_string(&Portable { used: self.used, messages }).unwrap_or_default();
        json.replace('<', "\\u003c").replace('>', "\\u003e")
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
             <title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<header>\n<h1>{title}</h1>\n<p>{} · Magma</p>\n</header>\n{body}{}{}{}\n</body>\n</html>\n",
            escape(self.date()),
            DATA.0,
            self.data(true),
            DATA.1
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
        Chat { title: "A <title>".into(), at: "2026-12-14 13:07:20".into(), model: "Other".into(), used: 1234, messages: vec![mine, reply], lang: Lang::En }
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
        assert_eq!(page.matches("<script").count(), 1, "the data of the chat");
        assert_eq!(page.matches("</script").count(), 1);
        let page = page.split_once(DATA.0).unwrap().0;
        assert!( !page.contains("<img") && !page.contains("javascript:") && !page.contains("file:///"), "{page}");
    }

    #[test]
    fn markdown_keeps_literal_markers() {
        let markers = "<!-- magma: question -->\n<!-- magma: reply -->  \n<!-- magma-chat {\"used\":99} -->";
        let question = format!("Before\n{markers}\nAfter");
        let reply = format!("```html\n{markers}\n```\nStill here");
        let mut c = chat(&question, &reply);
        c.messages.push(Saved { mine: true, text: "Next".into(), ..Default::default() });
        assert!(c.markdown().contains(&reply));
        assert_eq!(parse(&c.markdown()), parse(&c.page()));
        c.messages[1].text = c.markdown();
        assert_eq!(parse(&c.markdown()), parse(&c.page()));
        let c = chat("Script?", &format!("{}{{}}{}", DATA.0, DATA.1));
        assert_eq!(parse(&c.markdown()), parse(&c.page()));
    }

    #[test]
    fn legacy_markdown() {
        let md = "# Title\n\n<!-- magma: question -->\n**You**\n\nHi\n\n---\n\n<!-- magma: reply -->\n**Model**\n\nHello\n\n<!-- magma-chat {\"used\":42} -->";
        let chat = parse(md).unwrap();
        assert_eq!((chat.used, chat.messages.len()), (42, 2));
        assert_eq!(chat.messages[0].text, "Hi");
        assert_eq!(chat.messages[1].text, "Hello");
    }

    #[test]
    fn back_from_a_file() {
        let dir = std::env::temp_dir().join(format!("magma-test-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let reply = "**Yes** </script> -->\n\n---\n\nand `<b>`\n\n---";
        let mut c = chat("1 < 2?\n\n# not a title", reply);
        c.messages.push(Saved { mine: true, text: "¿Más?".into(), ..Default::default() });
        for name in ["a.html", "a.md"] {
            let path = dir.join(name);
            write(&path, &c).unwrap();
            // (another program may have changed the ends of the lines)
            std::fs::write(&path, std::fs::read_to_string(&path).unwrap().replace('\n', "\r\n")).unwrap();
            let (back, used) = read(&path).unwrap();
            assert_eq!((back.len(), used), (3, 1234), "{name}");
            assert_eq!((back[0].mine, back[0].text.as_str()), (true, "*Files: budget.pdf*\n\n1 < 2?\n\n# not a title"));
            assert_eq!((back[1].mine, back[1].model.as_str(), back[1].text.as_str()), (false, "Qwen4", reply), "{name}");
            assert_eq!((back[2].mine, back[2].text.as_str()), (true, "¿Más?"));
            assert!(back.iter().all(|m| m.files.is_empty() && m.thoughts.is_empty()));
        }
        for text in ["", "# Notes\n\nhello", "<html></html>", "<script type=\"application/json\" id=\"magma-chat\">{", "<!-- magma: reply -->\n**x**\n\nalone"] {
            std::fs::write(dir.join("b.md"), text).unwrap();
            assert!(read(&dir.join("b.md")).is_none(), "{text}");
        }
        assert!(read(&dir.join("missing.md")).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_of_files() {
        assert_eq!(file_name("¿Por qué: a/b?  Sí."), "¿Por qué a b Sí");
        assert_eq!((file_name("..."), file_name("")), ("chat".into(), "chat".into()));
        assert_eq!(file_name(&"a".repeat(100)).len(), 60);
    }
}
