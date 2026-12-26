//! Sprint f-string fields. Parse literal specifications once at compile time.
use crate::sema::Type;
use crate::span::{CompileError, Span};

#[derive(Clone, Debug)]
pub enum FormatPart<T> {
    Text(String),
    Field { value: T, spec: FormatSpec },
}

impl<T> FormatPart<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Text(_) => None,
            Self::Field { value, .. } => Some(value),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FormatSpec {
    pub fill: u8,
    pub align: u8,
    pub sign: u8,
    pub alternate: bool,
    pub width: u32,
    pub grouping: u8,
    pub precision: Option<u32>,
    pub kind: u8,
    pub span: Span,
}

impl FormatSpec {
    pub fn parse(raw: &str, span: Span) -> Result<Self, CompileError> {
        let mut rest = raw.as_bytes();
        let invalid = || CompileError::new(format!("invalid format specifier '{raw}'"), span);
        if !raw.is_ascii() || raw.contains(['{', '}']) {
            return Err(invalid());
        }
        let mut fill = b' ';
        let mut align = 0;
        if let [f, a @ (b'<' | b'>' | b'^' | b'='), tail @ ..] = rest {
            fill = *f;
            align = *a;
            rest = tail;
        } else if let [a @ (b'<' | b'>' | b'^' | b'='), tail @ ..] = rest {
            align = *a;
            rest = tail;
        }
        let mut sign = 0;
        if let [s @ (b'+' | b'-' | b' '), tail @ ..] = rest {
            sign = *s;
            rest = tail;
        }
        let alternate = rest.starts_with(b"#");
        if alternate {
            rest = &rest[1..];
        }
        if rest.starts_with(b"0") {
            if align == 0 {
                align = b'=';
            }
            if fill == b' ' {
                fill = b'0';
            }
            rest = &rest[1..];
        }
        let number = |raw: &mut &[u8]| -> Result<u32, CompileError> {
            let mut n = 0u32;
            while let [d @ b'0'..=b'9', tail @ ..] = *raw {
                n = n
                    .checked_mul(10)
                    .and_then(|n| n.checked_add((d - b'0') as u32))
                    .ok_or_else(invalid)?;
                *raw = tail;
            }
            Ok(n)
        };
        let width = number(&mut rest)?;
        let mut grouping = 0;
        if let [g @ (b',' | b'_'), tail @ ..] = rest {
            grouping = *g;
            rest = tail;
        }
        let precision = if let [b'.', tail @ ..] = rest {
            if !tail.first().is_some_and(u8::is_ascii_digit) {
                return Err(invalid());
            }
            rest = tail;
            let digits = number(&mut rest)?;
            if digits > i32::MAX as u32 {
                return Err(invalid());
            }
            Some(digits)
        } else {
            None
        };
        let kind = match rest {
            [] => 0,
            [k] if b"dboxXsfFeEgG%".contains(k) => *k,
            _ => return Err(invalid()),
        };
        Ok(Self {
            fill,
            align,
            sign,
            alternate,
            width,
            grouping,
            precision,
            kind,
            span,
        })
    }

    pub fn validate(&self, ty: &Type) -> Result<(), CompileError> {
        let k = self.kind;
        let valid = if ty.is_int() {
            ((k == 0 || b"dboxX".contains(&k))
                && self.precision.is_none()
                && !(self.grouping == b',' && b"boxX".contains(&k)))
                || b"fFeEgG%".contains(&k)
        } else if *ty == Type::Float {
            k == 0 || b"fFeEgG%".contains(&k)
        } else {
            (k == 0 || k == b's')
                && self.sign == 0
                && !self.alternate
                && self.grouping == 0
                && self.align != b'='
        };
        if !valid {
            return Err(CompileError::new(
                format!("incompatible format specifier for {}", ty.display()),
                self.span,
            ));
        }
        if (ty.is_int() || *ty == Type::Float) && self.precision.is_some_and(|n| n > 1000) {
            return Err(CompileError::new(
                "floating-point precision exceeds 1000 digits",
                self.span,
            ));
        }
        Ok(())
    }
}
