//! Formulas in LaTeX as plain text with symbols: "\sqrt{2} \notin \mathbb{Q}" is "√2 ∉ ℚ". Not a typesetter: fractions go in
//! a line, and what is not known is left readable.

pub fn plain(latex: &str) -> String {
    let mut r = Reader { rest: latex, out: String::new() };
    r.read(None);
    // one space where there were several, none at the ends of a line
    let lines = r.out.split('\n').map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
    lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

struct Reader<'a> {
    rest: &'a str,
    out: String,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    /// Until `end`, which is left behind.
    fn read(&mut self, end: Option<char>) {
        while let Some(c) = self.next() {
            match c {
                c if Some(c) == end => return,
                '\\' => self.command(),
                '{' => self.read(Some('}')),
                '^' | '_' => {
                    let what = self.argument();
                    self.out.push_str(&script(&what, c == '^'));
                }
                '&' | '~' => self.out.push(' '),
                '\'' => self.out.push('′'),
                '}' => {}
                // spaces mean nothing here, except to tell two words apart
                c if c.is_whitespace() => self.out.push(' '),
                c => self.out.push(c),
            }
        }
    }

    /// What comes next, a letter or a group, already as text.
    fn argument(&mut self) -> String {
        self.rest = self.rest.trim_start();
        let mut inner = Reader { rest: self.rest, out: String::new() };
        match inner.next() {
            Some('{') => inner.read(Some('}')),
            Some('\\') => inner.command(),
            Some(c) => inner.out.push(c),
            None => {}
        }
        self.rest = inner.rest;
        inner.out.trim().to_string()
    }

    /// "[...]" if it is there.
    fn option(&mut self) -> Option<String> {
        let rest = self.rest.strip_prefix('[')?;
        let end = rest.find(']')?;
        self.rest = &rest[end + 1..];
        Some(plain(&rest[..end]))
    }

    fn command(&mut self) {
        let len = self.rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(self.rest.len());
        if len == 0 {
            match self.next() {
                Some('\\') => self.out.push('\n'),
                Some(',' | ';' | ':' | ' ') => self.out.push(' '),
                Some('!') | None => {}
                Some('|') => self.out.push('‖'),
                Some(c) => self.out.push(c), // \{ \} \% \$ \# \_ \&
            }
            return;
        }
        let name = &self.rest[..len];
        self.rest = &self.rest[len..];
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let (a, b) = (self.argument(), self.argument());
                self.out.push_str(&format!("{}/{}", over(&a), grouped(&b)));
            }
            "sqrt" => {
                let root = match self.option().as_deref() {
                    None | Some("2") => "√".into(),
                    Some("3") => "∛".into(),
                    Some("4") => "∜".into(),
                    Some(n) => format!("{}√", script(n, true)),
                };
                let of = self.argument();
                self.out.push_str(&format!("{root}{}", grouped(&of)));
            }
            "binom" | "dbinom" | "tbinom" => {
                let (a, b) = (self.argument(), self.argument());
                self.out.push_str(&format!("C({a}, {b})"));
            }
            "pmod" => {
                let n = self.argument();
                self.out.push_str(&format!(" (mod {n})"));
            }
            "mathbb" => {
                let letters = self.argument();
                self.out.extend(letters.chars().map(double));
            }
            "not" => {
                let what = self.argument();
                let no = NOT.iter().find(|n| n.0 == what).map(|n| n.1.to_string());
                self.out.push_str(&no.unwrap_or_else(|| format!("¬{what}")));
            }
            "begin" | "end" => {
                let what = self.argument();
                if what.starts_with("array") || what == "tabular" {
                    self.argument(); // its columns
                }
                self.out.push('\n');
            }
            "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" => {
                self.rest = self.rest.strip_prefix('.').unwrap_or(self.rest); // an invisible one
            }
            "displaystyle" | "textstyle" | "limits" | "nolimits" | "hline" | "label" | "tag" | "nonumber" | "notag" => {}
            "quad" | "qquad" => self.out.push_str("  "),
            // what only changes how it looks: the text inside
            "text" | "textbf" | "textit" | "textrm" | "mbox" | "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathcal" | "mathfrak" | "boldsymbol" | "bm"
            | "operatorname" | "boxed" | "underbrace" | "overbrace" | "underline" | "overline" | "bar" | "hat" | "tilde" | "vec" | "widehat"
            | "widetilde" | "dot" | "ddot" | "cancel" => {
                let raw = matches!(name, "text" | "textbf" | "textit" | "textrm" | "mbox").then(|| self.raw_group()).flatten();
                let inside = raw.unwrap_or_else(|| self.argument());
                self.out.push_str(&inside);
                if matches!(name, "underbrace" | "overbrace") {
                    let rest = self.rest.trim_start();
                    if rest.starts_with(['_', '^']) {
                        self.rest = &rest[1..];
                        let note = self.argument();
                        self.out.push_str(&format!(" [{note}] "));
                    }
                }
            }
            _ => match SYMBOLS.iter().find(|s| s.0 == name) {
                // relations and operators breathe; a letter does not
                Some((_, s)) if SPACED.contains(s) => self.out.push_str(&format!(" {s} ")),
                Some((_, s)) => {
                    self.out.push_str(s);
                    if s.chars().all(|c| c.is_alphabetic() || "…⋯·∀∃∄∇∂¬∠".contains(c)) {
                        self.rest = self.rest.trim_start(); // the space only ends the name
                    }
                }
                // "\sin x", and what is not known
                None => {
                    if self.out.ends_with(|c: char| c.is_alphanumeric()) {
                        self.out.push(' ');
                    }
                    self.out.push_str(name);
                    self.rest = self.rest.trim_start();
                    if self.rest.starts_with(|c: char| c == '\\' || c.is_alphanumeric()) {
                        self.out.push(' ');
                    }
                }
            },
        }
    }

    /// "{...}" as it is, with its spaces.
    fn raw_group(&mut self) -> Option<String> {
        let rest = self.rest.strip_prefix('{')?;
        let end = rest.find('}').filter(|e| !rest[..*e].contains(['\\', '$', '{']))?;
        self.rest = &rest[end + 1..];
        Some(rest[..end].to_string())
    }
}

/// The top of a fraction: a product needs no parentheses, "n(n+1)/2".
fn over(text: &str) -> String {
    let mut depth = 0;
    let sum = text.chars().any(|c| {
        depth += (c == '(') as i32 - (c == ')') as i32;
        depth == 0 && matches!(c, ' ' | '+' | '-' | '/' | ',')
    });
    if sum { format!("({text})") } else { text.to_string() }
}

/// With parentheses if it is more than a thing: "(a + b)/2".
fn grouped(text: &str) -> String {
    let closed = text.starts_with('(') && text.ends_with(')') && text.matches('(').count() == 1;
    let one = text.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | ',' | '′' | '√' | 'π') || SUPER.contains(c) || SUB.contains(c));
    if one || closed {
        text.to_string()
    } else {
        format!("({text})")
    }
}

// (in the same order as the letters they come from)
const PLAIN_SUPER: &str = "0123456789+-−=()abcdefghijklmnoprstuvwxyz";
const SUPER: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻ";
const PLAIN_SUB: &str = "0123456789+-−=()aehijklmnoprstuvx";
const SUB: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ";

/// An exponent or an index: small letters if all of it has them, or "^(...)".
fn script(text: &str, up: bool) -> String {
    let tight: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if up && matches!(tight.as_str(), "∘" | "°") {
        return "°".into();
    }
    if tight.chars().all(|c| matches!(c, '′' | '*')) {
        return tight;
    }
    let (from, to) = if up { (PLAIN_SUPER, SUPER) } else { (PLAIN_SUB, SUB) };
    let small: Option<String> = tight.chars().map(|c| from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i))).collect();
    match small {
        Some(s) => s,
        None => format!("{}{}", if up { '^' } else { '_' }, if text.chars().count() == 1 { text.to_string() } else { format!("({text})") }),
    }
}

/// ℝ and the like.
fn double(c: char) -> char {
    match c {
        'C' => 'ℂ',
        'H' => 'ℍ',
        'N' => 'ℕ',
        'P' => 'ℙ',
        'Q' => 'ℚ',
        'R' => 'ℝ',
        'Z' => 'ℤ',
        c => c,
    }
}

/// What \not makes of what follows.
const NOT: &[(&str, &str)] = &[
    ("=", " ≠ "), ("≡", " ≢ "), ("∈", " ∉ "), ("⊂", " ⊄ "), ("⊆", " ⊈ "), ("∣", " ∤ "), ("∃", "∄"), ("<", " ≮ "), (">", " ≯ "), ("≈", " ≉ "), ("∼", " ≁ "),
];

const SPACED: &[&str] = &[
    "≤", "≥", "≠", "≈", "≡", "≢", "≅", "∼", "≃", "∝", "≪", "≫", "∈", "∉", "∋", "⊂", "⊃", "⊆", "⊇", "⊄", "∪", "∩", "∖", "→", "←", "↔", "⇒", "⇐", "⇔", "↦", "⟶", "⟹",
    "⟺", "×", "÷", "±", "∓", "⊕", "⊗", "∧", "∨", "⊢", "⊨", "⊥", "∥", "∣", "∤", "mod", ":=", "∴", "∵", "≺", "≻", "▷", "⟵", "⟸",
];

#[rustfmt::skip]
const SYMBOLS: &[(&str, &str)] = &[
    // Greek
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"),
    ("vartheta", "ϑ"), ("iota", "ι"), ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("varpi", "ϖ"), ("rho", "ρ"),
    ("varrho", "ϱ"), ("sigma", "σ"), ("varsigma", "ς"), ("tau", "τ"), ("upsilon", "υ"), ("phi", "φ"), ("varphi", "φ"), ("chi", "χ"), ("psi", "ψ"),
    ("omega", "ω"), ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Upsilon", "Υ"),
    ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
    // relations
    ("le", "≤"), ("leq", "≤"), ("leqslant", "≤"), ("ge", "≥"), ("geq", "≥"), ("geqslant", "≥"), ("ne", "≠"), ("neq", "≠"), ("approx", "≈"),
    ("equiv", "≡"), ("cong", "≅"), ("sim", "∼"), ("simeq", "≃"), ("propto", "∝"), ("ll", "≪"), ("gg", "≫"), ("in", "∈"), ("notin", "∉"), ("ni", "∋"),
    ("subset", "⊂"), ("supset", "⊃"), ("subseteq", "⊆"), ("supseteq", "⊇"), ("mid", "∣"), ("nmid", "∤"), ("parallel", "∥"), ("perp", "⊥"),
    ("coloneqq", ":="), ("prec", "≺"), ("succ", "≻"), ("vdash", "⊢"), ("models", "⊨"), ("lt", "<"), ("gt", ">"),
    // arrows
    ("to", "→"), ("rightarrow", "→"), ("longrightarrow", "⟶"), ("leftarrow", "←"), ("gets", "←"), ("longleftarrow", "⟵"), ("leftrightarrow", "↔"),
    ("Rightarrow", "⇒"), ("implies", "⟹"), ("Longrightarrow", "⟹"), ("Leftarrow", "⇐"), ("impliedby", "⟸"), ("Leftrightarrow", "⇔"), ("iff", "⟺"),
    ("Longleftrightarrow", "⟺"), ("mapsto", "↦"), ("uparrow", "↑"), ("downarrow", "↓"),
    // operators
    ("times", "×"), ("div", "÷"), ("cdot", "·"), ("pm", "±"), ("mp", "∓"), ("ast", "*"), ("star", "⋆"), ("circ", "∘"), ("bullet", "•"), ("oplus", "⊕"),
    ("otimes", "⊗"), ("cup", "∪"), ("cap", "∩"), ("setminus", "∖"), ("land", "∧"), ("wedge", "∧"), ("lor", "∨"), ("vee", "∨"), ("neg", "¬"),
    ("lnot", "¬"), ("bmod", "mod"), ("sum", "∑"), ("prod", "∏"), ("int", "∫"), ("iint", "∬"), ("iiint", "∭"), ("oint", "∮"), ("bigcup", "⋃"),
    ("bigcap", "⋂"), ("partial", "∂"), ("nabla", "∇"),
    // the rest
    ("infty", "∞"), ("forall", "∀"), ("exists", "∃"), ("nexists", "∄"), ("emptyset", "∅"), ("varnothing", "∅"), ("therefore", "∴"), ("because", "∵"),
    ("ldots", "…"), ("dots", "…"), ("dotsc", "…"), ("dotsb", "⋯"), ("cdots", "⋯"), ("vdots", "⋮"), ("ddots", "⋱"), ("hbar", "ℏ"), ("ell", "ℓ"),
    ("Re", "Re"), ("Im", "Im"), ("aleph", "ℵ"), ("angle", "∠"), ("triangle", "△"), ("square", "□"), ("blacksquare", "■"), ("qed", "■"), ("degree", "°"),
    ("prime", "′"), ("langle", "⟨"), ("rangle", "⟩"), ("lfloor", "⌊"), ("rfloor", "⌋"), ("lceil", "⌈"), ("rceil", "⌉"), ("lvert", "|"), ("rvert", "|"),
    ("vert", "|"), ("lVert", "‖"), ("rVert", "‖"), ("Vert", "‖"), ("lbrace", "{"), ("rbrace", "}"), ("checkmark", "✓"),
];

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn small_letters_match() {
        use super::*;
        assert_eq!((PLAIN_SUPER.chars().count(), PLAIN_SUB.chars().count()), (SUPER.chars().count(), SUB.chars().count()));
    }

    #[test]
    fn formulas_as_text() {
        for (latex, text) in [
            (r"\sqrt{2} \notin \mathbb{Q}", "√2 ∉ ℚ"),
            (r"p \equiv 3 \pmod 4", "p ≡ 3 (mod 4)"),
            (r"p_1,\dots,p_n", "p₁,…,pₙ"),
            (r"\frac{p}{q}", "p/q"),
            (r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", "x = (-b ± √(b² - 4ac))/2a"),
            (r"N = 4p_1p_2\cdots p_n - 1", "N = 4p₁p₂⋯pₙ - 1"),
            (r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}", "∑ᵢ₌₁ⁿ i = n(n+1)/2"),
            (r"\lim_{x \to 0} \frac{\sin x}{x} = 1", "lim_(x → 0) (sin x)/x = 1"),
            (r"\int_0^\infty e^{-x^2}\,dx", "∫₀^∞ e^(-x²) dx"),
            (r"(-1)^{(p-1)/2}\equiv 1", "(-1)^((p-1)/2) ≡ 1"),
            (r"\left(\frac{a}{b}\right)^{2}", "(a/b)²"),
            (r"x \not\equiv 1", "x ≢ 1"),
            (r"2\underbrace{(2k^2+2k)}_{\in\,\mathbb{Z}} + 1", "2(2k²+2k) [∈ ℤ] + 1"),
            (r"\text{si } n \text{ es par}", "si n es par"),
            (r"\begin{cases} 1 & x > 0 \\ 0 & x \le 0 \end{cases}", "1 x > 0\n0 x ≤ 0"),
            (r"90^\circ", "90°"),
            (r"\{1, 2\} \subseteq A", "{1, 2} ⊆ A"),
            (r"a' + \sqrt[3]{x+1}", "a′ + ∛(x+1)"),
            (r"\log_2 n, \unknown{x}", "log₂ n, unknownx"),
            // it may still be arriving
            (r"\frac{a", "a/"),
            (r"x^", "x"),
            ("\\", ""),
        ] {
            assert_eq!(plain(latex), text, "{latex}");
        }
    }
}
