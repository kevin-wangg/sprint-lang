//! Document analysis, indexing, diagnostics, hover, completion, go-to-definition,
//! references, rename, signature help, document symbols, and semantic tokens for Sprint.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::lexer::{self, TokenKind};
use crate::lsp::builtins_stub;
use crate::parser;
use crate::sema::{self, Type, TypedFn, TypedProgram, TypedStmt};
use crate::span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32, // UTF-16 code units (per LSP specification)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

#[derive(Debug, Clone)]
pub struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self { line_starts }
    }

    pub fn offset_to_pos(&self, text: &str, offset: usize) -> Position {
        let clamped = text.floor_char_boundary(offset.min(text.len()));
        let line = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line];
        let utf16_col: usize = text[line_start..clamped]
            .chars()
            .map(char::len_utf16)
            .sum();
        Position {
            line: line as u32,
            character: utf16_col as u32,
        }
    }

    pub fn pos_to_offset(&self, text: &str, pos: Position) -> usize {
        let line = pos.line as usize;
        if line >= self.line_starts.len() {
            return text.len();
        }
        let line_start = self.line_starts[line];
        let line_end = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(text.len());
        let mut utf16 = 0u32;
        let mut cur = line_start;
        for ch in text[line_start..line_end].chars() {
            if ch == '\n' || ch == '\r' {
                break;
            }
            if utf16 >= pos.character {
                break;
            }
            utf16 += ch.len_utf16() as u32;
            cur += ch.len_utf8();
        }
        cur
    }

    pub fn span_to_range(&self, text: &str, span: Span) -> Range {
        let start = self.offset_to_pos(text, span.start);
        let end_off = if span.end > span.start {
            span.end
        } else {
            (span.start + 1).min(text.len())
        };
        let end_clamped = text.ceil_char_boundary(end_off.min(text.len()));
        let end = self.offset_to_pos(text, end_clamped);
        Range { start, end }
    }
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub range: Range,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymKind {
    Function,
    Method,
    Struct,
    Field,
    Variable,
    Parameter,
    TypeParam,
}

impl SymKind {
    /// LSP SymbolKind numeric code.
    pub fn lsp_symbol_kind(self) -> u32 {
        match self {
            SymKind::Function => 12,
            SymKind::Method => 6,
            SymKind::Struct => 23,
            SymKind::Field => 8,
            SymKind::Variable => 13,
            SymKind::Parameter => 13,
            SymKind::TypeParam => 26,
        }
    }

    /// LSP CompletionItemKind numeric code.
    pub fn lsp_completion_kind(self) -> u32 {
        match self {
            SymKind::Function => 3,
            SymKind::Method => 2,
            SymKind::Struct => 22,
            SymKind::Field => 5,
            SymKind::Variable | SymKind::Parameter => 6,
            SymKind::TypeParam => 25,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SymbolDef {
    pub id: usize,
    pub name: String,
    pub kind: SymKind,
    pub owner: Option<String>,
    pub name_span: Span,
    pub full_span: Span,
    pub scope_span: Span,
    pub detail: String,
    pub doc: Option<String>,
    pub ty: Option<Type>,
    pub params: Vec<(String, String)>,
    pub ret_str: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SymbolRef {
    pub span: Span,
    pub def_id: usize,
}

#[derive(Debug, Clone, Default)]
pub struct DocIndex {
    pub defs: Vec<SymbolDef>,
    pub refs: Vec<SymbolRef>,
    /// Map from struct name -> its field names & types (for dot completion).
    pub struct_fields: HashMap<String, Vec<(String, String, Option<Type>)>>,
    /// Map from struct name -> its method defs.
    pub struct_methods: HashMap<String, Vec<usize>>,
}

#[derive(Debug, Clone)]
pub struct CompletionItem {
    pub label: String,
    pub kind: u32,
    pub detail: String,
    pub documentation: Option<String>,
    pub insert_text: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SigInfo {
    pub label: String,
    pub documentation: Option<String>,
    pub params: Vec<String>,
    pub active_param: usize,
}

#[derive(Debug, Clone)]
pub struct DocumentState {
    pub text: String,
    pub version: i64,
    pub lines: LineIndex,
    pub diagnostics: Vec<Diagnostic>,
    pub index: DocIndex,
    /// Last index from a syntactically valid parse, used as fallback during mid-edit completion.
    pub last_good_index: DocIndex,
    /// Byte length of `text` when `last_good_index` was captured (used to relax stale scope bounds).
    pub last_good_len: usize,
    /// Whether the most recent `reanalyze()` produced a fresh index.
    pub index_is_fresh: bool,
    /// True for the synthesized read-only `builtins.sp` stub (suppresses compile diagnostics).
    pub is_stub: bool,
}

impl DocumentState {
    pub fn new(text: String, version: i64) -> Self {
        Self::new_with_stub(text, version, false)
    }

    pub fn new_with_stub(text: String, version: i64, is_stub: bool) -> Self {
        let len = text.len();
        let mut doc = Self {
            lines: LineIndex::new(&text),
            text,
            version,
            diagnostics: Vec::new(),
            index: DocIndex::default(),
            last_good_index: DocIndex::default(),
            last_good_len: len,
            index_is_fresh: false,
            is_stub,
        };
        doc.reanalyze();
        doc
    }

    pub fn update_full(&mut self, text: String, version: i64) {
        self.text = text;
        self.version = version;
        self.lines = LineIndex::new(&self.text);
        self.reanalyze();
    }

    pub fn apply_incremental(&mut self, range: Range, replacement: &str, version: i64) {
        let start = self.lines.pos_to_offset(&self.text, range.start);
        let end = self.lines.pos_to_offset(&self.text, range.end);
        let (s, e) = (start.min(self.text.len()), end.min(self.text.len()));
        if s <= e {
            self.text.replace_range(s..e, replacement);
        }
        self.version = version;
        self.lines = LineIndex::new(&self.text);
        self.reanalyze();
    }

    fn reanalyze(&mut self) {
        self.diagnostics.clear();
        self.index_is_fresh = false;
        if self.is_stub {
            return;
        }
        let tokens = match lexer::tokenize(&self.text) {
            Ok(t) => t,
            Err(err) => {
                self.diagnostics.push(Diagnostic {
                    range: self.lines.span_to_range(&self.text, err.span),
                    message: err.message,
                });
                return;
            }
        };
        let ast = match parser::parse(tokens) {
            Ok(p) => p,
            Err(err) => {
                self.diagnostics.push(Diagnostic {
                    range: self.lines.span_to_range(&self.text, err.span),
                    message: err.message,
                });
                return;
            }
        };
        let typed = match sema::analyze(&ast) {
            Ok(tp) => Some(tp),
            Err(err) => {
                self.diagnostics.push(Diagnostic {
                    range: self.lines.span_to_range(&self.text, err.span),
                    message: err.message,
                });
                None
            }
        };
        let idx = build_doc_index(&self.text, &ast, typed.as_ref());
        self.index = idx.clone();
        self.last_good_index = idx;
        self.last_good_len = self.text.len();
        self.index_is_fresh = true;
    }

    fn active_index(&self) -> &DocIndex {
        if !self.index.defs.is_empty() {
            &self.index
        } else {
            &self.last_good_index
        }
    }

    fn scope_slop(&self) -> usize {
        if self.index_is_fresh {
            0
        } else {
            self.text.len().saturating_sub(self.last_good_len)
        }
    }

    pub fn hover(&self, pos: Position) -> Option<(String, Option<Range>)> {
        let offset = self.lines.pos_to_offset(&self.text, pos);
        let idx = self.active_index();
        let slop = self.scope_slop();

        // 1. Check user symbol reference or definition under cursor.
        if let Some((def, span)) = find_symbol_at(idx, offset) {
            let mut md = format!("```sprint\n{}\n```", def.detail);
            if let Some(ref doc) = def.doc {
                md.push_str("\n\n");
                md.push_str(doc);
            }
            return Some((md, Some(self.lines.span_to_range(&self.text, span))));
        }

        // 2. Check member/method/field under cursor after `.` or `?.`.
        let (word, span) = word_at(&self.text, offset)?;
        if let Some(recv) = extract_member_receiver(&self.text, span) {
            let resolved = resolve_member_info(idx, recv, &word, offset, slop)?;
            let md = match resolved {
                ResolvedMember::UserDef(def) => {
                    let mut s = format!("```sprint\n{}\n```", def.detail);
                    if let Some(ref doc) = def.doc {
                        s.push_str("\n\n");
                        s.push_str(doc);
                    }
                    s
                }
                ResolvedMember::BuiltinStatic { doc, .. } => {
                    format!("```sprint\n(method) {}\n```\n\n{}", doc.signature, doc.doc)
                }
                ResolvedMember::BuiltinInstance { ty, doc, .. } => {
                    let tag = if doc.is_method { "method" } else { "field" };
                    format!(
                        "```sprint\n({}) {}.{}\n```\n\n{}",
                        tag,
                        ty.display(),
                        doc.signature,
                        doc.doc
                    )
                }
                ResolvedMember::MemoClear { fn_name, .. } => {
                    format!(
                        "```sprint\n(method) {}.clear()\n```\n\nClear the @memo cache.",
                        fn_name
                    )
                }
            };
            return Some((md, Some(self.lines.span_to_range(&self.text, span))));
        }

        // 3. Check identifier / attribute / keyword under cursor for built-in docs.
        if let Some(info) = lookup_builtin_doc(&word) {
            let md = format!("```sprint\n{}\n```\n\n{}", info.signature, info.doc);
            return Some((md, Some(self.lines.span_to_range(&self.text, span))));
        }
        None
    }

    pub fn definition(&self, pos: Position, current_uri: &str) -> Option<(String, Range)> {
        let offset = self.lines.pos_to_offset(&self.text, pos);
        let idx = self.active_index();
        let slop = self.scope_slop();

        // 1. User symbol in current document.
        if let Some((def, _)) = find_symbol_at(idx, offset) {
            return Some((
                current_uri.to_string(),
                self.lines.span_to_range(&self.text, def.name_span),
            ));
        }

        // 2. Member/method/field after `.` or `?.`.
        let (word, span) = word_at(&self.text, offset)?;
        if let Some(recv) = extract_member_receiver(&self.text, span) {
            let resolved = resolve_member_info(idx, recv, &word, offset, slop)?;
            return match resolved {
                ResolvedMember::UserDef(def) => Some((
                    current_uri.to_string(),
                    self.lines.span_to_range(&self.text, def.name_span),
                )),
                ResolvedMember::BuiltinStatic { type_name, doc } => {
                    let stub = builtins_stub::get_stub();
                    let range = stub
                        .members
                        .get(&(type_name.to_string(), doc.name.to_string(), true))
                        .copied()?;
                    Some((stub.uri.clone(), range))
                }
                ResolvedMember::BuiltinInstance { type_key, doc, .. } => {
                    let stub = builtins_stub::get_stub();
                    let range = stub
                        .members
                        .get(&(type_key.to_string(), doc.name.to_string(), false))
                        .copied()?;
                    Some((stub.uri.clone(), range))
                }
                ResolvedMember::MemoClear { def_span, .. } => Some((
                    current_uri.to_string(),
                    self.lines.span_to_range(&self.text, def_span),
                )),
            };
        }

        // 3. Built-in type, function, or constant -> jump to synthesized `builtins.sp`.
        let stub = builtins_stub::get_stub();
        if let Some(&range) = stub.top_level.get(&word) {
            return Some((stub.uri.clone(), range));
        }
        None
    }

    pub fn references(&self, pos: Position, include_decl: bool) -> Vec<Range> {
        let offset = self.lines.pos_to_offset(&self.text, pos);
        let idx = self.active_index();
        if let Some((def, _)) = find_symbol_at(idx, offset) {
            let mut spans = Vec::new();
            if include_decl {
                spans.push(def.name_span);
            }
            for r in &idx.refs {
                if r.def_id == def.id && !spans.contains(&r.span) {
                    spans.push(r.span);
                }
            }
            return spans
                .into_iter()
                .map(|sp| self.lines.span_to_range(&self.text, sp))
                .collect();
        }

        // Built-in type / function / constant references within the current document.
        let Some((word, span)) = word_at(&self.text, offset) else {
            return Vec::new();
        };
        if extract_member_receiver(&self.text, span).is_some() {
            return Vec::new();
        }
        let Some(b) = lookup_builtin_doc(&word) else {
            return Vec::new();
        };
        if b.completion_kind == 14 {
            return Vec::new();
        }
        let Ok(tokens) = lexer::tokenize(&self.text) else {
            return Vec::new();
        };
        let mut ranges = Vec::new();
        for (i, tok) in tokens.iter().enumerate() {
            if let TokenKind::Ident(ref name) = tok.kind
                && name == &word
            {
                let prev = i.checked_sub(1).and_then(|k| tokens.get(k));
                if !matches!(
                    prev.map(|t| &t.kind),
                    Some(TokenKind::Dot | TokenKind::QuestionDot | TokenKind::At)
                ) {
                    ranges.push(self.lines.span_to_range(&self.text, tok.span));
                }
            }
        }
        ranges
    }

    pub fn rename(&self, pos: Position, new_name: &str) -> Result<Vec<Range>, String> {
        if !self.index_is_fresh {
            return Err("cannot rename while document has syntax errors".into());
        }
        if !is_valid_ident(new_name) {
            return Err(format!("'{new_name}' is not a valid Sprint identifier"));
        }
        let offset = self.lines.pos_to_offset(&self.text, pos);
        let idx = self.active_index();
        if find_symbol_at(idx, offset).is_none() {
            return Err("no renameable symbol at cursor".into());
        }
        let ranges = self.references(pos, true);
        if ranges.is_empty() {
            return Err("no renameable symbol at cursor".into());
        }
        Ok(ranges)
    }

    pub fn complete(&self, pos: Position) -> Vec<CompletionItem> {
        let offset = self.lines.pos_to_offset(&self.text, pos);
        let before = &self.text[..offset.min(self.text.len())];
        let idx = self.active_index();
        let slop = self.scope_slop();

        // 1. Attribute completion after `@`.
        if let Some(attr_prefix) = extract_attr_prefix(before) {
            return attribute_completions(attr_prefix);
        }

        // 2. Member/method completion after `.` or `?.`.
        if let Some((recv_text, prefix)) = extract_dot_context(before) {
            return complete_dot_members(idx, recv_text, prefix, offset, slop);
        }

        // 3. General identifier, built-in, type, and keyword completion.
        let prefix = extract_ident_prefix(before);
        let mut items = Vec::new();
        let mut seen = HashSet::new();

        // User symbols visible at `offset`.
        for def in &idx.defs {
            if matches!(def.kind, SymKind::Field | SymKind::Method | SymKind::TypeParam) {
                continue;
            }
            let is_top_level_decl = matches!(def.kind, SymKind::Function | SymKind::Struct)
                && def.scope_span.end == usize::MAX;
            let visible = is_top_level_decl
                || (def.name_span.start <= offset
                    && offset <= def.scope_span.end.saturating_add(slop));
            if visible
                && matches_completion_prefix(&def.name, prefix)
                && seen.insert(def.name.clone())
            {
                let insert_text = if def.kind == SymKind::Function {
                    Some(format!("{}()", def.name))
                } else {
                    None
                };
                items.push(CompletionItem {
                    label: def.name.clone(),
                    kind: def.kind.lsp_completion_kind(),
                    detail: def.detail.clone(),
                    documentation: def.doc.clone(),
                    insert_text,
                });
            }
        }

        // Built-in functions, types, and keywords.
        for b in BUILTINS {
            if matches_completion_prefix(b.name, prefix) && seen.insert(b.name.to_string()) {
                items.push(CompletionItem {
                    label: b.name.to_string(),
                    kind: b.completion_kind,
                    detail: b.signature.to_string(),
                    documentation: Some(b.doc.to_string()),
                    insert_text: b.insert_text.map(str::to_string),
                });
            }
        }

        items
    }

    pub fn signature_help(&self, pos: Position) -> Option<SigInfo> {
        let offset = self.lines.pos_to_offset(&self.text, pos);
        let before = &self.text[..offset.min(self.text.len())];
        let (callee_text, active_param) = find_enclosing_call(before)?;
        let idx = self.active_index();
        let slop = self.scope_slop();

        // Check static/method call like `Arena.new`, `v.push`, `self.alloc.array<T>`.
        if let Some((lhs, raw_method)) = callee_text.rsplit_once('.') {
            let lhs = lhs.trim();
            let method = raw_method.split('<').next().unwrap_or(raw_method).trim();
            // User struct static or receiver method.
            if let Some(def) = idx
                .defs
                .iter()
                .find(|d| d.kind == SymKind::Method && d.owner.as_deref() == Some(lhs) && d.name == method)
            {
                return Some(SigInfo {
                    label: def.detail.clone(),
                    documentation: def.doc.clone(),
                    params: def
                        .params
                        .iter()
                        .map(|(n, t)| format!("{n}: {t}"))
                        .collect(),
                    active_param,
                });
            }
            // Receiver variable method.
            if let Some(ty) = resolve_receiver_type(idx, lhs, offset, slop) {
                if let Some((st_name, _)) = unwrap_struct_name(&ty)
                    && let Some(mids) = idx.struct_methods.get(st_name)
                {
                    for &mid in mids {
                        let def = &idx.defs[mid];
                        if def.name == method {
                            // Skip `self` parameter when calling as `v.method(...)`.
                            let params: Vec<String> = def
                                .params
                                .iter()
                                .skip(
                                    if def.params.first().map(|(n, _)| n.as_str()) == Some("self") {
                                        1
                                    } else {
                                        0
                                    },
                                )
                                .map(|(n, t)| format!("{n}: {t}"))
                                .collect();
                            return Some(SigInfo {
                                label: def.detail.clone(),
                                documentation: def.doc.clone(),
                                params,
                                active_param,
                            });
                        }
                    }
                }
                for m in builtin_members_for_type(&ty) {
                    if m.name == method && m.is_method {
                        return Some(SigInfo {
                            label: m.signature.to_string(),
                            documentation: Some(m.doc.to_string()),
                            params: m.params.iter().map(|s| s.to_string()).collect(),
                            active_param,
                        });
                    }
                }
            }
            // Static built-in method like `Arena.new`, `Vec<int>.new`, `DSU.new`.
            let lhs_base = lhs.split('<').next().unwrap_or(lhs).trim();
            for m in builtin_static_members(lhs_base) {
                if m.name == method {
                    return Some(SigInfo {
                        label: m.signature.to_string(),
                        documentation: Some(m.doc.to_string()),
                        params: m.params.iter().map(|s| s.to_string()).collect(),
                        active_param,
                    });
                }
            }
        }

        // Strip optional generic args from callee, e.g. `read<int>` -> `read`.
        let callee_base = callee_text
            .split('<')
            .next()
            .unwrap_or(callee_text)
            .trim();

        // User function.
        if let Some(def) = idx.defs.iter().rev().find(|d| {
            d.kind == SymKind::Function
                && d.name == callee_base
                && (d.scope_span.end == usize::MAX
                    || (d.name_span.start <= offset
                        && offset <= d.scope_span.end.saturating_add(slop)))
        }) {
            return Some(SigInfo {
                label: def.detail.clone(),
                documentation: def.doc.clone(),
                params: def
                    .params
                    .iter()
                    .map(|(n, t)| format!("{n}: {t}"))
                    .collect(),
                active_param,
            });
        }

        // Built-in function or type constructor (skip keywords/attributes).
        if let Some(b) = lookup_builtin_doc(callee_base)
            && b.completion_kind != 14
        {
            return Some(SigInfo {
                label: b.signature.to_string(),
                documentation: Some(b.doc.to_string()),
                params: b.params.iter().map(|s| s.to_string()).collect(),
                active_param,
            });
        }

        None
    }

    pub fn document_symbols(&self) -> Vec<(SymbolDef, Vec<SymbolDef>)> {
        let idx = self.active_index();
        let mut top = Vec::new();
        for def in &idx.defs {
            match def.kind {
                SymKind::Struct => {
                    let children: Vec<SymbolDef> = idx
                        .defs
                        .iter()
                        .filter(|d| {
                            matches!(d.kind, SymKind::Field | SymKind::Method)
                                && d.owner.as_deref() == Some(def.name.as_str())
                        })
                        .cloned()
                        .collect();
                    top.push((def.clone(), children));
                }
                SymKind::Function => {
                    top.push((def.clone(), Vec::new()));
                }
                SymKind::Variable if def.scope_span.end == usize::MAX => {
                    top.push((def.clone(), Vec::new()));
                }
                _ => {}
            }
        }
        top
    }

    /// Encode semantic tokens using LSP relative delta format:
    /// `[deltaLine, deltaStartChar, length, tokenType, tokenModifiers]`.
    pub fn semantic_tokens(&self) -> Vec<u32> {
        let mut raw_tokens: Vec<(usize, usize, u32, u32)> = Vec::new();

        // 1. Collect comments directly from source text (lexer skips them).
        collect_comment_spans(&self.text, &mut raw_tokens);

        // 2. Collect lexer tokens.
        let idx = self.active_index();
        let struct_names: HashSet<&str> = idx
            .defs
            .iter()
            .filter(|d| d.kind == SymKind::Struct)
            .map(|d| d.name.as_str())
            .collect();
        let fn_names: HashSet<&str> = idx
            .defs
            .iter()
            .filter(|d| matches!(d.kind, SymKind::Function | SymKind::Method))
            .map(|d| d.name.as_str())
            .collect();
        let param_spans: HashSet<(usize, usize)> = idx
            .defs
            .iter()
            .filter(|d| d.kind == SymKind::Parameter)
            .map(|d| (d.name_span.start, d.name_span.end))
            .collect();

        if let Ok(tokens) = lexer::tokenize(&self.text) {
            for (i, tok) in tokens.iter().enumerate() {
                if tok.span.end <= tok.span.start {
                    continue;
                }
                let prev = i.checked_sub(1).and_then(|k| tokens.get(k));
                let next = tokens.get(i + 1);
                let kind_id = match &tok.kind {
                    TokenKind::Fn
                    | TokenKind::Return
                    | TokenKind::If
                    | TokenKind::Else
                    | TokenKind::For
                    | TokenKind::In
                    | TokenKind::While
                    | TokenKind::Break
                    | TokenKind::Continue
                    | TokenKind::Val
                    | TokenKind::True
                    | TokenKind::False
                    | TokenKind::As
                    | TokenKind::Struct
                    | TokenKind::Null
                    | TokenKind::Stress
                    | TokenKind::Assert => Some(SEM_KEYWORD),
                    TokenKind::At => Some(SEM_MACRO),
                    TokenKind::IntLit(_) | TokenKind::FloatLit(_) => Some(SEM_NUMBER),
                    TokenKind::StrLit(_) | TokenKind::CharLit(_)
                    | TokenKind::FormatStart | TokenKind::FormatEnd | TokenKind::FormatText(_)
                    | TokenKind::FieldStart | TokenKind::FieldEnd { .. } => Some(SEM_STRING),
                    TokenKind::Ident(name) => {
                        if matches!(prev.map(|t| &t.kind), Some(TokenKind::At)) {
                            Some(SEM_MACRO)
                        } else if matches!(prev.map(|t| &t.kind), Some(TokenKind::Dot | TokenKind::QuestionDot)) {
                            if matches!(next.map(|t| &t.kind), Some(TokenKind::LParen | TokenKind::Lt)) {
                                Some(SEM_METHOD)
                            } else {
                                Some(SEM_PROPERTY)
                            }
                        } else if is_builtin_type_name(name) {
                            Some(SEM_TYPE)
                        } else if name == "Heap" {
                            Some(SEM_PROPERTY)
                        } else if struct_names.contains(name.as_str()) {
                            Some(SEM_STRUCT)
                        } else if param_spans.contains(&(tok.span.start, tok.span.end)) {
                            Some(SEM_PARAMETER)
                        } else if fn_names.contains(name.as_str())
                            || is_builtin_fn_name(name)
                            || matches!(next.map(|t| &t.kind), Some(TokenKind::LParen))
                        {
                            Some(SEM_FUNCTION)
                        } else {
                            Some(SEM_VARIABLE)
                        }
                    }
                    TokenKind::Plus
                    | TokenKind::Minus
                    | TokenKind::Star
                    | TokenKind::Slash
                    | TokenKind::Percent
                    | TokenKind::Eq
                    | TokenKind::EqEq
                    | TokenKind::BangEq
                    | TokenKind::Lt
                    | TokenKind::LtEq
                    | TokenKind::Gt
                    | TokenKind::GtEq
                    | TokenKind::AmpAmp
                    | TokenKind::PipePipe
                    | TokenKind::Bang
                    | TokenKind::DotDot
                    | TokenKind::DotDotEq
                    | TokenKind::Arrow
                    | TokenKind::Question
                    | TokenKind::QuestionDot
                    | TokenKind::QuestionQuestion => Some(SEM_OPERATOR),
                    _ => None,
                };
                if let Some(tk) = kind_id {
                    raw_tokens.push((tok.span.start, tok.span.end, tk, 0));
                }
            }
        }

        raw_tokens.sort_by_key(|t| (t.0, t.1));

        // Split multi-line tokens (e.g. block comments) per line and encode deltas.
        let mut data = Vec::with_capacity(raw_tokens.len() * 5);
        let mut prev_line = 0u32;
        let mut prev_col = 0u32;
        for (start, end, tk, mods) in raw_tokens {
            let start = self.text.floor_char_boundary(start.min(self.text.len()));
            let end = self.text.ceil_char_boundary(end.min(self.text.len()));
            if start >= self.text.len() || end <= start {
                continue;
            }
            let mut seg_start = start;
            while seg_start < end {
                let seg_end = self.text[seg_start..end]
                    .find('\n')
                    .map(|rel| seg_start + rel)
                    .unwrap_or(end);
                let trimmed_end = if seg_end > seg_start
                    && self.text.as_bytes()[seg_end - 1] == b'\r'
                {
                    seg_end - 1
                } else {
                    seg_end
                };
                if trimmed_end > seg_start {
                    let pos = self.lines.offset_to_pos(&self.text, seg_start);
                    let len_u16: u32 = self.text[seg_start..trimmed_end]
                        .chars()
                        .map(|c| c.len_utf16() as u32)
                        .sum();
                    if len_u16 > 0 {
                        let d_line = pos.line.saturating_sub(prev_line);
                        let d_col = if d_line == 0 {
                            pos.character.saturating_sub(prev_col)
                        } else {
                            pos.character
                        };
                        data.extend_from_slice(&[d_line, d_col, len_u16, tk, mods]);
                        prev_line = pos.line;
                        prev_col = pos.character;
                    }
                }
                seg_start = if seg_end < end { seg_end + 1 } else { end };
            }
        }
        data
    }
}

pub const SEMANTIC_TOKEN_TYPES: &[&str] = &[
    "keyword",   // 0
    "type",      // 1
    "struct",    // 2
    "function",  // 3
    "method",    // 4
    "parameter", // 5
    "variable",  // 6
    "property",  // 7
    "number",    // 8
    "string",    // 9
    "comment",   // 10
    "operator",  // 11
    "macro",     // 12
];

pub const SEMANTIC_TOKEN_MODIFIERS: &[&str] = &[
    "documentation", // bit 0 (1)
];

const SEM_KEYWORD: u32 = 0;
const SEM_TYPE: u32 = 1;
const SEM_STRUCT: u32 = 2;
const SEM_FUNCTION: u32 = 3;
const SEM_METHOD: u32 = 4;
const SEM_PARAMETER: u32 = 5;
const SEM_VARIABLE: u32 = 6;
const SEM_PROPERTY: u32 = 7;
const SEM_NUMBER: u32 = 8;
const SEM_STRING: u32 = 9;
const SEM_COMMENT: u32 = 10;
const SEM_OPERATOR: u32 = 11;
const SEM_MACRO: u32 = 12;

const SEM_MOD_DOCUMENTATION: u32 = 1 << 0;

fn collect_comment_spans(src: &str, out: &mut Vec<(usize, usize, u32, u32)>) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'\'' => {
                i += 1;
                if i < len && bytes[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
                if i < len && bytes[i] == b'\'' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                let start = i;
                let is_doc = i + 2 < len
                    && bytes[i + 2] == b'/'
                    && (i + 3 >= len || bytes[i + 3] != b'/');
                i += 2;
                while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                let mods = if is_doc { SEM_MOD_DOCUMENTATION } else { 0 };
                out.push((start, i, SEM_COMMENT, mods));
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
                    i = len;
                }
                out.push((start, i, SEM_COMMENT, 0));
            }
            _ => i += 1,
        }
    }
}

// =============================================================================
// Document Indexing (AST + TypedProgram)
// =============================================================================

struct IndexBuilder<'a> {
    src: &'a str,
    idx: DocIndex,
    var_scopes: Vec<HashMap<String, usize>>,
    fn_scopes: Vec<HashMap<String, usize>>,
    struct_ids: HashMap<String, usize>,
    main_vars: HashMap<String, Vec<Type>>,
    fn_vars: HashMap<String, HashMap<String, Vec<Type>>>,
    fn_key_stack: Vec<String>,
}

fn build_doc_index(src: &str, prog: &Program, typed: Option<&TypedProgram>) -> DocIndex {
    let mut main_vars: HashMap<String, Vec<Type>> = HashMap::new();
    let mut fn_vars: HashMap<String, HashMap<String, Vec<Type>>> = HashMap::new();
    if let Some(tp) = typed {
        collect_typed_stmts(&tp.main_stmts, &mut main_vars, &mut fn_vars, None);
        for f in &tp.functions {
            let mut f_map = std::mem::take(fn_vars.entry(f.name.clone()).or_default());
            collect_typed_stmts(&f.body, &mut f_map, &mut fn_vars, Some(&f.name));
            fn_vars.insert(f.name.clone(), f_map);
        }
    }

    let mut b = IndexBuilder {
        src,
        idx: DocIndex::default(),
        var_scopes: vec![HashMap::new()],
        fn_scopes: vec![HashMap::new()],
        struct_ids: HashMap::new(),
        main_vars,
        fn_vars,
        fn_key_stack: Vec::new(),
    };

    let full_doc = Span::new(0, usize::MAX);
    let mut field_def_types: Vec<(usize, &TypeExpr)> = Vec::new();
    let mut top_fn_ret_types: Vec<(usize, &TypeExpr)> = Vec::new();

    // Pass 1: register top-level structs and functions so forward references resolve cleanly.
    for stmt in &prog.stmts {
        match &stmt.kind {
            StmtKind::StructDecl {
                name,
                type_params,
                fields,
            } => {
                let name_span = find_ident_span(src, stmt.span, name);
                let tp_str = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", type_params.join(", "))
                };
                let mut detail = format!("struct {name}{tp_str} {{\n");
                let mut field_entries = Vec::new();
                for f in fields {
                    let fty = format_type_expr(&f.ty);
                    detail.push_str(&format!("    {}: {}\n", f.name, fty));
                    let resolved_ty = quick_resolve_type(&f.ty, &b.struct_ids);
                    field_entries.push((f.name.clone(), fty, resolved_ty));
                }
                detail.push('}');
                let doc = extract_doc_comment(src, stmt.span.start);
                let sid = b.push_def(SymbolDef {
                    id: 0,
                    name: name.clone(),
                    kind: SymKind::Struct,
                    owner: None,
                    name_span,
                    full_span: stmt.span,
                    scope_span: full_doc,
                    detail,
                    doc,
                    ty: Some(Type::Struct(name.clone(), Vec::new())),
                    params: Vec::new(),
                    ret_str: None,
                });
                b.struct_ids.insert(name.clone(), sid);
                b.idx.struct_fields.insert(name.clone(), field_entries);

                // Register each field as a child symbol.
                for f in fields {
                    let fspan = find_ident_span(src, f.span, &f.name);
                    let fty_s = format_type_expr(&f.ty);
                    let resolved = quick_resolve_type(&f.ty, &b.struct_ids);
                    let fdoc = extract_doc_comment(src, f.span.start);
                    let fid = b.push_def(SymbolDef {
                        id: 0,
                        name: f.name.clone(),
                        kind: SymKind::Field,
                        owner: Some(name.clone()),
                        name_span: fspan,
                        full_span: f.span,
                        scope_span: stmt.span,
                        detail: format!("{}.{}: {}", name, f.name, fty_s),
                        doc: fdoc,
                        ty: resolved,
                        params: Vec::new(),
                        ret_str: None,
                    });
                    field_def_types.push((fid, &f.ty));
                }
            }
            StmtKind::FnDecl {
                owner_type,
                name,
                type_params,
                params,
                ret_type,
                unchecked,
                deep,
                memo,
                ..
            } => {
                let id = b.register_fn_def(
                    owner_type.as_deref(),
                    name,
                    type_params,
                    params,
                    ret_type.as_ref(),
                    *unchecked,
                    *deep,
                    memo.as_ref(),
                    stmt.span,
                    full_doc,
                );
                if let Some(rt) = ret_type {
                    top_fn_ret_types.push((id, rt));
                }
                if let Some(ot) = owner_type {
                    b.idx.struct_methods.entry(ot.clone()).or_default().push(id);
                } else {
                    b.fn_scopes[0].insert(name.clone(), id);
                }
            }
            _ => {}
        }
    }

    // Re-resolve struct field types and top-level function/method return types now that all structs are known.
    let all_structs = b.struct_ids.clone();
    for (fid, fty) in field_def_types {
        b.idx.defs[fid].ty = quick_resolve_type(fty, &all_structs);
    }
    for (fn_id, rt) in top_fn_ret_types {
        b.idx.defs[fn_id].ty = quick_resolve_type(rt, &all_structs);
    }
    for stmt in &prog.stmts {
        if let StmtKind::StructDecl { name, fields, .. } = &stmt.kind {
            let mut entries = Vec::new();
            for f in fields {
                let fty_s = format_type_expr(&f.ty);
                let resolved = quick_resolve_type(&f.ty, &all_structs);
                entries.push((f.name.clone(), fty_s, resolved));
                b.visit_type_expr(&f.ty);
            }
            b.idx.struct_fields.insert(name.clone(), entries);
        }
    }

    // Pass 2: walk all statements and expressions to record local defs and all symbol references.
    for stmt in &prog.stmts {
        b.visit_stmt(stmt, full_doc, true);
    }

    b.idx
}

fn collect_typed_stmts(
    stmts: &[TypedStmt],
    map: &mut HashMap<String, Vec<Type>>,
    fn_vars: &mut HashMap<String, HashMap<String, Vec<Type>>>,
    parent_fn_key: Option<&str>,
) {
    for st in stmts {
        match st {
            TypedStmt::VarDecl { name, ty, .. } => {
                map.entry(name.clone()).or_default().push(ty.clone());
            }
            TypedStmt::TupleDecl { bindings, .. } => {
                for (name, ty, _) in bindings {
                    map.entry(name.clone()).or_default().push(ty.clone());
                }
            }
            TypedStmt::ForRange { var, start, body, .. } => {
                map.entry(var.clone()).or_default().push(start.ty.clone());
                collect_typed_stmts(body, map, fn_vars, parent_fn_key);
            }
            TypedStmt::ForEach {
                var, elem_ty, body, ..
            } => {
                map.entry(var.clone()).or_default().push(elem_ty.clone());
                collect_typed_stmts(body, map, fn_vars, parent_fn_key);
            }
            TypedStmt::If {
                then_body,
                else_body,
                ..
            } => {
                collect_typed_stmts(then_body, map, fn_vars, parent_fn_key);
                if let Some(eb) = else_body {
                    collect_typed_stmts(eb, map, fn_vars, parent_fn_key);
                }
            }
            TypedStmt::While { body, .. }
            | TypedStmt::UncheckedBlock { body }
            | TypedStmt::StressBlock { body, .. } => {
                collect_typed_stmts(body, map, fn_vars, parent_fn_key);
            }
            TypedStmt::LocalFn(TypedFn { name, body, .. }) => {
                let child_key = match parent_fn_key {
                    Some(p) => format!("{p}::{name}"),
                    None => name.clone(),
                };
                let mut child_map = std::mem::take(fn_vars.entry(child_key.clone()).or_default());
                collect_typed_stmts(body, &mut child_map, fn_vars, Some(&child_key));
                fn_vars.insert(child_key, child_map);
            }
            _ => {}
        }
    }
}

impl<'a> IndexBuilder<'a> {
    fn push_def(&mut self, mut def: SymbolDef) -> usize {
        let id = self.idx.defs.len();
        def.id = id;
        self.idx.defs.push(def);
        id
    }

    fn resolve_fn_var_key(&self, owner_type: Option<&str>, name: &str) -> String {
        let base = match owner_type {
            Some(ot) => format!("{ot}__{name}"),
            None => name.to_string(),
        };
        let candidate = if let Some(parent) = self.fn_key_stack.last() {
            format!("{parent}::{base}")
        } else {
            base
        };
        if self.fn_vars.contains_key(&candidate) {
            return candidate;
        }
        let prefix = format!("{candidate}__");
        if let Some(matched) = self.fn_vars.keys().filter(|k| k.starts_with(&prefix)).min() {
            return matched.clone();
        }
        candidate
    }

    fn take_inferred_type(&mut self, name: &str) -> Option<Type> {
        let map = if let Some(key) = self.fn_key_stack.last() {
            self.fn_vars.get_mut(key)?
        } else {
            &mut self.main_vars
        };
        let list = map.get_mut(name)?;
        if list.is_empty() {
            None
        } else {
            Some(list.remove(0))
        }
    }

    fn lookup_var(&self, name: &str) -> Option<usize> {
        for sc in self.var_scopes.iter().rev() {
            if let Some(&id) = sc.get(name) {
                return Some(id);
            }
        }
        None
    }

    fn lookup_fn(&self, name: &str) -> Option<usize> {
        for sc in self.fn_scopes.iter().rev() {
            if let Some(&id) = sc.get(name) {
                return Some(id);
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn register_fn_def(
        &mut self,
        owner_type: Option<&str>,
        name: &str,
        type_params: &[String],
        params: &[Param],
        ret_type: Option<&TypeExpr>,
        unchecked: bool,
        deep: bool,
        memo: Option<&Vec<Expr>>,
        full_span: Span,
        scope_span: Span,
    ) -> usize {
        let name_span = find_fn_name_span(self.src, full_span, owner_type, name);
        let mut attrs = String::new();
        if unchecked {
            attrs.push_str("@unchecked ");
        }
        if deep {
            attrs.push_str("@deep ");
        }
        if let Some(dims) = memo {
            if dims.is_empty() {
                attrs.push_str("@memo ");
            } else {
                attrs.push_str("@memo(...) ");
            }
        }
        let tp_str = if type_params.is_empty() {
            String::new()
        } else {
            format!("<{}>", type_params.join(", "))
        };
        let param_pairs: Vec<(String, String)> = params
            .iter()
            .map(|p| (p.name.clone(), format_type_expr(&p.ty)))
            .collect();
        let params_s = param_pairs
            .iter().zip(params)
            .map(|((n, t), p)| format!("{}{n}: {t}", p.mode.prefix()))
            .collect::<Vec<_>>()
            .join(", ");
        let ret_s = ret_type.map(format_type_expr);
        let qual_name = match owner_type {
            Some(ot) => format!("{ot}.{name}"),
            None => name.to_string(),
        };
        let detail = match &ret_s {
            Some(r) => format!("{attrs}fn {qual_name}{tp_str}({params_s}) -> {r}"),
            None => format!("{attrs}fn {qual_name}{tp_str}({params_s})"),
        };
        let doc = extract_doc_comment(self.src, full_span.start);
        self.push_def(SymbolDef {
            id: 0,
            name: name.to_string(),
            kind: if owner_type.is_some() {
                SymKind::Method
            } else {
                SymKind::Function
            },
            owner: owner_type.map(str::to_string),
            name_span,
            full_span,
            scope_span,
            detail,
            doc,
            ty: ret_type.and_then(|rt| quick_resolve_type(rt, &self.struct_ids)),
            params: param_pairs,
            ret_str: ret_s,
        })
    }

    fn visit_type_expr(&mut self, ty: &TypeExpr) {
        match &ty.kind {
            TypeExprKind::Named(n) => {
                if let Some(&sid) = self.struct_ids.get(n) {
                    self.idx.refs.push(SymbolRef {
                        span: ty.span,
                        def_id: sid,
                    });
                }
            }
            TypeExprKind::Generic { name, args } => {
                if let Some(&sid) = self.struct_ids.get(name) {
                    let nspan = find_ident_span(self.src, ty.span, name);
                    self.idx.refs.push(SymbolRef {
                        span: nspan,
                        def_id: sid,
                    });
                }
                for a in args {
                    if let TypeArg::Type(t) = a {
                        self.visit_type_expr(t);
                    }
                }
            }
            TypeExprKind::Array(i)
            | TypeExprKind::FixedArray(i, _)
            | TypeExprKind::Ptr(i)
            | TypeExprKind::Optional(i) => self.visit_type_expr(i),
            TypeExprKind::Tuple(ts) => {
                for t in ts {
                    self.visit_type_expr(t);
                }
            }
            TypeExprKind::Fn { params, ret } => {
                for p in params {
                    self.visit_type_expr(p);
                }
                self.visit_type_expr(ret);
            }
        }
    }

    fn visit_block(&mut self, stmts: &[Stmt], scope_span: Span) {
        self.var_scopes.push(HashMap::new());
        self.fn_scopes.push(HashMap::new());
        for s in stmts {
            self.visit_stmt(s, scope_span, false);
        }
        self.fn_scopes.pop();
        self.var_scopes.pop();
    }

    fn visit_stmt(&mut self, stmt: &Stmt, scope_span: Span, is_top_level: bool) {
        match &stmt.kind {
            StmtKind::StructDecl { .. } => {}
            StmtKind::FnDecl {
                owner_type,
                name,
                type_params,
                params,
                ret_type,
                body,
                unchecked,
                deep,
                memo,
            } => {
                if !is_top_level {
                    let id = self.register_fn_def(
                        owner_type.as_deref(),
                        name,
                        type_params,
                        params,
                        ret_type.as_ref(),
                        *unchecked,
                        *deep,
                        memo.as_ref(),
                        stmt.span,
                        scope_span,
                    );
                    self.fn_scopes.last_mut().unwrap().insert(name.clone(), id);
                }
                if let Some(ot) = owner_type
                    && let Some(&sid) = self.struct_ids.get(ot)
                {
                    let fn_kw = find_ident_span(self.src, stmt.span, "fn");
                    let ot_span = find_ident_span(self.src, Span::new(fn_kw.end, stmt.span.end), ot);
                    self.idx.refs.push(SymbolRef {
                        span: ot_span,
                        def_id: sid,
                    });
                }
                if let Some(dims) = memo {
                    for d in dims {
                        self.visit_expr(d);
                    }
                }
                for p in params {
                    self.visit_type_expr(&p.ty);
                }
                if let Some(rt) = ret_type {
                    self.visit_type_expr(rt);
                }
                let saved_var_scopes = if is_top_level {
                    Some(std::mem::replace(
                        &mut self.var_scopes,
                        vec![HashMap::new()],
                    ))
                } else {
                    self.var_scopes.push(HashMap::new());
                    None
                };
                self.fn_scopes.push(HashMap::new());
                let fn_key = self.resolve_fn_var_key(owner_type.as_deref(), name);
                self.fn_key_stack.push(fn_key);
                for p in params {
                    let pspan = find_ident_span(self.src, p.span, &p.name);
                    let ty_str = format_type_expr(&p.ty);
                    let resolved = quick_resolve_type(&p.ty, &self.struct_ids);
                    let pid = self.push_def(SymbolDef {
                        id: 0,
                        name: p.name.clone(),
                        kind: SymKind::Parameter,
                        owner: None,
                        name_span: pspan,
                        full_span: p.span,
                        scope_span: stmt.span,
                        detail: format!("(parameter) {}: {}", p.name, ty_str),
                        doc: None,
                        ty: resolved,
                        params: Vec::new(),
                        ret_str: None,
                    });
                    self.var_scopes
                        .last_mut()
                        .unwrap()
                        .insert(p.name.clone(), pid);
                }
                for s in body {
                    self.visit_stmt(s, stmt.span, false);
                }
                self.fn_key_stack.pop();
                self.fn_scopes.pop();
                if let Some(saved) = saved_var_scopes {
                    self.var_scopes = saved;
                } else {
                    self.var_scopes.pop();
                }
            }
            StmtKind::VarDecl {
                name,
                mutable,
                ty,
                init,
            } => {
                if let Some(t) = ty {
                    self.visit_type_expr(t);
                }
                self.visit_expr(init);
                let nspan = find_ident_span(self.src, stmt.span, name);
                let inferred = self
                    .take_inferred_type(name)
                    .or_else(|| ty.as_ref().and_then(|t| quick_resolve_type(t, &self.struct_ids)))
                    .or_else(|| self.infer_expr_fallback(init));
                let ty_s = inferred
                    .as_ref()
                    .map(Type::display)
                    .or_else(|| ty.as_ref().map(format_type_expr))
                    .unwrap_or_else(|| "?".into());
                let kw = if *mutable { "" } else { "val " };
                let doc = extract_doc_comment(self.src, stmt.span.start);
                let id = self.push_def(SymbolDef {
                    id: 0,
                    name: name.clone(),
                    kind: SymKind::Variable,
                    owner: None,
                    name_span: nspan,
                    full_span: stmt.span,
                    scope_span,
                    detail: format!("{kw}{name}: {ty_s}"),
                    doc,
                    ty: inferred,
                    params: Vec::new(),
                    ret_str: None,
                });
                self.var_scopes
                    .last_mut()
                    .unwrap()
                    .insert(name.clone(), id);
            }
            StmtKind::TupleBind {
                names,
                mutable,
                init,
            } => {
                self.visit_expr(init);
                let fallback_tuple = match self.infer_expr_fallback(init) {
                    Some(Type::Tuple(ts)) => Some(ts),
                    _ => None,
                };
                let mut search_from = stmt.span.start;
                for (i, name) in names.iter().enumerate() {
                    let nspan = find_ident_span(self.src, Span::new(search_from, stmt.span.end), name);
                    search_from = nspan.end;
                    if *mutable && let Some(existing) = self.lookup_var(name) {
                        self.idx.refs.push(SymbolRef {
                            span: nspan,
                            def_id: existing,
                        });
                    } else {
                        let inferred = self.take_inferred_type(name).or_else(|| {
                            fallback_tuple.as_ref().and_then(|ts| ts.get(i).cloned())
                        });
                        let ty_s = inferred
                            .as_ref()
                            .map(Type::display)
                            .unwrap_or_else(|| "?".into());
                        let kw = if *mutable { "" } else { "val " };
                        let id = self.push_def(SymbolDef {
                            id: 0,
                            name: name.clone(),
                            kind: SymKind::Variable,
                            owner: None,
                            name_span: nspan,
                            full_span: nspan,
                            scope_span,
                            detail: format!("{kw}{name}: {ty_s}"),
                            doc: None,
                            ty: inferred,
                            params: Vec::new(),
                            ret_str: None,
                        });
                        self.var_scopes
                            .last_mut()
                            .unwrap()
                            .insert(name.clone(), id);
                    }
                }
            }
            StmtKind::Assign { target, op, value } => {
                if *op == AssignOp::Assign
                    && let ExprKind::Ident(name) = &target.kind
                    && self.lookup_var(name).is_none()
                {
                    self.visit_expr(value);
                    let inferred = self
                        .take_inferred_type(name)
                        .or_else(|| self.infer_expr_fallback(value));
                    let ty_s = inferred
                        .as_ref()
                        .map(Type::display)
                        .unwrap_or_else(|| "?".into());
                    let doc = extract_doc_comment(self.src, stmt.span.start);
                    let id = self.push_def(SymbolDef {
                        id: 0,
                        name: name.clone(),
                        kind: SymKind::Variable,
                        owner: None,
                        name_span: target.span,
                        full_span: stmt.span,
                        scope_span,
                        detail: format!("{name}: {ty_s}"),
                        doc,
                        ty: inferred,
                        params: Vec::new(),
                        ret_str: None,
                    });
                    self.var_scopes
                        .last_mut()
                        .unwrap()
                        .insert(name.clone(), id);
                    return;
                }
                self.visit_expr(target);
                self.visit_expr(value);
            }
            StmtKind::If {
                cond,
                then_body,
                else_body,
            } => {
                self.visit_expr(cond);
                self.visit_block(then_body, stmt.span);
                if let Some(eb) = else_body {
                    self.visit_block(eb, stmt.span);
                }
            }
            StmtKind::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                self.visit_expr(start);
                self.visit_expr(end);
                self.var_scopes.push(HashMap::new());
                self.fn_scopes.push(HashMap::new());
                let vspan = find_ident_span(self.src, stmt.span, var);
                let inferred = self.take_inferred_type(var).or(Some(Type::Int));
                let ty_s = inferred
                    .as_ref()
                    .map(Type::display)
                    .unwrap_or_else(|| "int".into());
                let vid = self.push_def(SymbolDef {
                    id: 0,
                    name: var.clone(),
                    kind: SymKind::Variable,
                    owner: None,
                    name_span: vspan,
                    full_span: vspan,
                    scope_span: stmt.span,
                    detail: format!("val {var}: {ty_s}"),
                    doc: None,
                    ty: inferred,
                    params: Vec::new(),
                    ret_str: None,
                });
                self.var_scopes.last_mut().unwrap().insert(var.clone(), vid);
                for s in body {
                    self.visit_stmt(s, stmt.span, false);
                }
                self.fn_scopes.pop();
                self.var_scopes.pop();
            }
            StmtKind::ForEach { vars, iter, body, .. } => {
                self.visit_expr(iter);
                self.var_scopes.push(HashMap::new());
                self.fn_scopes.push(HashMap::new());
                let elem_ty = match self.infer_expr_fallback(iter) {
                    Some(Type::Array(i) | Type::FixedArray(i, _)) => Some(*i),
                    Some(Type::Str) => Some(Type::Char),
                    Some(Type::Collection(ref n, ref p))
                        if matches!(n.as_str(), "HashSet" | "OrderedSet" | "Deque") =>
                    {
                        p.first().cloned()
                    }
                    Some(Type::Collection(ref n, ref p))
                        if matches!(n.as_str(), "HashMap" | "OrderedMap") && p.len() == 2 =>
                    {
                        Some(Type::Tuple(p.clone()))
                    }
                    _ => None,
                };
                if vars.len() == 1 {
                    let var = &vars[0];
                    if var != "_" {
                        let vspan = find_ident_span(self.src, stmt.span, var);
                        let inferred = self.take_inferred_type(var).or(elem_ty);
                        let ty_s = inferred
                            .as_ref()
                            .map(Type::display)
                            .unwrap_or_else(|| "?".into());
                        let vid = self.push_def(SymbolDef {
                            id: 0,
                            name: var.clone(),
                            kind: SymKind::Variable,
                            owner: None,
                            name_span: vspan,
                            full_span: vspan,
                            scope_span: stmt.span,
                            detail: format!("{var}: {ty_s}"),
                            doc: None,
                            ty: inferred,
                            params: Vec::new(),
                            ret_str: None,
                        });
                        self.var_scopes.last_mut().unwrap().insert(var.clone(), vid);
                    }
                } else {
                    let tuple_elems = match elem_ty {
                        Some(Type::Tuple(ts)) => ts,
                        _ => Vec::new(),
                    };
                    for (i, var) in vars.iter().enumerate() {
                        if var == "_" {
                            continue;
                        }
                        let vspan = find_ident_span(self.src, stmt.span, var);
                        let inferred = self
                            .take_inferred_type(var)
                            .or_else(|| tuple_elems.get(i).cloned());
                        let ty_s = inferred
                            .as_ref()
                            .map(Type::display)
                            .unwrap_or_else(|| "?".into());
                        let vid = self.push_def(SymbolDef {
                            id: 0,
                            name: var.clone(),
                            kind: SymKind::Variable,
                            owner: None,
                            name_span: vspan,
                            full_span: vspan,
                            scope_span: stmt.span,
                            detail: format!("{var}: {ty_s}"),
                            doc: None,
                            ty: inferred,
                            params: Vec::new(),
                            ret_str: None,
                        });
                        self.var_scopes.last_mut().unwrap().insert(var.clone(), vid);
                    }
                }
                for s in body {
                    self.visit_stmt(s, stmt.span, false);
                }
                self.fn_scopes.pop();
                self.var_scopes.pop();
            }
            StmtKind::While { cond, body } => {
                self.visit_expr(cond);
                self.visit_block(body, stmt.span);
            }
            StmtKind::UncheckedBlock { body } => {
                self.visit_block(body, stmt.span);
            }
            StmtKind::StressBlock { iterations, body } => {
                self.visit_expr(iterations);
                self.visit_block(body, stmt.span);
            }
            StmtKind::Assert { cond } => self.visit_expr(cond),
            StmtKind::Return(e) => {
                if let Some(ex) = e {
                    self.visit_expr(ex);
                }
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::Expr(e) | StmtKind::TailExpr(e) => self.visit_expr(e),
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Ident(name) => {
                if let Some(id) = self.lookup_var(name).or_else(|| self.lookup_fn(name)) {
                    self.idx.refs.push(SymbolRef {
                        span: expr.span,
                        def_id: id,
                    });
                } else if let Some(&sid) = self.struct_ids.get(name) {
                    self.idx.refs.push(SymbolRef {
                        span: expr.span,
                        def_id: sid,
                    });
                }
            }
            ExprKind::StructLit {
                name,
                type_args,
                fields,
            } => {
                if let Some(&sid) = self.struct_ids.get(name) {
                    let nspan = find_ident_span(self.src, expr.span, name);
                    self.idx.refs.push(SymbolRef {
                        span: nspan,
                        def_id: sid,
                    });
                }
                for a in type_args {
                    if let TypeArg::Type(t) = a {
                        self.visit_type_expr(t);
                    }
                }
                let expr_start = expr.span.start.min(self.src.len());
                let expr_end = expr.span.end.min(self.src.len());
                let mut search_from = self.src[expr_start..expr_end]
                    .find('{')
                    .map(|rel| expr_start + rel + 1)
                    .unwrap_or(expr_start);
                for (fname, fe) in fields {
                    let val_start = fe.span.start.min(self.src.len()).max(search_from);
                    if let Some(fdef_id) = self.idx.defs.iter().find_map(|d| {
                        (d.kind == SymKind::Field
                            && d.owner.as_deref() == Some(name.as_str())
                            && d.name == *fname)
                            .then_some(d.id)
                    }) {
                        let region = &self.src[search_from..val_start];
                        let fspan = if let Some(colon_rel) = region.rfind(':') {
                            let before_colon = region[..colon_rel].trim_end();
                            let name_end = search_from + before_colon.len();
                            if before_colon.ends_with(fname.as_str()) {
                                Span::new(name_end - fname.len(), name_end)
                            } else {
                                find_ident_span(self.src, Span::new(search_from, val_start), fname)
                            }
                        } else {
                            find_ident_span(self.src, Span::new(search_from, val_start), fname)
                        };
                        self.idx.refs.push(SymbolRef {
                            span: fspan,
                            def_id: fdef_id,
                        });
                    }
                    self.visit_expr(fe);
                    search_from = fe.span.end.min(self.src.len()).max(search_from);
                }
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                if let Some(fid) = self.lookup_fn(callee) {
                    let nspan = find_ident_span(self.src, expr.span, callee);
                    self.idx.refs.push(SymbolRef {
                        span: nspan,
                        def_id: fid,
                    });
                }
                for a in type_args {
                    if let TypeArg::Type(t) = a {
                        self.visit_type_expr(t);
                    }
                }
                for a in args {
                    self.visit_expr(&a.value);
                }
            }
            ExprKind::MethodCall {
                receiver,
                method,
                type_args,
                args,
                has_parens,
            } => {
                self.visit_expr(receiver);
                // Link field or struct method reference if we can resolve the receiver struct!
                let member_span = find_member_span(self.src, receiver.span.end, expr.span.end, method);
                if let ExprKind::Ident(tn) = &receiver.kind
                    && self.lookup_var(tn).is_none()
                    && let Some(mids) = self.idx.struct_methods.get(tn)
                    && let Some(&mid) = mids.iter().find(|&&id| self.idx.defs[id].name == *method)
                {
                    self.idx.refs.push(SymbolRef {
                        span: member_span,
                        def_id: mid,
                    });
                } else if let Some(rty) = self.infer_expr_fallback(receiver)
                    && let Some((st_name, _)) = unwrap_struct_name(&rty)
                {
                    if *has_parens {
                        if let Some(mids) = self.idx.struct_methods.get(st_name)
                            && let Some(&mid) = mids.iter().find(|&&id| self.idx.defs[id].name == *method)
                        {
                            self.idx.refs.push(SymbolRef {
                                span: member_span,
                                def_id: mid,
                            });
                        }
                    } else if let Some(fdef) = self.idx.defs.iter().find(|d| {
                        d.kind == SymKind::Field
                            && d.owner.as_deref() == Some(st_name)
                            && d.name == *method
                    }) {
                        self.idx.refs.push(SymbolRef {
                            span: member_span,
                            def_id: fdef.id,
                        });
                    }
                }
                for a in type_args {
                    if let TypeArg::Type(t) = a {
                        self.visit_type_expr(t);
                    }
                }
                for a in args {
                    self.visit_expr(&a.value);
                }
            }
            ExprKind::OptField { receiver, field } => {
                self.visit_expr(receiver);
                if let Some(rty) = self.infer_expr_fallback(receiver)
                    && let Some((st_name, _)) = unwrap_struct_name(&rty)
                    && let Some(fdef) = self.idx.defs.iter().find(|d| {
                        d.kind == SymKind::Field
                            && d.owner.as_deref() == Some(st_name)
                            && d.name == *field
                    })
                {
                    let fspan = find_member_span(self.src, receiver.span.end, expr.span.end, field);
                    self.idx.refs.push(SymbolRef {
                        span: fspan,
                        def_id: fdef.id,
                    });
                }
            }
            ExprKind::Unary { expr: e, .. }
            | ExprKind::AddrOf(e)
            | ExprKind::Deref(e)
            | ExprKind::Unwrap(e) => self.visit_expr(e),
            ExprKind::Cast { expr: e, ty } => {
                self.visit_expr(e);
                self.visit_type_expr(ty);
            }
            ExprKind::Binary { lhs, rhs, .. }
            | ExprKind::Coalesce { lhs, rhs }
            | ExprKind::Range {
                start: lhs,
                end: rhs,
                ..
            } => {
                self.visit_expr(lhs);
                self.visit_expr(rhs);
            }
            ExprKind::If {
                cond,
                then_body,
                else_body,
            } => {
                self.visit_expr(cond);
                self.visit_block(then_body, expr.span);
                self.visit_block(else_body, expr.span);
            }
            ExprKind::Lambda {
                params,
                ret_type,
                body,
            } => {
                for p in params {
                    if let Some(te) = &p.ty {
                        self.visit_type_expr(te);
                    }
                }
                if let Some(rt) = ret_type {
                    self.visit_type_expr(rt);
                }
                self.var_scopes.push(HashMap::new());
                self.fn_scopes.push(HashMap::new());
                for p in params {
                    if p.name != "_" {
                        let resolved = p
                            .ty
                            .as_ref()
                            .and_then(|te| quick_resolve_type(te, &self.struct_ids));
                        let ty_str = resolved
                            .as_ref()
                            .map(Type::display)
                            .or_else(|| p.ty.as_ref().map(format_type_expr))
                            .unwrap_or_else(|| "?".into());
                        let name_span = find_ident_span(self.src, p.span, &p.name);
                        let pid = self.push_def(SymbolDef {
                            id: 0,
                            name: p.name.clone(),
                            kind: SymKind::Parameter,
                            owner: None,
                            name_span,
                            full_span: p.span,
                            scope_span: expr.span,
                            detail: format!("(parameter) {}: {}", p.name, ty_str),
                            doc: None,
                            ty: resolved,
                            params: Vec::new(),
                            ret_str: None,
                        });
                        self.var_scopes
                            .last_mut()
                            .unwrap()
                            .insert(p.name.clone(), pid);
                    }
                }
                for s in body {
                    self.visit_stmt(s, expr.span, false);
                }
                self.fn_scopes.pop();
                self.var_scopes.pop();
            }
            ExprKind::Index { target, index, .. } => {
                self.visit_expr(target);
                self.visit_expr(index);
            }
            ExprKind::Format(parts) => {
                for e in parts.iter().filter_map(|part| part.value()) {
                    self.visit_expr(e);
                }
            }
            ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
                for e in es {
                    self.visit_expr(e);
                }
            }
            ExprKind::ArrayRepeat { value, count } => {
                self.visit_expr(value);
                self.visit_expr(count);
            }
            ExprKind::FloatLit(_)
            | ExprKind::IntLit(_)
            | ExprKind::BoolLit(_)
            | ExprKind::StrLit(_)
            | ExprKind::CharLit(_)
            | ExprKind::NullLit => {}
        }
    }

    fn infer_expr_fallback(&self, expr: &Expr) -> Option<Type> {
        match &expr.kind {
            ExprKind::IntLit(_) => Some(Type::Int),
            ExprKind::CharLit(_) => Some(Type::Char),
            ExprKind::BoolLit(_) => Some(Type::Bool),
            ExprKind::FloatLit(_) => Some(Type::Float),
            ExprKind::StrLit(_) | ExprKind::Format(_) => Some(Type::Str),
            ExprKind::Ident(n) => {
                if n == "Heap" {
                    return Some(Type::Allocator);
                }
                let id = self.lookup_var(n)?;
                self.idx.defs[id].ty.clone()
            }
            ExprKind::StructLit { name, .. } => Some(Type::Struct(name.clone(), Vec::new())),
            ExprKind::Unwrap(inner) => match self.infer_expr_fallback(inner)? {
                Type::Optional(i) => Some(*i),
                other => Some(other),
            },
            ExprKind::AddrOf(inner) => Some(Type::Ptr(Box::new(self.infer_expr_fallback(inner)?))),
            ExprKind::Deref(inner) => match self.infer_expr_fallback(inner)? {
                Type::Ptr(i) => Some(*i),
                _ => None,
            },
            ExprKind::Cast { ty, .. } => quick_resolve_type(ty, &self.struct_ids),
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Not => Some(Type::Bool),
                _ => self.infer_expr_fallback(inner),
            },
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or => Some(Type::Bool),
                _ => {
                    let lhs_ty = self.infer_expr_fallback(lhs);
                    let rhs_ty = self.infer_expr_fallback(rhs);
                    match (op, lhs_ty.as_ref(), rhs_ty.as_ref()) {
                        (BinaryOp::Sub, Some(Type::Char), Some(Type::Char)) => Some(Type::Int),
                        (BinaryOp::Add, Some(Type::Char), Some(Type::Int))
                        | (BinaryOp::Sub, Some(Type::Char), Some(Type::Int))
                        | (BinaryOp::Add, Some(Type::Int), Some(Type::Char)) => Some(Type::Char),
                        _ => lhs_ty,
                    }
                }
            },
            ExprKind::If { then_body, else_body, .. } => {
                let tail_ty = |stmts: &[Stmt]| -> Option<Type> {
                    match stmts.last()?.kind {
                        StmtKind::Expr(ref e) | StmtKind::TailExpr(ref e) => {
                            self.infer_expr_fallback(e)
                        }
                        _ => None,
                    }
                };
                tail_ty(then_body).or_else(|| tail_ty(else_body))
            }
            ExprKind::Coalesce { lhs, rhs } => match self.infer_expr_fallback(lhs) {
                Some(Type::Optional(i)) => Some(*i),
                Some(t) => Some(t),
                None => self.infer_expr_fallback(rhs),
            },
            ExprKind::Index { target, .. } => match self.infer_expr_fallback(target)? {
                Type::Array(i) | Type::FixedArray(i, _) | Type::Ptr(i) => Some(*i),
                Type::Str => Some(Type::Char),
                Type::Collection(ref n, ref p) if matches!(n.as_str(), "HashMap" | "OrderedMap") => {
                    p.get(1).cloned()
                }
                _ => None,
            },
            ExprKind::ArrayLit(es) => Some(Type::Array(Box::new(
                es.first()
                    .and_then(|e| self.infer_expr_fallback(e))
                    .unwrap_or(Type::Int),
            ))),
            ExprKind::ArrayRepeat { value, .. } => Some(Type::Array(Box::new(
                self.infer_expr_fallback(value).unwrap_or(Type::Int),
            ))),
            ExprKind::TupleLit(es) => Some(Type::Tuple(
                es.iter()
                    .map(|e| self.infer_expr_fallback(e))
                    .collect::<Option<Vec<_>>>()?,
            )),
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                if let Some(fid) = self.lookup_fn(callee) {
                    return self.idx.defs[fid].ty.clone();
                }
                match callee.as_str() {
                    "read" => {
                        let resolved: Vec<Type> = type_args
                            .iter()
                            .filter_map(|a| match a {
                                TypeArg::Type(t) => quick_resolve_type(t, &self.struct_ids),
                                TypeArg::ConstInt(_, _) => None,
                            })
                            .collect();
                        if args.is_empty() {
                            if resolved.len() == 1 {
                                Some(resolved[0].clone())
                            } else if resolved.len() > 1 {
                                Some(Type::Tuple(resolved))
                            } else {
                                None
                            }
                        } else if args.len() == 1 && resolved.len() == 1 {
                            Some(Type::Array(Box::new(resolved[0].clone())))
                        } else {
                            None
                        }
                    }
                    "parse_float" | "sqrt" | "round" | "ceil" | "floor" => Some(Type::Float),
                    "min" | "max" | "abs" => args
                        .first()
                        .and_then(|a| self.infer_expr_fallback(&a.value))
                        .or(Some(Type::Int)),
                    "gcd" | "lcm" | "pow" | "pow_mod" | "floor_div" | "ceil_div" | "isqrt"
                    | "popcount" | "clz" | "ctz" | "lower_bound" | "upper_bound"
                    | "first_true" | "last_true" | "parse_int" | "random" => Some(Type::Int),
                    "has_next" | "chmin" | "chmax" | "regex_match" => Some(Type::Bool),
                    "kmp" | "prefix_function" | "z_function" | "random_array" => {
                        Some(Type::Array(Box::new(Type::Int)))
                    }
                    "chars" => Some(Type::Array(Box::new(Type::Char))),
                    "lines" | "regex_find_all" => Some(Type::Array(Box::new(Type::Str))),
                    "blocks" => Some(Type::Array(Box::new(Type::Array(Box::new(Type::Str))))),
                    "scan" => {
                        if let Some(arg) = args.get(1)
                            && let ExprKind::StrLit(pat) = &arg.value.kind
                        {
                            infer_scan_return_type(pat)
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            }
            ExprKind::MethodCall {
                receiver,
                method,
                type_args,
                args,
                ..
            } => {
                if let ExprKind::Ident(tn) = &receiver.kind
                    && self.lookup_var(tn).is_none()
                {
                    if method == "new" {
                        match tn.as_str() {
                            "Arena" => return Some(Type::Arena),
                            "Vec" => {
                                let elem = type_args.first().and_then(|a| match a {
                                    TypeArg::Type(t) => quick_resolve_type(t, &self.struct_ids),
                                    TypeArg::ConstInt(_, _) => None,
                                })?;
                                return Some(Type::Array(Box::new(elem)));
                            }
                            "mod" => return Some(Type::Collection("mod<M>".into(), Vec::new())),
                            "DSU" | "Fenwick" | "SegTree" | "Pos" | "BitSet" | "bigint"
                            | "ModInt" => return Some(Type::Collection(tn.clone(), Vec::new())),
                            "MinHeap" | "MaxHeap" | "Deque" | "HashSet" | "OrderedSet" | "Pool"
                            | "HashMap" | "OrderedMap" => {
                                let cargs: Vec<Type> = type_args
                                    .iter()
                                    .filter_map(|a| match a {
                                        TypeArg::Type(t) => {
                                            quick_resolve_type(t, &self.struct_ids)
                                        }
                                        TypeArg::ConstInt(_, _) => None,
                                    })
                                    .collect();
                                return Some(Type::Collection(tn.clone(), cargs));
                            }
                            _ => {}
                        }
                    }
                    if let Some(mids) = self.idx.struct_methods.get(tn)
                        && let Some(&mid) = mids.iter().find(|&&id| self.idx.defs[id].name == *method)
                    {
                        return self.idx.defs[mid].ty.clone();
                    }
                }
                let rty = self.infer_expr_fallback(receiver)?;
                if let Some((st_name, _)) = unwrap_struct_name(&rty) {
                    if let Some(fields) = self.idx.struct_fields.get(st_name)
                        && let Some((_, _, fty)) = fields.iter().find(|(n, _, _)| n == method)
                    {
                        return fty.clone();
                    }
                    if let Some(mids) = self.idx.struct_methods.get(st_name)
                        && let Some(&mid) = mids.iter().find(|&&id| self.idx.defs[id].name == *method)
                    {
                        return self.idx.defs[mid].ty.clone();
                    }
                }
                let first_targ = type_args.first().and_then(|a| match a {
                    TypeArg::Type(t) => quick_resolve_type(t, &self.struct_ids),
                    TypeArg::ConstInt(_, _) => None,
                });
                let first_arg = args.first().and_then(|a| self.infer_expr_fallback(&a.value));
                infer_builtin_method_return(&rty, method, first_targ, first_arg)
            }
            _ => None,
        }
    }
}

fn quick_resolve_type(ty: &TypeExpr, structs: &HashMap<String, usize>) -> Option<Type> {
    match &ty.kind {
        TypeExprKind::Named(n) => match n.as_str() {
            "int" => Some(Type::Int),
            "u64" => Some(Type::U64),
            "i128" => Some(Type::I128),
            "float" => Some(Type::Float),
            "bool" => Some(Type::Bool),
            "char" => Some(Type::Char),
            "str" => Some(Type::Str),
            "void" => Some(Type::Void),
            "Arena" => Some(Type::Arena),
            "Allocator" => Some(Type::Allocator),
            "DSU" | "Fenwick" | "SegTree" | "Pos" | "BitSet" | "bigint" | "ModInt" => {
                Some(Type::Collection(n.clone(), Vec::new()))
            }
            _ if structs.contains_key(n) => Some(Type::Struct(n.clone(), Vec::new())),
            _ => None,
        },
        TypeExprKind::Generic { name, args } => {
            if name == "mod" {
                return Some(Type::Collection("mod<M>".into(), Vec::new()));
            }
            let cargs: Vec<Type> = args
                .iter()
                .filter_map(|a| match a {
                    TypeArg::Type(t) => quick_resolve_type(t, structs),
                    TypeArg::ConstInt(_, _) => None,
                })
                .collect();
            if structs.contains_key(name) {
                Some(Type::Struct(name.clone(), cargs))
            } else {
                Some(Type::Collection(name.clone(), cargs))
            }
        }
        TypeExprKind::Array(i) => Some(Type::Array(Box::new(quick_resolve_type(i, structs)?))),
        TypeExprKind::FixedArray(i, n) => {
            Some(Type::FixedArray(Box::new(quick_resolve_type(i, structs)?), *n))
        }
        TypeExprKind::Ptr(i) => Some(Type::Ptr(Box::new(quick_resolve_type(i, structs)?))),
        TypeExprKind::Optional(i) => {
            Some(Type::Optional(Box::new(quick_resolve_type(i, structs)?)))
        }
        TypeExprKind::Tuple(ts) => Some(Type::Tuple(
            ts.iter()
                .map(|t| quick_resolve_type(t, structs))
                .collect::<Option<Vec<_>>>()?,
        )),
        TypeExprKind::Fn { params, ret } => Some(Type::Fn(
            params
                .iter()
                .map(|t| quick_resolve_type(t, structs))
                .collect::<Option<Vec<_>>>()?,
            Box::new(quick_resolve_type(ret, structs)?),
        )),
    }
}

fn format_type_expr(ty: &TypeExpr) -> String {
    match &ty.kind {
        TypeExprKind::Named(n) => n.clone(),
        TypeExprKind::Generic { name, args } => {
            let parts: Vec<String> = args
                .iter()
                .map(|a| match a {
                    TypeArg::Type(t) => format_type_expr(t),
                    TypeArg::ConstInt(n, _) => n.to_string(),
                })
                .collect();
            format!("{name}<{}>", parts.join(", "))
        }
        TypeExprKind::Array(i) => format!("[{}]", format_type_expr(i)),
        TypeExprKind::FixedArray(i, n) => format!("[{}; {n}]", format_type_expr(i)),
        TypeExprKind::Tuple(ts) => {
            let parts: Vec<String> = ts.iter().map(format_type_expr).collect();
            format!("({})", parts.join(", "))
        }
        TypeExprKind::Ptr(i) => format!("*{}", format_type_expr(i)),
        TypeExprKind::Optional(i) => format!("{}?", format_type_expr(i)),
        TypeExprKind::Fn { params, ret } => {
            let parts: Vec<String> = params.iter().map(format_type_expr).collect();
            let r = format_type_expr(ret);
            if r == "void" {
                format!("fn({})", parts.join(", "))
            } else {
                format!("fn({}) -> {r}", parts.join(", "))
            }
        }
    }
}

fn find_ident_span(src: &str, within: Span, ident: &str) -> Span {
    let start = within.start.min(src.len());
    let end = within.end.min(src.len());
    let slice = &src[start..end];
    let mut search = 0;
    while let Some(rel) = slice[search..].find(ident) {
        let abs = start + search + rel;
        let abs_end = abs + ident.len();
        let left_ok = abs == 0
            || !src.as_bytes()[abs - 1].is_ascii_alphanumeric() && src.as_bytes()[abs - 1] != b'_';
        let right_ok = abs_end >= src.len()
            || !src.as_bytes()[abs_end].is_ascii_alphanumeric()
                && src.as_bytes()[abs_end] != b'_';
        if left_ok && right_ok {
            return Span::new(abs, abs_end);
        }
        search += rel + 1;
    }
    Span::new(start, (start + ident.len()).min(end))
}

fn find_fn_name_span(src: &str, within: Span, owner: Option<&str>, name: &str) -> Span {
    let start = within.start.min(src.len());
    let end = within.end.min(src.len());
    let slice = &src[start..end];
    let search_start = if let Some(ot) = owner {
        let pat = format!("{ot}.");
        slice.find(&pat).map(|o| start + o + pat.len()).unwrap_or(start)
    } else if let Some(o) = slice.find("fn") {
        start + o + 2
    } else {
        start
    };
    find_ident_span(src, Span::new(search_start, end), name)
}

fn find_member_span(src: &str, after: usize, end: usize, name: &str) -> Span {
    let s = after.min(src.len());
    let e = end.min(src.len());
    find_ident_span(src, Span::new(s, e), name)
}

/// Extract consecutive `///` docstring lines immediately preceding `decl_start`.
/// Normal `//` comments, `////` banners, and docstrings separated by blank lines are ignored.
fn extract_doc_comment(src: &str, decl_start: usize) -> Option<String> {
    let decl_start = decl_start.min(src.len());
    let line_start = src[..decl_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    if !src[line_start..decl_start].trim().is_empty() {
        return None;
    }
    let before_line = src[..line_start].strip_suffix('\n').unwrap_or("");
    let before_line = before_line.strip_suffix('\r').unwrap_or(before_line);
    let mut lines: Vec<&str> = Vec::new();
    for line in before_line.split('\n').rev() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("///")
            && !rest.starts_with('/')
        {
            lines.push(rest.strip_prefix(' ').unwrap_or(rest));
        } else {
            break;
        }
    }
    if lines.is_empty() {
        None
    } else {
        lines.reverse();
        Some(lines.join("\n"))
    }
}

fn find_symbol_at(idx: &DocIndex, offset: usize) -> Option<(&SymbolDef, Span)> {
    // Prefer exact ref span first, then def name span.
    for r in &idx.refs {
        if r.span.start <= offset && offset <= r.span.end {
            return Some((&idx.defs[r.def_id], r.span));
        }
    }
    for d in &idx.defs {
        if d.name_span.start <= offset && offset <= d.name_span.end {
            return Some((d, d.name_span));
        }
    }
    None
}

fn word_at(src: &str, offset: usize) -> Option<(String, Span)> {
    let bytes = src.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let mut i = offset.min(bytes.len());
    if i == bytes.len() || !(bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
            i -= 1;
        } else {
            return None;
        }
    }
    let mut start = i;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    let mut end = i + 1;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    if start > 0 && bytes[start - 1] == b'@' {
        return Some((src[start - 1..end].to_string(), Span::new(start - 1, end)));
    }
    Some((src[start..end].to_string(), Span::new(start, end)))
}

fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !matches!(
        s,
        "fn" | "return"
            | "if"
            | "else"
            | "for"
            | "in"
            | "while"
            | "break"
            | "continue"
            | "val"
            | "true"
            | "false"
            | "as"
            | "struct"
            | "null"
            | "stress"
            | "assert"
    )
}

fn is_builtin_type_name(s: &str) -> bool {
    matches!(
        s,
        "int"
            | "u64"
            | "i128"
            | "float"
            | "bool"
            | "char"
            | "str"
            | "void"
            | "Arena"
            | "Allocator"
            | "Vec"
            | "HashMap"
            | "HashSet"
            | "OrderedMap"
            | "OrderedSet"
            | "MinHeap"
            | "MaxHeap"
            | "Deque"
            | "Pos"
            | "DSU"
            | "Fenwick"
            | "SegTree"
            | "BitSet"
            | "Pool"
            | "ModInt"
            | "mod"
            | "bigint"
    )
}

fn is_builtin_fn_name(s: &str) -> bool {
    BUILTINS
        .iter()
        .any(|b| b.completion_kind == 3 && b.name == s)
}

/// Case-insensitive subsequence match so fuzzy completion clients (e.g. `mini.fuzzy`)
/// receive built-in types and functions regardless of casing (`hash` -> `HashMap`, `dsu` -> `DSU`).
fn matches_completion_prefix(candidate: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    let mut cand_chars = candidate.bytes().map(|b| b.to_ascii_lowercase());
    for pb in prefix.bytes().map(|b| b.to_ascii_lowercase()) {
        if !cand_chars.any(|cb| cb == pb) {
            return false;
        }
    }
    true
}

fn infer_scan_return_type(pat: &str) -> Option<Type> {
    let mut fields = Vec::new();
    let bytes = pat.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(close) = pat[i + 1..].find('}')
        {
            let kind = &pat[i + 1..i + 1 + close];
            let ty = match kind {
                "int" => Type::Int,
                "u64" => Type::U64,
                "i128" => Type::I128,
                "float" => Type::Float,
                "str" => Type::Str,
                _ => return None,
            };
            fields.push(ty);
            i = i + 2 + close;
            continue;
        }
        i += 1;
    }
    match fields.len() {
        0 => None,
        1 => Some(fields.remove(0)),
        _ => Some(Type::Tuple(fields)),
    }
}

fn infer_builtin_method_return(
    rty: &Type,
    method: &str,
    first_targ: Option<Type>,
    first_arg: Option<Type>,
) -> Option<Type> {
    match rty {
        Type::Arena => match method {
            "new" => Some(Type::Ptr(Box::new(first_arg?))),
            "array" => Some(Type::Ptr(Box::new(first_targ?))),
            "allocator" => Some(Type::Allocator),
            _ => None,
        },
        Type::Allocator => match method {
            "new" => Some(Type::Ptr(Box::new(first_arg?))),
            "array" => Some(Type::Ptr(Box::new(first_targ?))),
            _ => None,
        },
        Type::Array(elem) => match method {
            "len" | "count" => Some(Type::Int),
            "empty" => Some(Type::Bool),
            "pop" | "last" | "min" | "max" => Some((**elem).clone()),
            "copy" | "clone" | "filter" => Some(rty.clone()),
            _ => None,
        },
        Type::FixedArray(elem, _) => match method {
            "len" | "count" => Some(Type::Int),
            "empty" => Some(Type::Bool),
            "last" | "min" | "max" => Some((**elem).clone()),
            "filter" => Some(Type::Array(elem.clone())),
            _ => None,
        },
        Type::Str => match method {
            "len" => Some(Type::Int),
            "empty" => Some(Type::Bool),
            "trim" | "copy" | "clone" => Some(Type::Str),
            "split" => Some(Type::Array(Box::new(Type::Str))),
            "chars" => Some(Type::Array(Box::new(Type::Char))),
            _ => None,
        },
        Type::Collection(name, p) => match (name.as_str(), method) {
            ("Pool", "new") => p.first().map(|t| Type::Ptr(Box::new(t.clone()))),
            ("Pos", "r" | "c") => Some(Type::Int),
            ("HashMap" | "OrderedMap", "get") => p.get(1).cloned(),
            ("MinHeap" | "MaxHeap", "pop" | "top")
            | ("Deque", "pop_front" | "pop_back" | "front" | "back")
            | ("OrderedSet", "first" | "last") => p.first().cloned(),
            ("bigint", "str") => Some(Type::Str),
            (_, "pow" | "inv") if name == "ModInt" || name.starts_with("mod<") => Some(rty.clone()),
            (_, "value" | "mod") if name == "ModInt" || name.starts_with("mod<") => Some(Type::Int),
            ("BitSet", "get") => Some(Type::Bool),
            (_, "copy" | "clone") if name != "Pool" => Some(rty.clone()),
            (_, "len" | "count" | "find" | "size" | "components" | "prefix" | "sum") => {
                Some(Type::Int)
            }
            (_, "empty" | "contains" | "insert" | "remove" | "same" | "unite") => {
                Some(Type::Bool)
            }
            _ => None,
        },
        _ => None,
    }
}

fn extract_ident_prefix(before: &str) -> &str {
    let bytes = before.as_bytes();
    let mut i = bytes.len();
    while i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        i -= 1;
    }
    &before[i..]
}

fn extract_attr_prefix(before: &str) -> Option<&str> {
    let prefix = extract_ident_prefix(before);
    let head = &before[..before.len() - prefix.len()];
    if head.ends_with('@') {
        Some(prefix)
    } else {
        None
    }
}

fn scan_receiver_before_dot(recv_end: &str) -> Option<&str> {
    // Walk backward across a receiver expression (`a`, `g[u]`, `cur.ch[id]!`, `arena.allocator()`, `Arena`),
    // stopping cleanly at binary/prefix operators like `..`, prefix `!`, and `??`.
    let bytes = recv_end.as_bytes();
    let mut i = bytes.len();
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t') {
        i -= 1;
    }
    let end = i;
    let mut bracket = 0i32;
    let mut paren = 0i32;
    let mut angle = 0i32;
    while i > 0 {
        let b = bytes[i - 1];
        match b {
            b']' => bracket += 1,
            b'[' => {
                if bracket == 0 {
                    break;
                }
                bracket -= 1;
            }
            b')' => paren += 1,
            b'(' => {
                if paren == 0 {
                    break;
                }
                paren -= 1;
            }
            b'>' if paren == 0 && bracket == 0 => angle += 1,
            b'<' if paren == 0 && bracket == 0 => {
                if angle == 0 {
                    break;
                }
                angle -= 1;
            }
            _ if bracket > 0 || paren > 0 || angle > 0 => {}
            b'.' => {
                // Stop before range operator `..` (e.g. `0..v.len()`, `i..a.len()`).
                if i < 2 || bytes[i - 2] == b'.' {
                    break;
                }
            }
            b'!' => {
                // Postfix unwrap `!` is never immediately followed by an identifier char;
                // `!a.empty()` is prefix logical NOT and must stop here.
                if i < end && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    break;
                }
            }
            b'?' => {
                // Only include `?` when part of optional chaining `?.` (not `??`).
                if i >= end || bytes[i] != b'.' || (i >= 2 && bytes[i - 2] == b'?') {
                    break;
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' => {}
            _ => break,
        }
        i -= 1;
    }
    let recv = recv_end[i..end].trim();
    if recv.is_empty() { None } else { Some(recv) }
}

fn extract_dot_context(before: &str) -> Option<(&str, &str)> {
    let prefix = extract_ident_prefix(before);
    let head = &before[..before.len() - prefix.len()];
    let recv_end = if let Some(h) = head.strip_suffix("?.") {
        h
    } else {
        let h = head.strip_suffix('.')?;
        if h.ends_with('.') {
            return None; // range `..`
        }
        h
    };
    let recv = scan_receiver_before_dot(recv_end)?;
    Some((recv, prefix))
}

fn extract_member_receiver(src: &str, word_span: Span) -> Option<&str> {
    let head = src[..word_span.start.min(src.len())].trim_end_matches([' ', '\t']);
    let recv_end = if let Some(h) = head.strip_suffix("?.") {
        h
    } else {
        let h = head.strip_suffix('.')?;
        if h.ends_with('.') {
            return None;
        }
        h
    };
    scan_receiver_before_dot(recv_end)
}

fn find_enclosing_call(before: &str) -> Option<(&str, usize)> {
    let bytes = before.as_bytes();
    let mut depth = 0i32;
    let mut commas = 0usize;
    let mut open_pos = None;
    let mut in_str = false;
    for i in (0..bytes.len()).rev() {
        let b = bytes[i];
        if b == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_str = !in_str;
            continue;
        }
        if in_str {
            continue;
        }
        match b {
            b')' | b']' | b'}' => depth += 1,
            b'(' => {
                if depth == 0 {
                    open_pos = Some(i);
                    break;
                }
                depth -= 1;
            }
            b'[' | b'{' => {
                if depth == 0 {
                    return None;
                }
                depth -= 1;
            }
            b',' if depth == 0 => commas += 1,
            _ => {}
        }
    }
    let open = open_pos?;
    let head = before[..open].trim_end();
    let hbytes = head.as_bytes();
    let end = hbytes.len();
    let mut start = end;
    let mut angle = 0i32;
    let mut bracket = 0i32;
    let mut paren = 0i32;
    while start > 0 {
        let b = hbytes[start - 1];
        match b {
            b']' => bracket += 1,
            b'[' => {
                if bracket == 0 {
                    break;
                }
                bracket -= 1;
            }
            b')' => paren += 1,
            b'(' => {
                if paren == 0 {
                    break;
                }
                paren -= 1;
            }
            b'>' if paren == 0 && bracket == 0 => angle += 1,
            b'<' if paren == 0 && bracket == 0 => {
                if angle == 0 {
                    break;
                }
                angle -= 1;
            }
            _ if angle > 0 || bracket > 0 || paren > 0 => {}
            b'.' => {
                if start < 2 || hbytes[start - 2] == b'.' {
                    break;
                }
            }
            b'!' => {
                if start < end && (hbytes[start].is_ascii_alphanumeric() || hbytes[start] == b'_')
                {
                    break;
                }
            }
            b'?' => {
                if start >= end || hbytes[start] != b'.' || (start >= 2 && hbytes[start - 2] == b'?')
                {
                    break;
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' => {}
            _ => break,
        }
        start -= 1;
    }
    let callee = head[start..].trim();
    if callee.is_empty() {
        None
    } else {
        Some((callee, commas))
    }
}

fn unwrap_struct_name(ty: &Type) -> Option<(&str, &[Type])> {
    match ty {
        Type::Struct(n, a) => Some((n.as_str(), a.as_slice())),
        Type::Ptr(i) | Type::Optional(i) => unwrap_struct_name(i),
        _ => None,
    }
}

enum ResolvedMember<'a> {
    UserDef(&'a SymbolDef),
    BuiltinStatic {
        type_name: &'static str,
        doc: &'static MemberDoc,
    },
    BuiltinInstance {
        ty: Type,
        type_key: &'static str,
        doc: &'static MemberDoc,
    },
    MemoClear {
        fn_name: String,
        def_span: Span,
    },
}

fn resolve_member_info<'a>(
    idx: &'a DocIndex,
    recv: &str,
    member: &str,
    offset: usize,
    slop: usize,
) -> Option<ResolvedMember<'a>> {
    // 1. Static member on built-in type (`Arena.new`, `Vec<int>.new`, `DSU.new`, ...).
    let base_recv = recv.split('<').next().unwrap_or(recv).trim();
    if let Some(tk) = builtin_static_type_key(base_recv) {
        for m in builtin_static_members(tk) {
            if m.name == member {
                return Some(ResolvedMember::BuiltinStatic {
                    type_name: tk,
                    doc: m,
                });
            }
        }
    }

    // 2. Static method on user struct (`MyVec.new`, `MyVec<int>.new`).
    if let Some(mids) = idx.struct_methods.get(base_recv) {
        for &mid in mids {
            if idx.defs[mid].name == member {
                return Some(ResolvedMember::UserDef(&idx.defs[mid]));
            }
        }
    }

    // 3. `@memo` function `.clear()`.
    if member == "clear"
        && let Some(def) = idx.defs.iter().find(|d| {
            d.kind == SymKind::Function && d.name == recv && d.detail.contains("@memo")
        })
    {
        return Some(ResolvedMember::MemoClear {
            fn_name: def.name.clone(),
            def_span: def.name_span,
        });
    }

    // 4. Instance field or method on resolved receiver type.
    let ty = resolve_receiver_type(idx, recv, offset, slop)?;
    if let Some((st_name, _)) = unwrap_struct_name(&ty) {
        if let Some(fdef) = idx.defs.iter().find(|d| {
            d.kind == SymKind::Field && d.owner.as_deref() == Some(st_name) && d.name == member
        }) {
            return Some(ResolvedMember::UserDef(fdef));
        }
        if let Some(mids) = idx.struct_methods.get(st_name) {
            for &mid in mids {
                if idx.defs[mid].name == member {
                    return Some(ResolvedMember::UserDef(&idx.defs[mid]));
                }
            }
        }
    } else if let Some(type_key) = builtins_stub::type_stub_key(&ty) {
        for m in builtin_members_for_type(&ty) {
            if m.name == member {
                return Some(ResolvedMember::BuiltinInstance {
                    ty,
                    type_key,
                    doc: m,
                });
            }
        }
    }
    None
}

fn find_matching_open_paren(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if !s.ends_with(')') {
        return None;
    }
    let mut depth = 0i32;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_simple_type_str(idx: &DocIndex, s: &str) -> Option<Type> {
    let s = s.trim();
    if let Some(inner) = s.strip_suffix('?') {
        return Some(Type::Optional(Box::new(parse_simple_type_str(idx, inner)?)));
    }
    if let Some(inner) = s.strip_prefix('*') {
        return Some(Type::Ptr(Box::new(parse_simple_type_str(idx, inner)?)));
    }
    if s.starts_with('[') && s.ends_with(']') {
        let inner = &s[1..s.len() - 1];
        return Some(Type::Array(Box::new(parse_simple_type_str(idx, inner)?)));
    }
    if let Some(lt) = s.find('<')
        && s.ends_with('>')
    {
        let base = s[..lt].trim();
        let inner = &s[lt + 1..s.len() - 1];
        if base == "mod" {
            return Some(Type::Collection("mod<M>".into(), Vec::new()));
        }
        if base == "Vec" {
            return Some(Type::Array(Box::new(parse_simple_type_str(idx, inner)?)));
        }
        let args: Vec<Type> = inner
            .split(',')
            .filter_map(|p| parse_simple_type_str(idx, p))
            .collect();
        if idx.struct_fields.contains_key(base) {
            return Some(Type::Struct(base.to_string(), args));
        }
        return Some(Type::Collection(base.to_string(), args));
    }
    match s {
        "int" => Some(Type::Int),
        "u64" => Some(Type::U64),
        "i128" => Some(Type::I128),
        "float" => Some(Type::Float),
        "bool" => Some(Type::Bool),
        "char" => Some(Type::Char),
        "str" => Some(Type::Str),
        "void" => Some(Type::Void),
        "Arena" => Some(Type::Arena),
        "Allocator" => Some(Type::Allocator),
        "DSU" | "Fenwick" | "SegTree" | "Pos" | "BitSet" | "bigint" | "ModInt" => {
            Some(Type::Collection(s.to_string(), Vec::new()))
        }
        _ if idx.struct_fields.contains_key(s) => Some(Type::Struct(s.to_string(), Vec::new())),
        _ => None,
    }
}

fn resolve_receiver_type(idx: &DocIndex, recv: &str, offset: usize, slop: usize) -> Option<Type> {
    let recv = recv.trim();
    if recv == "Heap" {
        return Some(Type::Allocator);
    }
    // Strip outer balanced parens like `(*p)`.
    if recv.starts_with('(') && find_matching_open_paren(recv) == Some(0) {
        return resolve_receiver_type(idx, &recv[1..recv.len() - 1], offset, slop);
    }
    if let Some(inner) = recv.strip_prefix('*') {
        return match resolve_receiver_type(idx, inner, offset, slop)? {
            Type::Ptr(i) => Some(*i),
            _ => None,
        };
    }
    if let Some(inner) = recv.strip_suffix('!').or_else(|| recv.strip_suffix('?')) {
        let t = resolve_receiver_type(idx, inner, offset, slop)?;
        return match t {
            Type::Optional(i) => Some(*i),
            other => Some(other),
        };
    }
    // Call or chained method call like `arena.allocator()`, `Arena.new()`, `DSU(n)`, `read<int>(n)`
    if let Some(open_paren) = find_matching_open_paren(recv) {
        let callee_part = recv[..open_paren].trim();
        let args_part = recv[open_paren + 1..recv.len() - 1].trim();
        if let Some((lhs, raw_method)) = callee_part.rsplit_once('.') {
            let lhs = lhs.trim();
            let (method, first_targ) = if let Some(lt) = raw_method.find('<')
                && raw_method.ends_with('>')
            {
                let m = raw_method[..lt].trim();
                let ta = raw_method[lt + 1..raw_method.len() - 1]
                    .split(',')
                    .next()
                    .and_then(|s| parse_simple_type_str(idx, s));
                (m, ta)
            } else {
                (raw_method.trim(), None)
            };
            if lhs == "Arena" && method == "new" {
                return Some(Type::Arena);
            }
            if let Some(mids) = idx.struct_methods.get(lhs)
                && let Some(&mid) = mids.iter().find(|&&id| idx.defs[id].name == method)
            {
                return idx.defs[mid].ty.clone();
            }
            let lhs_ty = resolve_receiver_type(idx, lhs, offset, slop)?;
            if let Some((st_name, _)) = unwrap_struct_name(&lhs_ty)
                && let Some(mids) = idx.struct_methods.get(st_name)
                && let Some(&mid) = mids.iter().find(|&&id| idx.defs[id].name == method)
            {
                return idx.defs[mid].ty.clone();
            }
            let first_arg = if args_part.is_empty() {
                None
            } else {
                resolve_receiver_type(idx, args_part.split(',').next().unwrap_or(""), offset, slop)
            };
            return infer_builtin_method_return(&lhs_ty, method, first_targ, first_arg);
        }
        // Free function / built-in constructor call: `DSU(n)`, `HashMap<int, int>()`, `read<str>()`, `lines()`
        let (base, type_args_str) = if let Some(lt) = callee_part.find('<')
            && callee_part.ends_with('>')
        {
            (
                callee_part[..lt].trim(),
                Some(&callee_part[lt + 1..callee_part.len() - 1]),
            )
        } else {
            (callee_part, None)
        };
        if let Some(def) = idx.defs.iter().rev().find(|d| {
            d.kind == SymKind::Function
                && d.name == base
                && (d.scope_span.end == usize::MAX
                    || (d.name_span.start <= offset
                        && offset <= d.scope_span.end.saturating_add(slop)))
        }) {
            return def.ty.clone();
        }
        match base {
            "read" => {
                let targs: Vec<Type> = type_args_str
                    .unwrap_or("")
                    .split(',')
                    .filter_map(|s| parse_simple_type_str(idx, s))
                    .collect();
                if args_part.is_empty() {
                    if targs.len() == 1 {
                        return Some(targs[0].clone());
                    } else if targs.len() > 1 {
                        return Some(Type::Tuple(targs));
                    }
                } else if targs.len() == 1 {
                    return Some(Type::Array(Box::new(targs[0].clone())));
                }
            }
            "Vec" => {
                let elem = type_args_str
                    .and_then(|s| parse_simple_type_str(idx, s))?;
                return Some(Type::Array(Box::new(elem)));
            }
            "mod" => return Some(Type::Collection("mod<M>".into(), Vec::new())),
            "DSU" | "Fenwick" | "SegTree" | "Pos" | "BitSet" | "bigint" | "ModInt" => {
                return Some(Type::Collection(base.to_string(), Vec::new()));
            }
            "MinHeap" | "MaxHeap" | "Deque" | "HashSet" | "OrderedSet" | "Pool" | "HashMap"
            | "OrderedMap" => {
                let cargs: Vec<Type> = type_args_str
                    .unwrap_or("")
                    .split(',')
                    .filter_map(|s| parse_simple_type_str(idx, s))
                    .collect();
                return Some(Type::Collection(base.to_string(), cargs));
            }
            "lines" | "regex_find_all" => return Some(Type::Array(Box::new(Type::Str))),
            "blocks" => return Some(Type::Array(Box::new(Type::Array(Box::new(Type::Str))))),
            "kmp" | "prefix_function" | "z_function" | "random_array" => {
                return Some(Type::Array(Box::new(Type::Int)));
            }
            "chars" => return Some(Type::Array(Box::new(Type::Char))),
            _ => {}
        }
        return None;
    }
    // Indexed access like `g[u]` or `a[0]`
    if let Some(base_end) = recv.rfind('[') && recv.ends_with(']') {
        let base = &recv[..base_end];
        let base_ty = resolve_receiver_type(idx, base, offset, slop)?;
        return match base_ty {
            Type::Array(i) | Type::FixedArray(i, _) | Type::Ptr(i) => Some(*i),
            Type::Str => Some(Type::Char),
            Type::Collection(ref n, ref p) if matches!(n.as_str(), "HashMap" | "OrderedMap") => {
                p.get(1).cloned()
            }
            _ => None,
        };
    }
    // Chained field access like `a.next` or `self.alloc`
    if let Some((lhs, field)) = recv.rsplit_once('.') {
        let lhs_ty = resolve_receiver_type(idx, lhs, offset, slop)?;
        if let Some((st_name, _)) = unwrap_struct_name(&lhs_ty)
            && let Some(fields) = idx.struct_fields.get(st_name)
            && let Some((_, _, fty)) = fields.iter().find(|(n, _, _)| n == field)
        {
            return fty.clone();
        }
        return infer_builtin_method_return(&lhs_ty, field, None, None);
    }
    // Local / in-scope variable
    idx.defs
        .iter()
        .rev()
        .find(|d| {
            matches!(d.kind, SymKind::Variable | SymKind::Parameter)
                && d.name == recv
                && d.name_span.start <= offset
                && offset <= d.scope_span.end.saturating_add(slop)
        })
        .and_then(|d| d.ty.clone())
}

fn complete_dot_members(
    idx: &DocIndex,
    recv: &str,
    prefix: &str,
    offset: usize,
    slop: usize,
) -> Vec<CompletionItem> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();

    // 1. Static members on built-in type names (`Arena.`, `Vec<int>.`, `DSU.`).
    let base_recv = recv.split('<').next().unwrap_or(recv).trim();
    for m in builtin_static_members(base_recv) {
        if matches_completion_prefix(m.name, prefix) && seen.insert(m.name.to_string()) {
            items.push(CompletionItem {
                label: m.name.to_string(),
                kind: 2,
                detail: m.signature.to_string(),
                documentation: Some(m.doc.to_string()),
                insert_text: if m.is_generic {
                    None
                } else {
                    Some(format!("{}()", m.name))
                },
            });
        }
    }

    // 2. Static methods on a user struct (`MyVec.`, `MyVec<int>.`).
    if let Some(mids) = idx.struct_methods.get(base_recv) {
        for &mid in mids {
            let def = &idx.defs[mid];
            if matches_completion_prefix(&def.name, prefix) && seen.insert(def.name.clone()) {
                items.push(CompletionItem {
                    label: def.name.clone(),
                    kind: SymKind::Method.lsp_completion_kind(),
                    detail: def.detail.clone(),
                    documentation: def.doc.clone(),
                    insert_text: Some(format!("{}()", def.name)),
                });
            }
        }
    }

    // 3. `@memo` function `.clear()`.
    if idx.defs.iter().any(|d| {
        d.kind == SymKind::Function && d.name == recv && d.detail.contains("@memo")
    }) && matches_completion_prefix("clear", prefix)
        && seen.insert("clear".into())
    {
        items.push(CompletionItem {
            label: "clear".into(),
            kind: 2,
            detail: "fn clear()".into(),
            documentation: Some("Clear the @memo cache.".into()),
            insert_text: Some("clear()".into()),
        });
    }

    // 4. Instance fields & methods based on resolved receiver type.
    if let Some(ty) = resolve_receiver_type(idx, recv, offset, slop) {
        if let Some((st_name, _)) = unwrap_struct_name(&ty) {
            if let Some(fields) = idx.struct_fields.get(st_name) {
                for (fname, fty_s, _) in fields {
                    if matches_completion_prefix(fname, prefix) && seen.insert(fname.clone()) {
                        items.push(CompletionItem {
                            label: fname.clone(),
                            kind: SymKind::Field.lsp_completion_kind(),
                            detail: format!("{fname}: {fty_s}"),
                            documentation: None,
                            insert_text: None,
                        });
                    }
                }
            }
            if let Some(mids) = idx.struct_methods.get(st_name) {
                for &mid in mids {
                    let def = &idx.defs[mid];
                    if def.name != "drop"
                        && matches_completion_prefix(&def.name, prefix)
                        && seen.insert(def.name.clone())
                    {
                        items.push(CompletionItem {
                            label: def.name.clone(),
                            kind: SymKind::Method.lsp_completion_kind(),
                            detail: def.detail.clone(),
                            documentation: def.doc.clone(),
                            insert_text: Some(format!("{}()", def.name)),
                        });
                    }
                }
            }
        } else {
            for m in builtin_members_for_type(&ty) {
                if matches_completion_prefix(m.name, prefix) && seen.insert(m.name.to_string()) {
                    items.push(CompletionItem {
                        label: m.name.to_string(),
                        kind: if m.is_method { 2 } else { 5 },
                        detail: m.signature.to_string(),
                        documentation: Some(m.doc.to_string()),
                        insert_text: if m.is_method && !m.is_generic {
                            Some(format!("{}()", m.name))
                        } else {
                            None
                        },
                    });
                }
            }
        }
    }

    items
}

fn attribute_completions(prefix: &str) -> Vec<CompletionItem> {
    let attrs = [
        (
            "unchecked",
            "@unchecked",
            "Disable bounds, overflow, and unwrap checks inside a block or function for SIMD hot loops.",
        ),
        (
            "deep",
            "@deep",
            "Lower a recursive function onto a heap frame stack (safe for 200,000+ depth).",
        ),
        (
            "memo",
            "@memo / @memo(d1, d2, ...)",
            "Memoize function results with hash storage or checked dense flat-array storage.",
        ),
    ];
    attrs
        .iter()
        .filter(|(name, _, _)| matches_completion_prefix(name, prefix))
        .map(|(name, sig, doc)| CompletionItem {
            label: (*name).to_string(),
            kind: 14,
            detail: (*sig).to_string(),
            documentation: Some((*doc).to_string()),
            insert_text: None,
        })
        .collect()
}

// =============================================================================
// Built-in Documentation, Methods, and Signatures Catalog
// =============================================================================

pub(crate) struct MemberDoc {
    pub name: &'static str,
    pub is_method: bool,
    pub is_generic: bool,
    pub signature: &'static str,
    pub params: &'static [&'static str],
    pub doc: &'static str,
}

fn builtin_static_type_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "Arena" => "Arena",
        "Vec" => "Vec",
        "HashMap" => "HashMap",
        "HashSet" => "HashSet",
        "OrderedMap" => "OrderedMap",
        "OrderedSet" => "OrderedSet",
        "MinHeap" => "MinHeap",
        "MaxHeap" => "MaxHeap",
        "Deque" => "Deque",
        "Pool" => "Pool",
        "Pos" => "Pos",
        "DSU" => "DSU",
        "Fenwick" => "Fenwick",
        "SegTree" => "SegTree",
        "BitSet" => "BitSet",
        "ModInt" => "ModInt",
        "mod" => "mod",
        "bigint" => "bigint",
        _ => return None,
    })
}

pub(crate) fn builtin_static_members(type_name: &str) -> &'static [MemberDoc] {
    match type_name {
        "Arena" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "Arena.new() -> Arena",
            params: &[],
            doc: "Create a chunked-slab bump arena with stable pointer addresses and O(1) bulk reset().",
        }],
        "Vec" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "Vec.new<T>([fill: T, n: int]) -> Vec<T>",
            params: &["fill?: T", "n?: int"],
            doc: "Create an empty Vec or a Vec of length n filled with fill.",
        }],
        "HashMap" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "HashMap.new<K, V>() -> HashMap<K, V>",
            params: &[],
            doc: "Create an empty open-addressed anti-hack hash map.",
        }],
        "HashSet" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "HashSet.new<K>() -> HashSet<K>",
            params: &[],
            doc: "Create an empty open-addressed anti-hack hash set.",
        }],
        "OrderedMap" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "OrderedMap.new<K, V>() -> OrderedMap<K, V>",
            params: &[],
            doc: "Create an empty balanced-tree ordered map.",
        }],
        "OrderedSet" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "OrderedSet.new<K>() -> OrderedSet<K>",
            params: &[],
            doc: "Create an empty balanced-tree ordered set.",
        }],
        "MinHeap" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "MinHeap.new<T>() -> MinHeap<T>",
            params: &[],
            doc: "Create an empty binary min-heap.",
        }],
        "MaxHeap" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "MaxHeap.new<T>() -> MaxHeap<T>",
            params: &[],
            doc: "Create an empty binary max-heap.",
        }],
        "Deque" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "Deque.new<T>() -> Deque<T>",
            params: &[],
            doc: "Create an empty double-ended queue.",
        }],
        "Pool" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "Pool.new<T>() -> Pool<T>",
            params: &[],
            doc: "Create an empty reusable slab pool allocator.",
        }],
        "Pos" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "Pos.new(r: int, c: int) -> Pos",
            params: &["r: int", "c: int"],
            doc: "Create a 2D coordinate with fields `.r` and `.c`.",
        }],
        "DSU" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "DSU.new(n: int) -> DSU",
            params: &["n: int"],
            doc: "Create a disjoint-set union of size n.",
        }],
        "Fenwick" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "Fenwick.new(n: int) -> Fenwick",
            params: &["n: int"],
            doc: "Create a Fenwick tree of size n.",
        }],
        "SegTree" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "SegTree.new(n: int | a: [int]) -> SegTree",
            params: &["n: int | a: [int]"],
            doc: "Create a segment tree of size n or initialized from array a.",
        }],
        "BitSet" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "BitSet.new(n: int) -> BitSet",
            params: &["n: int"],
            doc: "Create a bitset of n bits.",
        }],
        "ModInt" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "ModInt.new(val: int, mod: int) -> ModInt",
            params: &["val: int", "mod: int"],
            doc: "Create a runtime-modulus modular integer.",
        }],
        "mod" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: true,
            signature: "mod.new<M>(val: int) -> mod<M>",
            params: &["val: int"],
            doc: "Create a compile-time-modulus modular integer.",
        }],
        "bigint" => &[MemberDoc {
            name: "new",
            is_method: true,
            is_generic: false,
            signature: "bigint.new(val: int | str) -> bigint",
            params: &["val: int | str"],
            doc: "Create an arbitrary-precision signed integer.",
        }],
        _ => &[],
    }
}

pub(crate) fn builtin_members_for_type(ty: &Type) -> &'static [MemberDoc] {
    match ty {
        Type::Array(_) => &[
            MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of elements." },
            MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if length is 0." },
            MemberDoc { name: "push", is_method: true, is_generic: false, signature: "push(x: T)", params: &["x: T"], doc: "Append element to the back." },
            MemberDoc { name: "pop", is_method: true, is_generic: false, signature: "pop() -> T", params: &[], doc: "Remove and return the last element (traps if empty)." },
            MemberDoc { name: "last", is_method: true, is_generic: false, signature: "last() -> T", params: &[], doc: "Return the last element (traps if empty)." },
            MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy([l: int, r: int]) -> [T]", params: &["l: int", "r: int"], doc: "Return an independent copy of the array or [l, r) subrange." },
            MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone([l: int, r: int]) -> [T]", params: &["l: int", "r: int"], doc: "Return an independent copy of the array or [l, r) subrange." },
            MemberDoc { name: "sort", is_method: true, is_generic: false, signature: "sort([cmp: fn(T, T) -> bool])", params: &["cmp?: fn(T, T) -> bool"], doc: "Sort elements in place (ascending by default, or with a custom comparator)." },
            MemberDoc { name: "count", is_method: true, is_generic: false, signature: "count(x_or_pred: T | fn(T) -> bool) -> int", params: &["x_or_pred"], doc: "Count elements equal to a value or matching a predicate." },
            MemberDoc { name: "filter", is_method: true, is_generic: false, signature: "filter(pred: fn(T) -> bool) -> Vec<T>", params: &["pred: fn(T) -> bool"], doc: "Return a new Vec containing elements where pred(x) is true." },
            MemberDoc { name: "map", is_method: true, is_generic: false, signature: "map(f: fn(T) -> U) -> Vec<U>", params: &["f: fn(T) -> U"], doc: "Return a new Vec applying f(x) to each element." },
            MemberDoc { name: "min", is_method: true, is_generic: false, signature: "min() -> T", params: &[], doc: "Return the minimum element (traps if empty)." },
            MemberDoc { name: "max", is_method: true, is_generic: false, signature: "max() -> T", params: &[], doc: "Return the maximum element (traps if empty)." },
        ],
        Type::FixedArray(_, _) => &[
            MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Fixed array length." },
            MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if length is 0." },
            MemberDoc { name: "last", is_method: true, is_generic: false, signature: "last() -> T", params: &[], doc: "Return the last element (traps if empty)." },
            MemberDoc { name: "sort", is_method: true, is_generic: false, signature: "sort([cmp: fn(T, T) -> bool])", params: &["cmp?: fn(T, T) -> bool"], doc: "Sort elements in place (ascending by default, or with a custom comparator)." },
            MemberDoc { name: "count", is_method: true, is_generic: false, signature: "count(x_or_pred: T | fn(T) -> bool) -> int", params: &["x_or_pred"], doc: "Count elements equal to a value or matching a predicate." },
            MemberDoc { name: "filter", is_method: true, is_generic: false, signature: "filter(pred: fn(T) -> bool) -> Vec<T>", params: &["pred: fn(T) -> bool"], doc: "Return a new Vec containing elements where pred(x) is true." },
            MemberDoc { name: "map", is_method: true, is_generic: false, signature: "map(f: fn(T) -> U) -> Vec<U>", params: &["f: fn(T) -> U"], doc: "Return a new Vec applying f(x) to each element." },
            MemberDoc { name: "min", is_method: true, is_generic: false, signature: "min() -> T", params: &[], doc: "Return the minimum element (traps if empty)." },
            MemberDoc { name: "max", is_method: true, is_generic: false, signature: "max() -> T", params: &[], doc: "Return the maximum element (traps if empty)." },
        ],
        Type::Str => &[
            MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> str", params: &[], doc: "Return an independent string." },
            MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> str", params: &[], doc: "Return an independent string." },
            MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Byte length of the string." },
            MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if string is empty." },
            MemberDoc { name: "trim", is_method: true, is_generic: false, signature: "trim() -> str", params: &[], doc: "Strip leading and trailing ASCII whitespace." },
            MemberDoc { name: "split", is_method: true, is_generic: false, signature: "split([delim: str]) -> [str]", params: &["delim: str"], doc: "Split on whitespace (0 args) or a delimiter string." },
            MemberDoc { name: "chars", is_method: true, is_generic: false, signature: "chars() -> [char]", params: &[], doc: "Decode UTF-8 into an array of Unicode scalar character values." },
        ],
        Type::Arena => &[
            MemberDoc { name: "new", is_method: true, is_generic: false, signature: "new(value: T) -> *T", params: &["value: T"], doc: "Bump-allocate a value at a stable address in this arena." },
            MemberDoc { name: "array", is_method: true, is_generic: true, signature: "array<T>(n: int) -> *T", params: &["n: int"], doc: "Bump-allocate a contiguous array of n elements." },
            MemberDoc { name: "reset", is_method: true, is_generic: false, signature: "reset()", params: &[], doc: "Destroy live objects and reset slab cursor in O(1) (poisons in debug/ASan)." },
            MemberDoc { name: "allocator", is_method: true, is_generic: false, signature: "allocator() -> Allocator", params: &[], doc: "Return an Allocator handle backed by this arena." },
        ],
        Type::Allocator => &[
            MemberDoc { name: "new", is_method: true, is_generic: false, signature: "new(value: T) -> *T", params: &["value: T"], doc: "Allocate a single value using this allocator." },
            MemberDoc { name: "array", is_method: true, is_generic: true, signature: "array<T>(n: int) -> *T", params: &["n: int"], doc: "Allocate a contiguous array of n elements." },
            MemberDoc { name: "free", is_method: true, is_generic: false, signature: "free(ptr: *T, count: int)", params: &["ptr: *T", "count: int"], doc: "Free a heap-allocated array (no-op on an Arena allocator)." },
        ],
        Type::Collection(name, _) => match name.as_str() {
            "Pos" => &[
                MemberDoc { name: "r", is_method: false, is_generic: false, signature: "r: int", params: &[], doc: "Row coordinate." },
                MemberDoc { name: "c", is_method: false, is_generic: false, signature: "c: int", params: &[], doc: "Column coordinate." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> Pos", params: &[], doc: "Return a copy of this position." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> Pos", params: &[], doc: "Return a copy of this position." },
            ],
            "HashMap" | "OrderedMap" => &[
                MemberDoc { name: "get", is_method: true, is_generic: false, signature: "get(key: K, fallback: V) -> V", params: &["key: K", "fallback: V"], doc: "Look up key without inserting." },
                MemberDoc { name: "contains", is_method: true, is_generic: false, signature: "contains(key: K) -> bool", params: &["key: K"], doc: "True if key exists." },
                MemberDoc { name: "remove", is_method: true, is_generic: false, signature: "remove(key: K) -> bool", params: &["key: K"], doc: "Remove key; returns whether it existed." },
                MemberDoc { name: "clear", is_method: true, is_generic: false, signature: "clear()", params: &[], doc: "Remove all entries." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of entries." },
                MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if empty." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy()", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone()", params: &[], doc: "Return an independent copy." },
            ],
            "HashSet" => &[
                MemberDoc { name: "insert", is_method: true, is_generic: false, signature: "insert(key: K) -> bool", params: &["key: K"], doc: "Insert key; returns true if new." },
                MemberDoc { name: "contains", is_method: true, is_generic: false, signature: "contains(key: K) -> bool", params: &["key: K"], doc: "True if key is present." },
                MemberDoc { name: "remove", is_method: true, is_generic: false, signature: "remove(key: K) -> bool", params: &["key: K"], doc: "Remove key; returns whether it existed." },
                MemberDoc { name: "clear", is_method: true, is_generic: false, signature: "clear()", params: &[], doc: "Remove all elements." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of elements." },
                MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if empty." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy()", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone()", params: &[], doc: "Return an independent copy." },
            ],
            "OrderedSet" => &[
                MemberDoc { name: "insert", is_method: true, is_generic: false, signature: "insert(key: K) -> bool", params: &["key: K"], doc: "Insert key; returns true if new." },
                MemberDoc { name: "contains", is_method: true, is_generic: false, signature: "contains(key: K) -> bool", params: &["key: K"], doc: "True if key is present." },
                MemberDoc { name: "remove", is_method: true, is_generic: false, signature: "remove(key: K) -> bool", params: &["key: K"], doc: "Remove key." },
                MemberDoc { name: "first", is_method: true, is_generic: false, signature: "first() -> K", params: &[], doc: "Smallest element (traps if empty)." },
                MemberDoc { name: "last", is_method: true, is_generic: false, signature: "last() -> K", params: &[], doc: "Largest element (traps if empty)." },
                MemberDoc { name: "clear", is_method: true, is_generic: false, signature: "clear()", params: &[], doc: "Remove all elements." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of elements." },
                MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if empty." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy()", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone()", params: &[], doc: "Return an independent copy." },
            ],
            "MinHeap" | "MaxHeap" => &[
                MemberDoc { name: "push", is_method: true, is_generic: false, signature: "push(x: T)", params: &["x: T"], doc: "Push an element onto the heap." },
                MemberDoc { name: "top", is_method: true, is_generic: false, signature: "top() -> T", params: &[], doc: "Peek at the top element (traps if empty)." },
                MemberDoc { name: "pop", is_method: true, is_generic: false, signature: "pop() -> T", params: &[], doc: "Remove and return the top element (traps if empty)." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of elements." },
                MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if empty." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy()", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone()", params: &[], doc: "Return an independent copy." },
            ],
            "Deque" => &[
                MemberDoc { name: "push_front", is_method: true, is_generic: false, signature: "push_front(x: T)", params: &["x: T"], doc: "Push element to the front." },
                MemberDoc { name: "push_back", is_method: true, is_generic: false, signature: "push_back(x: T)", params: &["x: T"], doc: "Push element to the back." },
                MemberDoc { name: "pop_front", is_method: true, is_generic: false, signature: "pop_front() -> T", params: &[], doc: "Pop and return front element." },
                MemberDoc { name: "pop_back", is_method: true, is_generic: false, signature: "pop_back() -> T", params: &[], doc: "Pop and return back element." },
                MemberDoc { name: "front", is_method: true, is_generic: false, signature: "front() -> T", params: &[], doc: "Peek front element." },
                MemberDoc { name: "back", is_method: true, is_generic: false, signature: "back() -> T", params: &[], doc: "Peek back element." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of elements." },
                MemberDoc { name: "empty", is_method: true, is_generic: false, signature: "empty() -> bool", params: &[], doc: "True if empty." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy()", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone()", params: &[], doc: "Return an independent copy." },
            ],
            "DSU" => &[
                MemberDoc { name: "find", is_method: true, is_generic: false, signature: "find(i: int) -> int", params: &["i: int"], doc: "Return representative of i's component." },
                MemberDoc { name: "same", is_method: true, is_generic: false, signature: "same(a: int, b: int) -> bool", params: &["a: int", "b: int"], doc: "True if a and b are in the same component." },
                MemberDoc { name: "unite", is_method: true, is_generic: false, signature: "unite(a: int, b: int) -> bool", params: &["a: int", "b: int"], doc: "Merge components of a and b; returns true if merged." },
                MemberDoc { name: "size", is_method: true, is_generic: false, signature: "size(i: int) -> int", params: &["i: int"], doc: "Size of i's component." },
                MemberDoc { name: "components", is_method: true, is_generic: false, signature: "components() -> int", params: &[], doc: "Current number of connected components." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> DSU", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> DSU", params: &[], doc: "Return an independent copy." },
            ],
            "Fenwick" => &[
                MemberDoc { name: "add", is_method: true, is_generic: false, signature: "add(i: int, delta: int)", params: &["i: int", "delta: int"], doc: "Add delta to index i." },
                MemberDoc { name: "prefix", is_method: true, is_generic: false, signature: "prefix(r: int) -> int", params: &["r: int"], doc: "Sum over half-open [0, r)." },
                MemberDoc { name: "sum", is_method: true, is_generic: false, signature: "sum(l: int, r: int) -> int", params: &["l: int", "r: int"], doc: "Sum over half-open [l, r)." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> Fenwick", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> Fenwick", params: &[], doc: "Return an independent copy." },
            ],
            "SegTree" => &[
                MemberDoc { name: "set", is_method: true, is_generic: false, signature: "set(i: int, x: int)", params: &["i: int", "x: int"], doc: "Set index i to x." },
                MemberDoc { name: "sum", is_method: true, is_generic: false, signature: "sum(l: int, r: int) -> int", params: &["l: int", "r: int"], doc: "Sum over half-open [l, r)." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> SegTree", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> SegTree", params: &[], doc: "Return an independent copy." },
            ],
            "BitSet" => &[
                MemberDoc { name: "get", is_method: true, is_generic: false, signature: "get(i: int) -> bool", params: &["i: int"], doc: "Read bit i." },
                MemberDoc { name: "set", is_method: true, is_generic: false, signature: "set(i: int, [val: bool])", params: &["i: int", "val: bool"], doc: "Set bit i (default true)." },
                MemberDoc { name: "flip", is_method: true, is_generic: false, signature: "flip(i: int)", params: &["i: int"], doc: "Flip bit i." },
                MemberDoc { name: "count", is_method: true, is_generic: false, signature: "count() -> int", params: &[], doc: "Count set bits." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Total bit length." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> BitSet", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> BitSet", params: &[], doc: "Return an independent copy." },
            ],
            "Pool" => &[
                MemberDoc { name: "new", is_method: true, is_generic: false, signature: "new(val: T) -> *T", params: &["val: T"], doc: "Allocate a value from the reusable slab pool." },
                MemberDoc { name: "free", is_method: true, is_generic: false, signature: "free(ptr: *T)", params: &["ptr: *T"], doc: "Destroy object and recycle its slot (checks ownership)." },
                MemberDoc { name: "reset", is_method: true, is_generic: false, signature: "reset()", params: &[], doc: "Destroy all live objects and reset the pool." },
                MemberDoc { name: "len", is_method: true, is_generic: false, signature: "len() -> int", params: &[], doc: "Number of live objects." },
            ],
            "bigint" => &[
                MemberDoc { name: "str", is_method: true, is_generic: false, signature: "str() -> str", params: &[], doc: "Convert bigint to decimal string." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> bigint", params: &[], doc: "Return an independent copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> bigint", params: &[], doc: "Return an independent copy." },
            ],
            _ if name == "ModInt" || name.starts_with("mod<") => &[
                MemberDoc { name: "pow", is_method: true, is_generic: false, signature: "pow(e: int) -> Self", params: &["e: int"], doc: "Modular exponentiation (e >= 0)." },
                MemberDoc { name: "inv", is_method: true, is_generic: false, signature: "inv() -> Self", params: &[], doc: "Modular inverse (traps if not invertible)." },
                MemberDoc { name: "value", is_method: true, is_generic: false, signature: "value() -> int", params: &[], doc: "Canonical residue in [0, M)." },
                MemberDoc { name: "mod", is_method: true, is_generic: false, signature: "mod() -> int", params: &[], doc: "Modulus M." },
                MemberDoc { name: "copy", is_method: true, is_generic: false, signature: "copy() -> Self", params: &[], doc: "Return a copy." },
                MemberDoc { name: "clone", is_method: true, is_generic: false, signature: "clone() -> Self", params: &[], doc: "Return a copy." },
            ],
            _ => &[],
        },
        _ => &[],
    }
}

pub(crate) struct BuiltinDoc {
    pub name: &'static str,
    pub completion_kind: u32,
    pub signature: &'static str,
    pub params: &'static [&'static str],
    pub doc: &'static str,
    pub insert_text: Option<&'static str>,
}

fn lookup_builtin_doc(name: &str) -> Option<&'static BuiltinDoc> {
    BUILTINS.iter().find(|b| b.name == name)
}

pub(crate) const BUILTINS: &[BuiltinDoc] = &[
    // I/O & AoC
    BuiltinDoc { name: "read", completion_kind: 3, signature: "read<T...>() / read<T>(n: int)", params: &["n: int"], doc: "Fast buffered token read for scalars, tuples, or arrays.", insert_text: None },
    BuiltinDoc { name: "print", completion_kind: 3, signature: "print(args...)", params: &["args..."], doc: "Write space-separated scalar, vector, map, or set values without a trailing newline.", insert_text: Some("print()") },
    BuiltinDoc { name: "println", completion_kind: 3, signature: "println(args...)", params: &["args..."], doc: "Write space-separated scalar, vector, map, or set values and a newline. With no arguments, write a blank line.", insert_text: Some("println()") },
    BuiltinDoc { name: "debug", completion_kind: 3, signature: "debug(exprs...)", params: &["exprs..."], doc: "Print labeled values to stderr (stripped under --submission).", insert_text: Some("debug()") },
    BuiltinDoc { name: "has_next", completion_kind: 3, signature: "has_next() -> bool", params: &[], doc: "Return true if another non-whitespace token exists on stdin.", insert_text: Some("has_next()") },
    BuiltinDoc { name: "flush", completion_kind: 3, signature: "flush()", params: &[], doc: "Flush buffered stdout (for interactive problems).", insert_text: Some("flush()") },
    BuiltinDoc { name: "lines", completion_kind: 3, signature: "lines() -> [str]", params: &[], doc: "Read all remaining lines from stdin (stripping \\r/\\n).", insert_text: Some("lines()") },
    BuiltinDoc { name: "blocks", completion_kind: 3, signature: "blocks() -> [[str]]", params: &[], doc: "Read blank-line-separated blocks of lines from stdin.", insert_text: Some("blocks()") },
    BuiltinDoc { name: "scan", completion_kind: 3, signature: "scan(input: str, pattern: str) -> T | (T...)", params: &["input: str", "pattern: str"], doc: "Typed pattern extraction using {int}, {u64}, {i128}, {float}, {str} placeholders.", insert_text: Some("scan()") },
    BuiltinDoc { name: "parse_float", completion_kind: 3, signature: "parse_float(s: str) -> float", params: &["s: str"], doc: "Parse a floating-point number from text.", insert_text: Some("parse_float()") },
    BuiltinDoc { name: "sqrt", completion_kind: 3, signature: "sqrt(x: float) -> float", params: &["x: float"], doc: "Square root.", insert_text: Some("sqrt()") },
    BuiltinDoc { name: "floor", completion_kind: 3, signature: "floor(x: float) -> float", params: &["x: float"], doc: "Round toward negative infinity.", insert_text: Some("floor()") },
    BuiltinDoc { name: "ceil", completion_kind: 3, signature: "ceil(x: float) -> float", params: &["x: float"], doc: "Round toward positive infinity.", insert_text: Some("ceil()") },
    BuiltinDoc { name: "round", completion_kind: 3, signature: "round(x: float) -> float", params: &["x: float"], doc: "Round to the nearest integer, with ties away from zero.", insert_text: Some("round()") },
    BuiltinDoc { name: "parse_int", completion_kind: 3, signature: "parse_int(s: str) -> int", params: &["s: str"], doc: "Parse a signed 64-bit integer from a string (traps if invalid).", insert_text: Some("parse_int()") },
    // Math & bit ops
    BuiltinDoc { name: "min", completion_kind: 3, signature: "min(a: T, b: T) -> T", params: &["a: T", "b: T"], doc: "Minimum of two matching integer values.", insert_text: Some("min()") },
    BuiltinDoc { name: "max", completion_kind: 3, signature: "max(a: T, b: T) -> T", params: &["a: T", "b: T"], doc: "Maximum of two matching integer values.", insert_text: Some("max()") },
    BuiltinDoc { name: "abs", completion_kind: 3, signature: "abs(x: T) -> T", params: &["x: T"], doc: "Checked absolute value for signed integers.", insert_text: Some("abs()") },
    BuiltinDoc { name: "chmin", completion_kind: 3, signature: "chmin(target: T, cand: T) -> bool", params: &["target: T", "cand: T"], doc: "Set target = cand if cand < target; returns true if updated.", insert_text: Some("chmin()") },
    BuiltinDoc { name: "chmax", completion_kind: 3, signature: "chmax(target: T, cand: T) -> bool", params: &["target: T", "cand: T"], doc: "Set target = cand if cand > target; returns true if updated.", insert_text: Some("chmax()") },
    BuiltinDoc { name: "gcd", completion_kind: 3, signature: "gcd(a: int, b: int) -> int", params: &["a: int", "b: int"], doc: "Non-negative greatest common divisor.", insert_text: Some("gcd()") },
    BuiltinDoc { name: "lcm", completion_kind: 3, signature: "lcm(a: int, b: int) -> int", params: &["a: int", "b: int"], doc: "Non-negative least common multiple (overflow-checked).", insert_text: Some("lcm()") },
    BuiltinDoc { name: "pow", completion_kind: 3, signature: "pow(a: int, e: int) -> int", params: &["a: int", "e: int"], doc: "Checked integer exponentiation by squaring (e >= 0).", insert_text: Some("pow()") },
    BuiltinDoc { name: "pow_mod", completion_kind: 3, signature: "pow_mod(a: int, e: int, m: int) -> int", params: &["a: int", "e: int", "m: int"], doc: "Modular exponentiation using 128-bit products.", insert_text: Some("pow_mod()") },
    BuiltinDoc { name: "floor_div", completion_kind: 3, signature: "floor_div(a: int, b: int) -> int", params: &["a: int", "b: int"], doc: "Signed division rounded toward -infinity.", insert_text: Some("floor_div()") },
    BuiltinDoc { name: "ceil_div", completion_kind: 3, signature: "ceil_div(a: int, b: int) -> int", params: &["a: int", "b: int"], doc: "Signed division rounded toward +infinity.", insert_text: Some("ceil_div()") },
    BuiltinDoc { name: "isqrt", completion_kind: 3, signature: "isqrt(n: int) -> int", params: &["n: int"], doc: "Exact floor integer square root (n >= 0).", insert_text: Some("isqrt()") },
    BuiltinDoc { name: "popcount", completion_kind: 3, signature: "popcount(x: int | u64) -> int", params: &["x: int | u64"], doc: "Count 1-bits in 64-bit integer.", insert_text: Some("popcount()") },
    BuiltinDoc { name: "clz", completion_kind: 3, signature: "clz(x: int | u64) -> int", params: &["x: int | u64"], doc: "Count leading zero bits (64 for 0).", insert_text: Some("clz()") },
    BuiltinDoc { name: "ctz", completion_kind: 3, signature: "ctz(x: int | u64) -> int", params: &["x: int | u64"], doc: "Count trailing zero bits (64 for 0).", insert_text: Some("ctz()") },
    // Algorithms & strings
    BuiltinDoc { name: "sort", completion_kind: 3, signature: "sort(a: [T])", params: &["a: [T]"], doc: "Sort array in ascending order in place.", insert_text: Some("sort()") },
    BuiltinDoc { name: "reverse", completion_kind: 3, signature: "reverse(a: [T])", params: &["a: [T]"], doc: "Reverse array in place.", insert_text: Some("reverse()") },
    BuiltinDoc { name: "lower_bound", completion_kind: 3, signature: "lower_bound(a: [T], x: T) -> int", params: &["a: [T]", "x: T"], doc: "First index with a[i] >= x (or a.len()).", insert_text: Some("lower_bound()") },
    BuiltinDoc { name: "upper_bound", completion_kind: 3, signature: "upper_bound(a: [T], x: T) -> int", params: &["a: [T]", "x: T"], doc: "First index with a[i] > x (or a.len()).", insert_text: Some("upper_bound()") },
    BuiltinDoc { name: "first_true", completion_kind: 3, signature: "first_true(l: int, r: int, pred: fn(int)->bool) -> int", params: &["l: int", "r: int", "pred"], doc: "Binary search for the first i in [l, r) where pred(i) is true (or r).", insert_text: Some("first_true()") },
    BuiltinDoc { name: "last_true", completion_kind: 3, signature: "last_true(l: int, r: int, pred: fn(int)->bool) -> int", params: &["l: int", "r: int", "pred"], doc: "Binary search for the last i in [l, r) where pred(i) is true (or l - 1).", insert_text: Some("last_true()") },
    BuiltinDoc { name: "kmp", completion_kind: 3, signature: "kmp(text: str, pattern: str) -> [int]", params: &["text: str", "pattern: str"], doc: "All starting byte indices of pattern in text (including overlaps).", insert_text: Some("kmp()") },
    BuiltinDoc { name: "prefix_function", completion_kind: 3, signature: "prefix_function(s: str) -> [int]", params: &["s: str"], doc: "KMP prefix function pi[i] for each position.", insert_text: Some("prefix_function()") },
    BuiltinDoc { name: "z_function", completion_kind: 3, signature: "z_function(s: str) -> [int]", params: &["s: str"], doc: "Z-algorithm longest common prefix lengths.", insert_text: Some("z_function()") },
    BuiltinDoc { name: "chars", completion_kind: 3, signature: "chars(s: str) -> [char]", params: &["s: str"], doc: "Decode UTF-8 into an array of Unicode scalar character values.", insert_text: Some("chars()") },
    BuiltinDoc { name: "regex_match", completion_kind: 3, signature: "regex_match(text: str, pattern: str) -> bool", params: &["text: str", "pattern: str"], doc: "Full ECMAScript regex match.", insert_text: Some("regex_match()") },
    BuiltinDoc { name: "regex_find_all", completion_kind: 3, signature: "regex_find_all(text: str, pattern: str) -> [str]", params: &["text: str", "pattern: str"], doc: "All non-overlapping regex matches.", insert_text: Some("regex_find_all()") },
    // Stress helpers
    BuiltinDoc { name: "random", completion_kind: 3, signature: "random(lo..hi) -> int", params: &["range"], doc: "Draw a deterministic shrinkable random int inside a stress block.", insert_text: Some("random()") },
    BuiltinDoc { name: "random_array", completion_kind: 3, signature: "random_array(len: int, lo..hi) -> [int]", params: &["len: int", "range"], doc: "Draw a deterministic shrinkable random array inside a stress block.", insert_text: Some("random_array()") },
    // Primitive & built-in types
    BuiltinDoc { name: "int", completion_kind: 7, signature: "type int (int64_t)", params: &[], doc: "Signed 64-bit integer with checked arithmetic by default.", insert_text: None },
    BuiltinDoc { name: "u64", completion_kind: 7, signature: "type u64 (uint64_t)", params: &[], doc: "Unsigned 64-bit integer with wrapping arithmetic and bit ops.", insert_text: None },
    BuiltinDoc { name: "float", completion_kind: 7, signature: "type float (double)", params: &[], doc: "64-bit floating-point number. Use f-strings to control precision.", insert_text: None },
    BuiltinDoc { name: "i128", completion_kind: 7, signature: "type i128 (__int128)", params: &[], doc: "Signed 128-bit integer for overflow-safe intermediate products.", insert_text: None },
    BuiltinDoc { name: "bool", completion_kind: 7, signature: "type bool", params: &[], doc: "Boolean type (`true` or `false`).", insert_text: None },
    BuiltinDoc { name: "char", completion_kind: 7, signature: "type char", params: &[], doc: "Unicode scalar value. Literals use single quotes; `.chars()` splits a string into a char array.", insert_text: None },
    BuiltinDoc { name: "str", completion_kind: 7, signature: "type str", params: &[], doc: "Byte-indexable UTF-8 string (use `.chars()` to iterate or split by character).", insert_text: None },
    BuiltinDoc { name: "void", completion_kind: 7, signature: "type void", params: &[], doc: "Unit/void return type.", insert_text: None },
    BuiltinDoc { name: "Arena", completion_kind: 7, signature: "type Arena", params: &[], doc: "Chunked-slab bump allocator with stable pointers and O(1) reset().", insert_text: None },
    BuiltinDoc { name: "Allocator", completion_kind: 7, signature: "type Allocator", params: &[], doc: "First-class allocator handle (`Heap` or `arena.allocator()`).", insert_text: None },
    BuiltinDoc { name: "Heap", completion_kind: 21, signature: "val Heap: Allocator", params: &[], doc: "Built-in heap allocator handle.", insert_text: None },
    BuiltinDoc { name: "Vec", completion_kind: 7, signature: "Vec.new<T>() / Vec.new<T>(fill: T, n: int) / [T]", params: &["fill: T", "n: int"], doc: "Dynamic growable contiguous array (also written `[T]`).", insert_text: None },
    BuiltinDoc { name: "HashMap", completion_kind: 7, signature: "HashMap.new<K, V>()", params: &[], doc: "Open-addressed anti-hack randomized hash map.", insert_text: None },
    BuiltinDoc { name: "HashSet", completion_kind: 7, signature: "HashSet.new<K>()", params: &[], doc: "Open-addressed anti-hack randomized hash set.", insert_text: None },
    BuiltinDoc { name: "OrderedMap", completion_kind: 7, signature: "OrderedMap.new<K, V>()", params: &[], doc: "Balanced tree ordered map.", insert_text: None },
    BuiltinDoc { name: "OrderedSet", completion_kind: 7, signature: "OrderedSet.new<K>()", params: &[], doc: "Balanced tree ordered set.", insert_text: None },
    BuiltinDoc { name: "MinHeap", completion_kind: 7, signature: "MinHeap.new<T>()", params: &[], doc: "Binary min-heap.", insert_text: None },
    BuiltinDoc { name: "MaxHeap", completion_kind: 7, signature: "MaxHeap.new<T>()", params: &[], doc: "Binary max-heap.", insert_text: None },
    BuiltinDoc { name: "Deque", completion_kind: 7, signature: "Deque.new<T>()", params: &[], doc: "Double-ended queue.", insert_text: None },
    BuiltinDoc { name: "Pos", completion_kind: 7, signature: "Pos.new(r: int, c: int)", params: &["r: int", "c: int"], doc: "2D coordinate with fields `.r` and `.c`.", insert_text: None },
    BuiltinDoc { name: "DSU", completion_kind: 7, signature: "DSU.new(n: int)", params: &["n: int"], doc: "Disjoint-set union with path compression and union by size.", insert_text: None },
    BuiltinDoc { name: "Fenwick", completion_kind: 7, signature: "Fenwick.new(n: int)", params: &["n: int"], doc: "Binary Indexed Tree supporting point add and half-open [l, r) range sum.", insert_text: None },
    BuiltinDoc { name: "SegTree", completion_kind: 7, signature: "SegTree.new(n: int | a: [int])", params: &["n: int | a: [int]"], doc: "Iterative segment tree with point set and half-open [l, r) sum.", insert_text: None },
    BuiltinDoc { name: "BitSet", completion_kind: 7, signature: "BitSet.new(n: int)", params: &["n: int"], doc: "Word-packed bitset.", insert_text: None },
    BuiltinDoc { name: "Pool", completion_kind: 7, signature: "Pool.new<T>()", params: &[], doc: "Reusable slab pool allocator with ownership checks.", insert_text: None },
    BuiltinDoc { name: "ModInt", completion_kind: 7, signature: "ModInt.new(val: int, mod: int)", params: &["val: int", "mod: int"], doc: "Runtime-modulus integer using Barrett reduction and checked division.", insert_text: None },
    BuiltinDoc { name: "mod", completion_kind: 7, signature: "mod.new<M>(val: int)", params: &["val: int"], doc: "Compile-time-modulus integer (e.g. `mod.new<998244353>(x)`).", insert_text: None },
    BuiltinDoc { name: "bigint", completion_kind: 7, signature: "bigint.new(val: int | str)", params: &["val: int | str"], doc: "Arbitrary-precision signed integer.", insert_text: None },
    // Attributes & Keywords
    BuiltinDoc { name: "@unchecked", completion_kind: 14, signature: "@unchecked { ... } | @unchecked fn", params: &[], doc: "Elide checked arithmetic, bounds, and unwrap traps for hot loops.", insert_text: None },
    BuiltinDoc { name: "@deep", completion_kind: 14, signature: "@deep fn ...", params: &[], doc: "Transform self-recursion into an explicit heap frame stack.", insert_text: None },
    BuiltinDoc { name: "@memo", completion_kind: 14, signature: "@memo | @memo(d1, d2, ...)", params: &[], doc: "Memoize function calls with effective-immutability checking.", insert_text: None },
    BuiltinDoc { name: "fn", completion_kind: 14, signature: "fn name(params) -> Ret { ... }", params: &[], doc: "Declare a function, method, or capturing nested function.", insert_text: None },
    BuiltinDoc { name: "struct", completion_kind: 14, signature: "struct Name<T> { field: Type }", params: &[], doc: "Declare a stack/value struct type.", insert_text: None },
    BuiltinDoc { name: "val", completion_kind: 14, signature: "val name = expr", params: &[], doc: "Declare an immutable binding.", insert_text: None },
    BuiltinDoc { name: "stress", completion_kind: 14, signature: "stress N { ... }", params: &[], doc: "Differential testing loop with deterministic seeding and shrinking.", insert_text: None },
    BuiltinDoc { name: "assert", completion_kind: 14, signature: "assert cond", params: &[], doc: "Check invariant; inside `stress`, triggers counterexample shrinking on failure.", insert_text: None },
    BuiltinDoc { name: "if", completion_kind: 14, signature: "if cond { ... } else { ... }", params: &[], doc: "Conditional branch (supports flow-sensitive null narrowing).", insert_text: None },
    BuiltinDoc { name: "else", completion_kind: 14, signature: "else { ... }", params: &[], doc: "Alternate branch.", insert_text: None },
    BuiltinDoc { name: "for", completion_kind: 14, signature: "for x in 0..n { ... }", params: &[], doc: "Range (`0..n`, `1..=n`) or collection iteration loop.", insert_text: None },
    BuiltinDoc { name: "in", completion_kind: 14, signature: "for x in iter { ... }", params: &[], doc: "Iterate over a range or collection in a `for` loop.", insert_text: None },
    BuiltinDoc { name: "as", completion_kind: 14, signature: "expr as Type", params: &[], doc: "Explicit integer type conversion (`int`, `u64`, `i128`).", insert_text: None },
    BuiltinDoc { name: "while", completion_kind: 14, signature: "while cond { ... }", params: &[], doc: "Conditional loop (supports flow-sensitive null narrowing).", insert_text: None },
    BuiltinDoc { name: "return", completion_kind: 14, signature: "return [expr]", params: &[], doc: "Return from the enclosing function.", insert_text: None },
    BuiltinDoc { name: "break", completion_kind: 14, signature: "break", params: &[], doc: "Exit the innermost loop.", insert_text: None },
    BuiltinDoc { name: "continue", completion_kind: 14, signature: "continue", params: &[], doc: "Jump to the next iteration of the innermost loop.", insert_text: None },
    BuiltinDoc { name: "null", completion_kind: 14, signature: "null", params: &[], doc: "Null literal for optional types `T?` / `*T?`.", insert_text: None },
    BuiltinDoc { name: "true", completion_kind: 14, signature: "true: bool", params: &[], doc: "Boolean true literal.", insert_text: None },
    BuiltinDoc { name: "false", completion_kind: 14, signature: "false: bool", params: &[], doc: "Boolean false literal.", insert_text: None },
];
