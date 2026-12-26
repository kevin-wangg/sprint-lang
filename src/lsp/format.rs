//! Rust-style (`rustfmt`) code formatter for Sprint, exposed via LSP
//! `textDocument/formatting`.
//!
//! Uses a lossless token+trivia scanner so comments, docstrings, strings,
//! f-strings, char literals, and numeric literals are always preserved
//! verbatim while indentation, blank lines, and horizontal spacing follow the
//! Rust Style Guide.

#[derive(Debug, Clone, Copy)]
pub struct FormatOptions {
    pub tab_size: usize,
    pub insert_spaces: bool,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            tab_size: 4,
            insert_spaces: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokKind {
    Ident,
    Keyword,
    Literal,
    LineComment,
    BlockComment,
    Newline,

    // Delimiters
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,

    // Punctuation
    Comma,
    Colon,
    Semi,
    Dot,
    QuestionDot,
    Question,
    At,
    Arrow,
    Range, // .. or ..=

    // Operators (refined by classify_tokens)
    Assign,   // =, +=, -=, *=, /=, %=
    BinOp,    // +, /, %, ==, !=, <=, >=, &&, ||, <<, >>, ??, binary -, *, &, |, ^, <, >
    UnaryOp,  // !, ~, unary -, *, &, ^ (after `[`)
    PostBang, // postfix `!` unwrap
    GenLt,    // generic `<`
    GenGt,    // generic `>`
    LamOpen,  // lambda opening `|`
    LamClose, // lambda closing `|`
    LamEmpty, // 0-arg lambda `||`
}

#[derive(Debug, Clone)]
struct Tok {
    kind: TokKind,
    text: String,
}

const KEYWORDS: &[&str] = &[
    "fn", "return", "if", "else", "for", "in", "while", "break", "continue", "val", "true",
    "false", "as", "struct", "null", "stress", "assert", "mut", "move",
];

fn is_keyword(s: &str) -> bool {
    KEYWORDS.contains(&s)
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Scan source into lossless tokens. Returns `None` on unterminated strings,
/// char literals, or block comments so we never mangle incomplete code.
fn scan(src: &str) -> Option<Vec<Tok>> {
    let b = src.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut out = Vec::with_capacity(src.len() / 4 + 8);

    while i < n {
        match b[i] {
            b' ' | b'\t' | b'\r' => {
                i += 1;
            }
            b'\n' => {
                out.push(Tok {
                    kind: TokKind::Newline,
                    text: "\n".into(),
                });
                i += 1;
            }
            b'/' if i + 1 < n && b[i + 1] == b'/' => {
                let start = i;
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
                let text = src[start..i].trim_end_matches([' ', '\t', '\r']).to_string();
                out.push(Tok {
                    kind: TokKind::LineComment,
                    text,
                });
            }
            b'/' if i + 1 < n && b[i + 1] == b'*' => {
                let start = i;
                i += 2;
                let mut depth = 1usize;
                while i < n && depth > 0 {
                    if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if i + 1 < n && b[i] == b'*' && b[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if depth > 0 {
                    return None;
                }
                out.push(Tok {
                    kind: TokKind::BlockComment,
                    text: src[start..i].to_string(),
                });
            }
            b'f' if i + 1 < n && b[i + 1] == b'"' => {
                let start = i;
                i = scan_fstring(b, i + 2)?;
                out.push(Tok {
                    kind: TokKind::Literal,
                    text: src[start..i].to_string(),
                });
            }
            b'"' => {
                let start = i;
                i = scan_quoted(b, i + 1, b'"')?;
                out.push(Tok {
                    kind: TokKind::Literal,
                    text: src[start..i].to_string(),
                });
            }
            b'\'' => {
                let start = i;
                i = scan_quoted(b, i + 1, b'\'')?;
                out.push(Tok {
                    kind: TokKind::Literal,
                    text: src[start..i].to_string(),
                });
            }
            c if c.is_ascii_digit() => {
                let start = i;
                if c == b'0' && i + 1 < n && matches!(b[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
                {
                    i += 2;
                    while i < n && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                        i += 1;
                    }
                } else {
                    while i < n && (b[i].is_ascii_digit() || b[i] == b'_') {
                        i += 1;
                    }
                    // Float fractional part (avoid eating `0..n`)
                    if i + 1 < n && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                        i += 1;
                        while i < n && (b[i].is_ascii_digit() || b[i] == b'_') {
                            i += 1;
                        }
                    }
                    // Scientific notation
                    if i < n && matches!(b[i], b'e' | b'E') {
                        let save = i;
                        i += 1;
                        if i < n && matches!(b[i], b'+' | b'-') {
                            i += 1;
                        }
                        if i < n && b[i].is_ascii_digit() {
                            while i < n && (b[i].is_ascii_digit() || b[i] == b'_') {
                                i += 1;
                            }
                        } else {
                            i = save;
                        }
                    }
                }
                out.push(Tok {
                    kind: TokKind::Literal,
                    text: src[start..i].to_string(),
                });
            }
            c if is_ident_start(c) => {
                let start = i;
                i += 1;
                while i < n && is_ident_cont(b[i]) {
                    i += 1;
                }
                let word = &src[start..i];
                let kind = if is_keyword(word) {
                    TokKind::Keyword
                } else {
                    TokKind::Ident
                };
                out.push(Tok {
                    kind,
                    text: word.to_string(),
                });
            }
            _ => {
                let (kind, len) = match_punct(b, i);
                out.push(Tok {
                    kind,
                    text: src[i..i + len].to_string(),
                });
                i += len;
            }
        }
    }
    Some(out)
}

fn scan_quoted(b: &[u8], mut i: usize, quote: u8) -> Option<usize> {
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
        } else if b[i] == quote {
            return Some(i + 1);
        } else if b[i] == b'\n' && quote == b'\'' {
            return None;
        } else {
            i += 1;
        }
    }
    None
}

fn scan_fstring(b: &[u8], mut i: usize) -> Option<usize> {
    let n = b.len();
    let mut brace_depth = 0usize;
    while i < n {
        if brace_depth == 0 {
            if b[i] == b'\\' {
                i += 2;
            } else if b[i] == b'"' {
                return Some(i + 1);
            } else if b[i] == b'{' {
                if i + 1 < n && b[i + 1] == b'{' {
                    i += 2;
                } else {
                    brace_depth = 1;
                    i += 1;
                }
            } else if b[i] == b'}' && i + 1 < n && b[i + 1] == b'}' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            match b[i] {
                b'"' => i = scan_quoted(b, i + 1, b'"')?,
                b'\'' => i = scan_quoted(b, i + 1, b'\'')?,
                b'{' => {
                    brace_depth += 1;
                    i += 1;
                }
                b'}' => {
                    brace_depth -= 1;
                    i += 1;
                }
                _ => i += 1,
            }
        }
    }
    None
}

fn match_punct(b: &[u8], i: usize) -> (TokKind, usize) {
    let rem = &b[i..];
    if rem.starts_with(b"..=") {
        return (TokKind::Range, 3);
    }
    if rem.len() >= 2 {
        let two = &rem[..2];
        let k = match two {
            b"+=" | b"-=" | b"*=" | b"/=" | b"%=" => Some(TokKind::Assign),
            b"==" | b"!=" | b"<=" | b">=" | b"&&" | b"||" | b"<<" | b">>" | b"??" => {
                Some(TokKind::BinOp)
            }
            b".." => Some(TokKind::Range),
            b"->" => Some(TokKind::Arrow),
            b"?." => Some(TokKind::QuestionDot),
            _ => None,
        };
        if let Some(kind) = k {
            return (kind, 2);
        }
    }
    let kind = match b[i] {
        b'(' => TokKind::LParen,
        b')' => TokKind::RParen,
        b'[' => TokKind::LBracket,
        b']' => TokKind::RBracket,
        b'{' => TokKind::LBrace,
        b'}' => TokKind::RBrace,
        b',' => TokKind::Comma,
        b':' => TokKind::Colon,
        b';' => TokKind::Semi,
        b'.' => TokKind::Dot,
        b'?' => TokKind::Question,
        b'@' => TokKind::At,
        b'=' => TokKind::Assign,
        b'!' | b'~' => TokKind::UnaryOp,
        _ => TokKind::BinOp,
    };
    (kind, 1)
}

fn prev_code_idx(toks: &[Tok], mut idx: usize) -> Option<usize> {
    while idx > 0 {
        idx -= 1;
        if !matches!(
            toks[idx].kind,
            TokKind::Newline | TokKind::LineComment | TokKind::BlockComment
        ) {
            return Some(idx);
        }
    }
    None
}

fn prev_same_line_code(toks: &[Tok], mut idx: usize) -> Option<usize> {
    while idx > 0 {
        idx -= 1;
        match toks[idx].kind {
            TokKind::Newline => return None,
            TokKind::LineComment | TokKind::BlockComment => {}
            _ => return Some(idx),
        }
    }
    None
}

fn is_value_end(tok: &Tok) -> bool {
    match tok.kind {
        TokKind::Ident
        | TokKind::Literal
        | TokKind::RParen
        | TokKind::RBracket
        | TokKind::RBrace
        | TokKind::PostBang
        | TokKind::GenGt => true,
        TokKind::Keyword => matches!(tok.text.as_str(), "true" | "false" | "null"),
        _ => false,
    }
}

/// Disambiguate generic `<...>`, lambda `|...|` / `||`, unary `-`/`*`/`&`/`^`,
/// and postfix `!`.
fn classify_tokens(toks: &mut [Tok]) {
    let n = toks.len();
    let mut i = 0;
    while i < n {
        // 1. Generic `< ... >`
        if toks[i].kind == TokKind::BinOp
            && toks[i].text == "<"
            && let Some(prev) = prev_same_line_code(toks, i)
            && toks[prev].kind == TokKind::Ident
            && let Some(gt) = find_matching_generic_gt(toks, i)
        {
            toks[i].kind = TokKind::GenLt;
            toks[gt].kind = TokKind::GenGt;
            // Continue inside `<...>` so nested generics like `Vec<Vec<int>>` get classified too!
            i += 1;
            continue;
        }

        // 2. Postfix `!` vs unary `!`
        if toks[i].kind == TokKind::UnaryOp
            && toks[i].text == "!"
            && let Some(prev) = prev_same_line_code(toks, i)
            && is_value_end(&toks[prev])
        {
            toks[i].kind = TokKind::PostBang;
            i += 1;
            continue;
        }

        // 3. End-relative `^` immediately after `[`
        if toks[i].kind == TokKind::BinOp
            && toks[i].text == "^"
            && let Some(prev) = prev_same_line_code(toks, i)
            && toks[prev].kind == TokKind::LBracket
        {
            toks[i].kind = TokKind::UnaryOp;
            i += 1;
            continue;
        }

        // 4. Unary `-`, `*`, `&`
        if toks[i].kind == TokKind::BinOp && matches!(toks[i].text.as_str(), "-" | "*" | "&") {
            let is_unary = match prev_same_line_code(toks, i) {
                None => true,
                Some(p) => !is_value_end(&toks[p]),
            };
            if is_unary {
                toks[i].kind = TokKind::UnaryOp;
                i += 1;
                continue;
            }
        }

        // 5. 0-arg lambda `||` vs logical OR `||`
        if toks[i].kind == TokKind::BinOp && toks[i].text == "||" {
            let is_lambda = match prev_code_idx(toks, i) {
                None => true,
                Some(p) => !is_value_end(&toks[p]),
            };
            if is_lambda {
                toks[i].kind = TokKind::LamEmpty;
                i += 1;
                continue;
            }
        }

        // 6. Lambda `|params|` vs bitwise OR `|`
        if toks[i].kind == TokKind::BinOp && toks[i].text == "|" {
            let expr_start = match prev_code_idx(toks, i) {
                None => true,
                Some(p) => !is_value_end(&toks[p]),
            };
            if expr_start && let Some(close) = find_matching_lambda_pipe(toks, i) {
                toks[i].kind = TokKind::LamOpen;
                toks[close].kind = TokKind::LamClose;
                i += 1;
                continue;
            }
        }

        i += 1;
    }
}

fn find_matching_generic_gt(toks: &[Tok], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while i < toks.len() {
        let t = &toks[i];
        match t.kind {
            TokKind::BinOp if t.text == "<" => depth += 1,
            TokKind::GenLt => depth += 1,
            TokKind::BinOp if t.text == ">" => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            TokKind::BinOp if t.text == ">>" => {
                // Nested generics like `Vec<Vec<int>>`: split `>>` into two `>`?
                // Wait: in Sprint `>>` is tokenized as `>>` by our scanner, so if depth == 2
                // we shouldn't misclassify; handle `>>` by not matching here unless depth == 0.
                return None;
            }
            TokKind::Ident
            | TokKind::Literal
            | TokKind::Comma
            | TokKind::Question
            | TokKind::LBracket
            | TokKind::RBracket
            | TokKind::LParen
            | TokKind::RParen
            | TokKind::Semi
            | TokKind::Arrow
            | TokKind::Newline => {}
            TokKind::Keyword if t.text == "fn" => {}
            TokKind::BinOp | TokKind::UnaryOp if t.text == "*" => {}
            _ => return None,
        }
        i += 1;
    }
    None
}

fn find_matching_lambda_pipe(toks: &[Tok], start: usize) -> Option<usize> {
    let mut i = start + 1;
    let mut angle = 0usize;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    while i < toks.len() {
        let t = &toks[i];
        match t.kind {
            TokKind::BinOp if t.text == "|" && angle == 0 && paren == 0 && bracket == 0 => {
                return Some(i);
            }
            TokKind::Ident
            | TokKind::Literal
            | TokKind::Comma
            | TokKind::Colon
            | TokKind::Question
            | TokKind::Semi
            | TokKind::Arrow
            | TokKind::Newline => {}
            TokKind::Keyword if t.text == "fn" => {}
            TokKind::BinOp | TokKind::UnaryOp if t.text == "*" => {}
            TokKind::BinOp if t.text == "<" => angle += 1,
            TokKind::BinOp if t.text == ">" => {
                if angle == 0 {
                    return None;
                }
                angle -= 1;
            }
            TokKind::LParen => paren += 1,
            TokKind::RParen => {
                if paren == 0 {
                    return None;
                }
                paren -= 1;
            }
            TokKind::LBracket => bracket += 1,
            TokKind::RBracket => {
                if bracket == 0 {
                    return None;
                }
                bracket -= 1;
            }
            _ => return None,
        }
        i += 1;
    }
    None
}

/// Decide whether a single space belongs between `prev` and `cur` on the same line,
/// following the Rust Style Guide.
fn needs_space(prev: &Tok, cur: &Tok) -> bool {
    // Comments always separated by 1 space from neighboring code
    if matches!(
        cur.kind,
        TokKind::LineComment | TokKind::BlockComment
    ) || prev.kind == TokKind::BlockComment
    {
        return true;
    }

    // No space immediately after opening delimiters or before closing delimiters
    if matches!(
        prev.kind,
        TokKind::LParen
            | TokKind::LBracket
            | TokKind::At
            | TokKind::Dot
            | TokKind::QuestionDot
            | TokKind::Range
            | TokKind::UnaryOp
            | TokKind::GenLt
            | TokKind::LamOpen
    ) {
        return false;
    }
    if matches!(
        cur.kind,
        TokKind::RParen
            | TokKind::RBracket
            | TokKind::Comma
            | TokKind::Colon
            | TokKind::Semi
            | TokKind::Dot
            | TokKind::QuestionDot
            | TokKind::Question
            | TokKind::PostBang
            | TokKind::Range
            | TokKind::GenGt
            | TokKind::LamClose
    ) {
        return false;
    }

    // Generic `<` attaches tightly to identifier (`Vec<int>`, `read<int>()`)
    if cur.kind == TokKind::GenLt {
        return false;
    }

    // Empty `{}` has no space inside; non-empty single-line `{ ... }` has spaces inside
    if prev.kind == TokKind::LBrace && cur.kind == TokKind::RBrace {
        return false;
    }
    if prev.kind == TokKind::LBrace || cur.kind == TokKind::RBrace {
        return true;
    }

    // Opening `{` always has a space before it (except after `(`, `[`, `{` already handled)
    if cur.kind == TokKind::LBrace {
        return true;
    }

    // `(` attaches tightly to function/method names, `fn(...)` types, and generic `>` (`read<int>()`)
    if cur.kind == TokKind::LParen {
        return match prev.kind {
            TokKind::Ident | TokKind::GenGt | TokKind::RParen | TokKind::RBracket => false,
            TokKind::Keyword if prev.text == "fn" => false,
            _ => true,
        };
    }

    // `[` attaches tightly to index targets (`a[i]`, `f()[0]`, `a[0][1]`)
    if cur.kind == TokKind::LBracket {
        return !matches!(
            prev.kind,
            TokKind::Ident
                | TokKind::RParen
                | TokKind::RBracket
                | TokKind::PostBang
                | TokKind::GenGt
        );
    }

    // Space after `,`, `:`, `;`, `->`, `=`, binary ops, lambda close `|` / `||`
    if matches!(
        prev.kind,
        TokKind::Comma
            | TokKind::Colon
            | TokKind::Semi
            | TokKind::Arrow
            | TokKind::Assign
            | TokKind::BinOp
            | TokKind::LamClose
            | TokKind::LamEmpty
    ) {
        return true;
    }

    // Space before `->`, `=`, binary ops
    if matches!(cur.kind, TokKind::Arrow | TokKind::Assign | TokKind::BinOp) {
        return true;
    }

    // Space between keywords, idents, literals, `}` + `else`, `)` + `if`, etc.
    true
}

/// Format Sprint source code according to the Rust Style Guide.
/// Returns `None` if the source has unterminated strings/comments.
pub fn format_document(src: &str, opts: FormatOptions) -> Option<String> {
    if src.trim().is_empty() {
        return Some(String::new());
    }
    let mut toks = scan(src)?;
    // Split `>>` inside nested generics like `Vec<Vec<int>>` before classifying
    split_nested_generic_shifts(&mut toks);
    classify_tokens(&mut toks);

    // Group tokens into logical lines separated by `TokKind::Newline`.
    let mut lines: Vec<Vec<Tok>> = Vec::new();
    let mut cur_line: Vec<Tok> = Vec::new();
    for tok in toks {
        if tok.kind == TokKind::Newline {
            lines.push(std::mem::take(&mut cur_line));
        } else {
            cur_line.push(tok);
        }
    }
    if !cur_line.is_empty() {
        lines.push(cur_line);
    }

    // Rust style: keep `else` / `else if` on the same line as the preceding `}`.
    let mut merged: Vec<Vec<Tok>> = Vec::with_capacity(lines.len());
    for line in lines {
        let starts_with_else = line
            .first()
            .is_some_and(|t| t.kind == TokKind::Keyword && t.text == "else");
        if starts_with_else
            && let Some(idx) = merged.iter().rposition(|l| !l.is_empty())
            && merged[idx]
                .last()
                .is_some_and(|t| t.kind == TokKind::RBrace)
        {
            merged.truncate(idx + 1);
            merged[idx].extend(line);
            continue;
        }
        merged.push(line);
    }
    let lines = merged;

    let indent_unit = if opts.insert_spaces {
        " ".repeat(opts.tab_size.max(1))
    } else {
        "\t".to_string()
    };

    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    // Stack storing the indent level of the line that opened each unmatched `(`, `[`, `{`.
    let mut open_stack: Vec<usize> = Vec::new();
    let mut prev_was_blank = true; // suppresses leading blank lines
    let mut prev_ended_with_open_brace = false;

    for line in &lines {
        if line.is_empty() {
            if !prev_was_blank && !prev_ended_with_open_brace {
                out_lines.push(String::new());
                prev_was_blank = true;
            }
            continue;
        }

        // Count leading closing delimiters (`}`, `)`, `]`) that dedent this line.
        let mut leading_closes = 0usize;
        for t in line {
            if matches!(t.kind, TokKind::RBrace | TokKind::RParen | TokKind::RBracket) {
                leading_closes += 1;
            } else {
                break;
            }
        }

        // Remove blank line immediately before a closing `}` (Rust style).
        if leading_closes > 0
            && matches!(line[0].kind, TokKind::RBrace)
            && out_lines.last().is_some_and(String::is_empty)
        {
            out_lines.pop();
        }

        let this_indent = if leading_closes > 0 {
            let idx = open_stack.len().saturating_sub(leading_closes);
            open_stack.get(idx).copied().unwrap_or(0)
        } else {
            open_stack.last().map_or(0, |&base| base + 1)
        };

        // Render tokens on this line with Rust-style spacing.
        let mut rendered = String::new();
        for _ in 0..this_indent {
            rendered.push_str(&indent_unit);
        }
        let mut prev: Option<&Tok> = None;
        for tok in line {
            if let Some(p) = prev
                && needs_space(p, tok)
            {
                rendered.push(' ');
            }
            rendered.push_str(&tok.text);
            prev = Some(tok);
        }
        let rendered = rendered.trim_end_matches([' ', '\t']).to_string();
        out_lines.push(rendered);

        // Update delimiter stack across this line.
        let mut last_code_kind = None;
        for t in line {
            match t.kind {
                TokKind::LBrace | TokKind::LParen | TokKind::LBracket => {
                    open_stack.push(this_indent);
                    last_code_kind = Some(t.kind);
                }
                TokKind::RBrace | TokKind::RParen | TokKind::RBracket => {
                    open_stack.pop();
                    last_code_kind = Some(t.kind);
                }
                TokKind::LineComment | TokKind::BlockComment => {}
                k => last_code_kind = Some(k),
            }
        }
        prev_was_blank = false;
        prev_ended_with_open_brace = last_code_kind == Some(TokKind::LBrace);
    }

    // Trim trailing blank lines.
    while out_lines.last().is_some_and(String::is_empty) {
        out_lines.pop();
    }

    if out_lines.is_empty() {
        return Some(String::new());
    }
    let mut result = out_lines.join("\n");
    result.push('\n');
    Some(result)
}

/// Split `>>` tokens into two `>` tokens when they close nested generics like
/// `Vec<Vec<int>>` or `HashMap<int, Vec<int>>`.
fn split_nested_generic_shifts(toks: &mut Vec<Tok>) {
    let mut i = 0;
    while i < toks.len() {
        if toks[i].kind == TokKind::BinOp
            && toks[i].text == "<"
            && let Some(prev) = prev_same_line_code(toks, i)
            && toks[prev].kind == TokKind::Ident
        {
            let mut depth = 0usize;
            let mut j = i;
            let mut valid = true;
            while j < toks.len() {
                match toks[j].kind {
                    TokKind::BinOp if toks[j].text == "<" => depth += 1,
                    TokKind::BinOp if toks[j].text == ">" => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            break;
                        }
                    }
                    TokKind::BinOp if toks[j].text == ">>" && depth >= 2 => {
                        toks[j].text = ">".into();
                        toks.insert(
                            j + 1,
                            Tok {
                                kind: TokKind::BinOp,
                                text: ">".into(),
                            },
                        );
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            break;
                        }
                    }
                    TokKind::Ident
                    | TokKind::Literal
                    | TokKind::Comma
                    | TokKind::Question
                    | TokKind::LBracket
                    | TokKind::RBracket
                    | TokKind::LParen
                    | TokKind::RParen
                    | TokKind::Semi
                    | TokKind::Arrow
                    | TokKind::Newline => {}
                    TokKind::Keyword if toks[j].text == "fn" => {}
                    TokKind::BinOp | TokKind::UnaryOp if toks[j].text == "*" => {}
                    _ => {
                        valid = false;
                        break;
                    }
                }
                j += 1;
            }
            let _ = valid;
        }
        i += 1;
    }
}
