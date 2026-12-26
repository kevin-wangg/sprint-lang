use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompileError {
    pub message: String,
    pub span: Span,
}

impl CompileError {
    pub fn new(message: impl Into<String>, span: Span) -> Self {
        Self {
            message: message.into(),
            span,
        }
    }

    pub fn format_with_source(&self, filename: &str, src: &str) -> String {
        // Lexer spans use byte offsets, including for malformed UTF-8-sized tokens.
        let start = src.floor_char_boundary(self.span.start);
        let line = src[..start].bytes().filter(|&b| b == b'\n').count() + 1;
        let line_start = src[..start].rfind('\n').map_or(0, |n| n + 1);
        let text = src[line_start..]
            .split('\n')
            .next()
            .unwrap()
            .trim_end_matches('\r');
        let offset = (start - line_start).min(text.len());
        let end = text
            .ceil_char_boundary(self.span.end.saturating_sub(line_start))
            .max(offset);
        let prefix = &text[..offset];
        let col = prefix.chars().count() + 1;
        let padding: String = prefix
            .chars()
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let carets = "^".repeat(text[offset..end].chars().count().max(1));
        let width = line.to_string().len().max(3);
        format!(
            "error: {}\n  --> {filename}:{line}:{col}\n{blank:width$}|\n{line:>width$}| {text}\n{blank:width$}| {padding}{carets}",
            self.message,
            blank = ""
        )
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "error at {}..{}: {}",
            self.span.start, self.span.end, self.message
        )
    }
}

impl std::error::Error for CompileError {}
