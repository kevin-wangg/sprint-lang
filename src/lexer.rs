use crate::span::{CompileError, Span};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // Literals & identifiers
    Ident(String),
    IntLit(u128),
    FloatLit(String),
    StrLit(String),
    FormatStart,
    FormatText(String),
    FieldStart,
    FieldEnd { spec: String, debug: Option<String> },
    FormatEnd,
    CharLit(char),

    // Keywords
    Fn,
    Return,
    If,
    Else,
    For,
    In,
    While,
    Break,
    Continue,
    Val,
    True,
    False,
    As,
    Struct,
    Null,
    Stress,
    Assert,

    // Attribute
    At, // @

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Eq,
    EqEq,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AmpAmp,
    PipePipe,
    Bang,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    DotDot,
    DotDotEq,
    Arrow, // ->
    Question,
    QuestionDot,
    QuestionQuestion,

    // Delimiters & punctuation
    Dot,
    Comma,
    Colon,
    Semi,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

pub fn tokenize(src: &str) -> Result<Vec<Token>, CompileError> {
    let mut tokens = Vec::with_capacity(src.len() / 4 + 1);
    lex_code(src, 0, &mut tokens, 0)?;
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(src.len(), src.len()),
    });
    Ok(tokens)
}

// Fields share the regular lexer, including source offsets, comments, strings
// and nested struct literals. Only a top-level colon or closing brace ends one.
fn lex_code(
    src: &str,
    mut i: usize,
    tokens: &mut Vec<Token>,
    depth: usize,
) -> Result<usize, CompileError> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut braces = 0usize;

    while i < len {
        let b = bytes[i];
        if depth != 0 {
            match b {
                b'}' | b':' if braces == 0 => return Ok(i),
                b'{' => braces += 1,
                b'}' => braces -= 1,
                _ => {}
            }
        }
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                let start = i;
                i += 2;
                let mut depth = 1usize;
                while i + 1 < len && depth > 0 {
                    if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if depth > 0 {
                    return Err(CompileError::new(
                        "unterminated block comment",
                        Span::new(start, len),
                    ));
                }
            }
            b'f' | b'F' if matches!(bytes.get(i + 1), Some(b'"' | b'\'')) => {
                i = lex_string(src, i, true, tokens, depth)?;
            }
            b'"' => {
                i = lex_string(src, i, false, tokens, depth)?;
            }
            b'\'' => {
                let start = i;
                i += 1;
                if i >= len {
                    return Err(CompileError::new(
                        "unterminated character literal",
                        Span::new(start, len),
                    ));
                }
                let ch = if bytes[i] == b'\\' {
                    i += 1;
                    if i >= len {
                        return Err(CompileError::new(
                            "unterminated character literal",
                            Span::new(start, len),
                        ));
                    }
                    let esc = match bytes[i] {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'\\' => '\\',
                        b'\'' => '\'',
                        b'0' => '\0',
                        other => {
                            return Err(CompileError::new(
                                format!("unknown char escape '\\{}'", other as char),
                                Span::new(i - 1, i + 1),
                            ));
                        }
                    };
                    i += 1;
                    esc
                } else {
                    let c = src[i..].chars().next().unwrap();
                    if matches!(c, '\r' | '\n' | '\'') {
                        return Err(CompileError::new(
                            if c == '\'' {
                                "empty character literal"
                            } else {
                                "newline in character literal"
                            },
                            Span::new(start, i + c.len_utf8()),
                        ));
                    }
                    i += c.len_utf8();
                    c
                };
                if i >= len || bytes[i] != b'\'' {
                    return Err(CompileError::new(
                        "expected closing quote for character literal",
                        Span::new(start, i.min(len)),
                    ));
                }
                i += 1;
                tokens.push(Token {
                    kind: TokenKind::CharLit(ch),
                    span: Span::new(start, i),
                });
            }
            b'0'..=b'9' | b'.' if b != b'.' || bytes.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                let start = i;
                if let Some((value, end)) = float_literal(src, start)? {
                    tokens.push(Token {
                        kind: TokenKind::FloatLit(value),
                        span: Span::new(start, end),
                    });
                    i = end;
                    continue;
                }
                let mut radix = 10u32;
                if b == b'0' && i + 1 < len {
                    if bytes[i + 1] == b'x' || bytes[i + 1] == b'X' {
                        radix = 16;
                        i += 2;
                    } else if bytes[i + 1] == b'b' || bytes[i + 1] == b'B' {
                        radix = 2;
                        i += 2;
                    }
                }
                let digits_start = i;
                let mut val: u128 = 0;
                let mut saw_digit = false;
                while i < len {
                    let c = bytes[i];
                    if c == b'_' {
                        i += 1;
                        continue;
                    }
                    let d = match c {
                        b'0'..=b'9' => Some((c - b'0') as u32),
                        b'a'..=b'f' if radix == 16 => Some((c - b'a' + 10) as u32),
                        b'A'..=b'F' if radix == 16 => Some((c - b'A' + 10) as u32),
                        _ => None,
                    };
                    if let Some(d) = d {
                        if d >= radix {
                            return Err(CompileError::new(
                                format!("invalid digit '{}' for base {}", c as char, radix),
                                Span::new(i, i + 1),
                            ));
                        }
                        saw_digit = true;
                        val = val
                            .checked_mul(radix as u128)
                            .and_then(|v| v.checked_add(d as u128))
                            .ok_or_else(|| {
                                CompileError::new(
                                    "integer literal overflows u128",
                                    Span::new(start, i + 1),
                                )
                            })?;
                        i += 1;
                    } else {
                        break;
                    }
                }
                if !saw_digit {
                    return Err(CompileError::new(
                        "expected digits in integer literal",
                        Span::new(start, digits_start),
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::IntLit(val),
                    span: Span::new(start, i),
                });
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let text = &src[start..i];
                let kind = match text {
                    "fn" => TokenKind::Fn,
                    "return" => TokenKind::Return,
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    "for" => TokenKind::For,
                    "in" => TokenKind::In,
                    "while" => TokenKind::While,
                    "break" => TokenKind::Break,
                    "continue" => TokenKind::Continue,
                    "val" => TokenKind::Val,
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    "as" => TokenKind::As,
                    "struct" => TokenKind::Struct,
                    "null" => TokenKind::Null,
                    "stress" => TokenKind::Stress,
                    "assert" => TokenKind::Assert,
                    _ => TokenKind::Ident(text.to_string()),
                };
                tokens.push(Token {
                    kind,
                    span: Span::new(start, i),
                });
            }
            _ => {
                let start = i;
                let peek = if i + 1 < len {
                    Some(bytes[i + 1])
                } else {
                    None
                };
                let (kind, adv) = match (b, peek) {
                    (b'+', Some(b'=')) => (TokenKind::PlusEq, 2),
                    (b'-', Some(b'=')) => (TokenKind::MinusEq, 2),
                    (b'-', Some(b'>')) => (TokenKind::Arrow, 2),
                    (b'*', Some(b'=')) => (TokenKind::StarEq, 2),
                    (b'/', Some(b'=')) => (TokenKind::SlashEq, 2),
                    (b'%', Some(b'=')) => (TokenKind::PercentEq, 2),
                    (b'=', Some(b'=')) => (TokenKind::EqEq, 2),
                    (b'!', Some(b'=')) => (TokenKind::BangEq, 2),
                    (b'<', Some(b'=')) => (TokenKind::LtEq, 2),
                    (b'<', Some(b'<')) => (TokenKind::Shl, 2),
                    (b'>', Some(b'=')) => (TokenKind::GtEq, 2),
                    (b'>', Some(b'>')) => (TokenKind::Shr, 2),
                    (b'&', Some(b'&')) => (TokenKind::AmpAmp, 2),
                    (b'|', Some(b'|')) => (TokenKind::PipePipe, 2),
                    (b'?', Some(b'.')) => (TokenKind::QuestionDot, 2),
                    (b'?', Some(b'?')) => (TokenKind::QuestionQuestion, 2),
                    (b'?', _) => (TokenKind::Question, 1),
                    (b'.', Some(b'.')) => {
                        if i + 2 < len && bytes[i + 2] == b'=' {
                            (TokenKind::DotDotEq, 3)
                        } else {
                            (TokenKind::DotDot, 2)
                        }
                    }
                    (b'+', _) => (TokenKind::Plus, 1),
                    (b'-', _) => (TokenKind::Minus, 1),
                    (b'*', _) => (TokenKind::Star, 1),
                    (b'/', _) => (TokenKind::Slash, 1),
                    (b'%', _) => (TokenKind::Percent, 1),
                    (b'=', _) => (TokenKind::Eq, 1),
                    (b'!', _) => (TokenKind::Bang, 1),
                    (b'<', _) => (TokenKind::Lt, 1),
                    (b'>', _) => (TokenKind::Gt, 1),
                    (b'&', _) => (TokenKind::Amp, 1),
                    (b'|', _) => (TokenKind::Pipe, 1),
                    (b'^', _) => (TokenKind::Caret, 1),
                    (b'~', _) => (TokenKind::Tilde, 1),
                    (b'.', _) => (TokenKind::Dot, 1),
                    (b',', _) => (TokenKind::Comma, 1),
                    (b':', _) => (TokenKind::Colon, 1),
                    (b';', _) => (TokenKind::Semi, 1),
                    (b'(', _) => (TokenKind::LParen, 1),
                    (b')', _) => (TokenKind::RParen, 1),
                    (b'[', _) => (TokenKind::LBracket, 1),
                    (b']', _) => (TokenKind::RBracket, 1),
                    (b'{', _) => (TokenKind::LBrace, 1),
                    (b'}', _) => (TokenKind::RBrace, 1),
                    (b'@', _) => (TokenKind::At, 1),
                    _ => {
                        return Err(CompileError::new(
                            format!("unexpected character '{}'", b as char),
                            Span::new(start, start + 1),
                        ));
                    }
                };
                i += adv;
                tokens.push(Token {
                    kind,
                    span: Span::new(start, i),
                });
            }
        }
    }

    Ok(i)
}

fn lex_string(
    src: &str,
    start: usize,
    formatted: bool,
    tokens: &mut Vec<Token>,
    depth: usize,
) -> Result<usize, CompileError> {
    let bytes = src.as_bytes();
    let quote_at = start + usize::from(formatted);
    let quote = bytes[quote_at];
    let mut i = quote_at + 1;
    let mut text_start = i;
    let mut text = String::new();
    if formatted {
        if depth >= 32 {
            return Err(CompileError::new(
                "f-strings nested too deeply",
                Span::new(start, i),
            ));
        }
        tokens.push(Token {
            kind: TokenKind::FormatStart,
            span: Span::new(start, i),
        });
    }
    while i < bytes.len() {
        let b = bytes[i];
        if b == quote || (formatted && b == b'{' && bytes.get(i + 1) != Some(&b'{')) {
            if !formatted {
                tokens.push(Token {
                    kind: TokenKind::StrLit(text),
                    span: Span::new(start, i + 1),
                });
                return Ok(i + 1);
            }
            if !text.is_empty() {
                tokens.push(Token {
                    kind: TokenKind::FormatText(std::mem::take(&mut text)),
                    span: Span::new(text_start, i),
                });
            }
            if b == quote {
                tokens.push(Token {
                    kind: TokenKind::FormatEnd,
                    span: Span::new(i, i + 1),
                });
                return Ok(i + 1);
            }
            i = lex_field(src, i, tokens, depth + 1)?;
            text_start = i;
        } else if formatted && matches!(b, b'{' | b'}') {
            if bytes.get(i + 1) != Some(&b) {
                return Err(CompileError::new(
                    "unmatched '}' in f-string; use '}}' for a literal brace",
                    Span::new(i, i + 1),
                ));
            }
            text.push(b as char);
            i += 2;
        } else if b == b'\\' {
            i += 1;
            if i == bytes.len() {
                break;
            }
            let escaped = match bytes[i] {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'\\' => '\\',
                b'"' => '"',
                b'\'' if formatted => '\'',
                b'0' => '\0',
                other => {
                    return Err(CompileError::new(
                        format!("unknown escape sequence '\\{}'", other as char),
                        Span::new(i - 1, i + 1),
                    ));
                }
            };
            text.push(escaped);
            i += 1;
        } else {
            let ch = src[i..].chars().next().unwrap();
            text.push(ch);
            i += ch.len_utf8();
        }
    }
    Err(CompileError::new(
        if formatted {
            "unterminated f-string"
        } else {
            "unterminated string literal"
        },
        Span::new(start, bytes.len()),
    ))
}

fn lex_field(
    src: &str,
    open: usize,
    tokens: &mut Vec<Token>,
    depth: usize,
) -> Result<usize, CompileError> {
    tokens.push(Token {
        kind: TokenKind::FieldStart,
        span: Span::new(open, open + 1),
    });
    let end = lex_code(src, open + 1, tokens, depth)?;
    let unclosed = || {
        CompileError::new(
            "expected '}' to close f-string field",
            Span::new(open, open + 1),
        )
    };
    let (spec, close) = match src.as_bytes().get(end) {
        Some(b'}') => (String::new(), end),
        Some(b':') => {
            let spec_start = end + 1;
            let close = spec_start + src[spec_start..].find('}').ok_or_else(unclosed)?;
            (src[spec_start..close].to_owned(), close)
        }
        _ => return Err(unclosed()),
    };
    // A trailing standalone '=' requests Python-style expression labels.
    let debug = if tokens.last().is_some_and(|t| t.kind == TokenKind::Eq) {
        tokens.pop();
        Some(src[open + 1..end].to_owned())
    } else {
        None
    };
    tokens.push(Token {
        kind: TokenKind::FieldEnd { spec, debug },
        span: Span::new(end, close + 1),
    });
    Ok(close + 1)
}

// Recognize decimal floats before accumulating an integer, so a long mantissa
// can still fit after applying its exponent. Leave '..' and member access alone.
fn float_literal(src: &str, start: usize) -> Result<Option<(String, usize)>, CompileError> {
    let b = src.as_bytes();
    let digits = |i: &mut usize| {
        while matches!(b.get(*i), Some(b'0'..=b'9' | b'_')) {
            *i += 1;
        }
    };
    let mut i = start;
    digits(&mut i);
    let point = b.get(i) == Some(&b'.')
        && !matches!(b.get(i + 1), Some(b'.' | b'_'))
        && (!b.get(i + 1).is_some_and(u8::is_ascii_alphabetic)
            || matches!(b.get(i + 1), Some(b'e' | b'E')));
    if point {
        i += 1;
        digits(&mut i);
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        digits(&mut i);
    } else if !point {
        return Ok(None);
    }
    let invalid = || CompileError::new("invalid floating-point literal", Span::new(start, i));
    for k in start..i {
        if b[k] == b'_'
            && !(b[k - 1].is_ascii_digit() && b.get(k + 1).is_some_and(u8::is_ascii_digit))
        {
            return Err(invalid());
        }
    }
    let slice = &src[start..i];
    let value = if slice.contains('_') {
        slice.replace('_', "").parse::<f64>()
    } else {
        slice.parse::<f64>()
    }
    .map_err(|_| invalid())?;
    if !value.is_finite() {
        return Err(CompileError::new(
            "floating-point literal out of range",
            Span::new(start, i),
        ));
    }
    Ok(Some((format!("{value:?}"), i)))
}
