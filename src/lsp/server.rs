//! JSON-RPC 2.0 stdio transport and LSP 3.17 request/notification dispatcher.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, BufWriter, Write};

use crate::lsp::analysis::{
    DocumentState, Position, Range, SEMANTIC_TOKEN_MODIFIERS, SEMANTIC_TOKEN_TYPES, SymbolDef,
};
use crate::lsp::builtins_stub;
use crate::lsp::format::{self, FormatOptions};
use crate::lsp::json::{self, Json};

pub struct LspServer {
    docs: HashMap<String, DocumentState>,
    shutdown_requested: bool,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new()
    }
}

impl LspServer {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            shutdown_requested: false,
        }
    }

    pub fn run_stdio(&mut self) -> io::Result<i32> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        self.run_io(BufReader::new(stdin.lock()), BufWriter::new(stdout.lock()))
    }

    pub fn run_io<R: BufRead, W: Write>(&mut self, mut reader: R, mut writer: W) -> io::Result<i32> {
        while let Some(body) = read_message(&mut reader)? {
            let msg = match json::parse(&body) {
                Ok(v) => v,
                Err(err) => {
                    let resp = Json::obj([
                        ("jsonrpc", "2.0".into()),
                        ("id", Json::Null),
                        (
                            "error",
                            Json::obj([("code", (-32700i64).into()), ("message", err.into())]),
                        ),
                    ]);
                    write_message(&mut writer, &resp)?;
                    continue;
                }
            };

            let method = msg
                .get("method")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let id = msg.get("id").cloned();
            let params = msg.get("params").cloned().unwrap_or(Json::Null);

            if method == "exit" {
                return Ok(if self.shutdown_requested { 0 } else { 1 });
            }

            let outgoing = self.handle_message(&method, id, &params);
            for out in outgoing {
                write_message(&mut writer, &out)?;
            }
        }
        Ok(0)
    }

    pub fn handle_message(&mut self, method: &str, id: Option<Json>, params: &Json) -> Vec<Json> {
        match method {
            "initialize" => {
                let caps = Json::obj([
                    (
                        "textDocumentSync",
                        Json::obj([
                            ("openClose", true.into()),
                            ("change", 2i64.into()), // Incremental
                            ("save", Json::obj([("includeText", false.into())])),
                        ]),
                    ),
                    ("hoverProvider", true.into()),
                    ("definitionProvider", true.into()),
                    ("referencesProvider", true.into()),
                    ("documentSymbolProvider", true.into()),
                    ("documentFormattingProvider", true.into()),
                    ("renameProvider", true.into()),
                    (
                        "completionProvider",
                        Json::obj([(
                            "triggerCharacters",
                            Json::Array(vec![".".into(), "@".into()]),
                        )]),
                    ),
                    (
                        "signatureHelpProvider",
                        Json::obj([(
                            "triggerCharacters",
                            Json::Array(vec!["(".into(), ",".into()]),
                        )]),
                    ),
                    (
                        "semanticTokensProvider",
                        Json::obj([
                            (
                                "legend",
                                Json::obj([
                                    (
                                        "tokenTypes",
                                        Json::Array(
                                            SEMANTIC_TOKEN_TYPES
                                                .iter()
                                                .map(|&s| Json::from(s))
                                                .collect(),
                                        ),
                                    ),
                                    (
                                        "tokenModifiers",
                                        Json::Array(
                                            SEMANTIC_TOKEN_MODIFIERS
                                                .iter()
                                                .map(|&s| Json::from(s))
                                                .collect(),
                                        ),
                                    ),
                                ]),
                            ),
                            ("full", true.into()),
                        ]),
                    ),
                ]);
                let result = Json::obj([
                    ("capabilities", caps),
                    (
                        "serverInfo",
                        Json::obj([
                            ("name", "sprint-lsp".into()),
                            ("version", env!("CARGO_PKG_VERSION").into()),
                        ]),
                    ),
                ]);
                vec![ok_response(id, result)]
            }
            "initialized" | "$/setTrace" | "$/cancelRequest" => Vec::new(),
            "shutdown" => {
                self.shutdown_requested = true;
                vec![ok_response(id, Json::Null)]
            }
            "textDocument/didOpen" => {
                let Some(td) = params.get("textDocument") else {
                    return Vec::new();
                };
                let Some(uri) = td.get("uri").and_then(Json::as_str) else {
                    return Vec::new();
                };
                let text = td
                    .get("text")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string();
                let version = td.get("version").and_then(Json::as_i64).unwrap_or(0);
                let is_stub = builtins_stub::is_builtins_uri(uri);
                let doc = DocumentState::new_with_stub(text, version, is_stub);
                let diag_notif = diagnostics_notification(uri, &doc);
                self.docs.insert(uri.to_string(), doc);
                vec![diag_notif]
            }
            "textDocument/didChange" => {
                let Some(td) = params.get("textDocument") else {
                    return Vec::new();
                };
                let Some(uri) = td.get("uri").and_then(Json::as_str) else {
                    return Vec::new();
                };
                let version = td.get("version").and_then(Json::as_i64).unwrap_or(0);
                let Some(changes) = params.get("contentChanges").and_then(Json::as_array) else {
                    return Vec::new();
                };
                if let Some(doc) = self.docs.get_mut(uri) {
                    for ch in changes {
                        let text = ch.get("text").and_then(Json::as_str).unwrap_or("");
                        if let Some(range) = ch.get("range").and_then(parse_range) {
                            doc.apply_incremental(range, text, version);
                        } else {
                            doc.update_full(text.to_string(), version);
                        }
                    }
                    vec![diagnostics_notification(uri, doc)]
                } else {
                    Vec::new()
                }
            }
            "textDocument/didSave" => {
                if let Some(uri) = params
                    .get("textDocument")
                    .and_then(|t| t.get("uri"))
                    .and_then(Json::as_str)
                    && let Some(doc) = self.docs.get(uri)
                {
                    return vec![diagnostics_notification(uri, doc)];
                }
                Vec::new()
            }
            "textDocument/didClose" => {
                if let Some(uri) = params
                    .get("textDocument")
                    .and_then(|t| t.get("uri"))
                    .and_then(Json::as_str)
                {
                    self.docs.remove(uri);
                    return vec![Json::obj([
                        ("jsonrpc", "2.0".into()),
                        ("method", "textDocument/publishDiagnostics".into()),
                        (
                            "params",
                            Json::obj([
                                ("uri", uri.into()),
                                ("diagnostics", Json::Array(Vec::new())),
                            ]),
                        ),
                    ])];
                }
                Vec::new()
            }
            "textDocument/hover" => {
                let res = self
                    .doc_and_pos(params)
                    .and_then(|(_, doc, pos)| doc.hover(pos))
                    .map(|(md, range)| {
                        let mut pairs = vec![(
                            "contents",
                            Json::obj([("kind", "markdown".into()), ("value", md.into())]),
                        )];
                        if let Some(r) = range {
                            pairs.push(("range", range_to_json(r)));
                        }
                        Json::obj(pairs)
                    })
                    .unwrap_or(Json::Null);
                vec![ok_response(id, res)]
            }
            "textDocument/definition" => {
                let res = self
                    .doc_and_pos(params)
                    .and_then(|(uri, doc, pos)| {
                        doc.definition(pos, uri).map(|(target_uri, range)| {
                            Json::obj([
                                ("uri", target_uri.into()),
                                ("range", range_to_json(range)),
                            ])
                        })
                    })
                    .unwrap_or(Json::Null);
                vec![ok_response(id, res)]
            }
            "textDocument/references" => {
                let include_decl = params
                    .get("context")
                    .and_then(|c| c.get("includeDeclaration"))
                    .and_then(|v| match v {
                        Json::Bool(b) => Some(*b),
                        _ => None,
                    })
                    .unwrap_or(true);
                let locs = self
                    .doc_and_pos(params)
                    .map(|(uri, doc, pos)| {
                        doc.references(pos, include_decl)
                            .into_iter()
                            .map(|range| {
                                Json::obj([("uri", uri.into()), ("range", range_to_json(range))])
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                vec![ok_response(id, Json::Array(locs))]
            }
            "textDocument/rename" => {
                let new_name = params
                    .get("newName")
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let Some((uri, doc, pos)) = self.doc_and_pos(params) else {
                    return vec![ok_response(id, Json::Null)];
                };
                match doc.rename(pos, new_name) {
                    Ok(ranges) => {
                        let edits: Vec<Json> = ranges
                            .into_iter()
                            .map(|r| {
                                Json::obj([
                                    ("range", range_to_json(r)),
                                    ("newText", new_name.into()),
                                ])
                            })
                            .collect();
                        let mut changes = std::collections::BTreeMap::new();
                        changes.insert(uri.to_string(), Json::Array(edits));
                        let edit = Json::obj([("changes", Json::Object(changes))]);
                        vec![ok_response(id, edit)]
                    }
                    Err(msg) => vec![err_response(id, -32602, msg)],
                }
            }
            "textDocument/completion" => {
                let items = self
                    .doc_and_pos(params)
                    .map(|(_, doc, pos)| {
                        doc.complete(pos)
                            .into_iter()
                            .map(|item| {
                                let mut pairs = vec![
                                    ("label", item.label.into()),
                                    ("kind", item.kind.into()),
                                    ("detail", item.detail.into()),
                                ];
                                if let Some(doc_s) = item.documentation {
                                    pairs.push((
                                        "documentation",
                                        Json::obj([
                                            ("kind", "markdown".into()),
                                            ("value", doc_s.into()),
                                        ]),
                                    ));
                                }
                                if let Some(ins) = item.insert_text {
                                    pairs.push(("insertText", ins.into()));
                                }
                                Json::obj(pairs)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                vec![ok_response(id, Json::Array(items))]
            }
            "textDocument/signatureHelp" => {
                let res = self
                    .doc_and_pos(params)
                    .and_then(|(_, doc, pos)| doc.signature_help(pos))
                    .map(|sig| {
                        let params_json: Vec<Json> = sig
                            .params
                            .into_iter()
                            .map(|p| Json::obj([("label", p.into())]))
                            .collect();
                        let mut sig_pairs = vec![
                            ("label", sig.label.into()),
                            ("parameters", Json::Array(params_json)),
                        ];
                        if let Some(doc_s) = sig.documentation {
                            sig_pairs.push((
                                "documentation",
                                Json::obj([("kind", "markdown".into()), ("value", doc_s.into())]),
                            ));
                        }
                        Json::obj([
                            ("signatures", Json::Array(vec![Json::obj(sig_pairs)])),
                            ("activeSignature", 0i64.into()),
                            ("activeParameter", sig.active_param.into()),
                        ])
                    })
                    .unwrap_or(Json::Null);
                vec![ok_response(id, res)]
            }
            "textDocument/documentSymbol" => {
                let syms = params
                    .get("textDocument")
                    .and_then(|t| t.get("uri"))
                    .and_then(Json::as_str)
                    .and_then(|uri| self.docs.get(uri))
                    .map(|doc| {
                        doc.document_symbols()
                            .into_iter()
                            .map(|(def, children)| doc_symbol_to_json(doc, &def, &children))
                            .collect()
                    })
                    .unwrap_or_default();
                vec![ok_response(id, Json::Array(syms))]
            }
            "textDocument/formatting" => {
                let edits = params
                    .get("textDocument")
                    .and_then(|t| t.get("uri"))
                    .and_then(Json::as_str)
                    .and_then(|uri| self.docs.get(uri))
                    .and_then(|doc| {
                        let mut opts = FormatOptions::default();
                        if let Some(o) = params.get("options") {
                            if let Some(ts) = o.get("tabSize").and_then(Json::as_i64)
                                && ts > 0
                            {
                                opts.tab_size = ts as usize;
                            }
                            if let Some(Json::Bool(ins)) = o.get("insertSpaces") {
                                opts.insert_spaces = *ins;
                            }
                        }
                        let formatted = format::format_document(&doc.text, opts)?;
                        if formatted == doc.text {
                            return Some(Vec::new());
                        }
                        let end = doc.lines.offset_to_pos(&doc.text, doc.text.len());
                        let full = Range {
                            start: Position {
                                line: 0,
                                character: 0,
                            },
                            end,
                        };
                        Some(vec![Json::obj([
                            ("range", range_to_json(full)),
                            ("newText", formatted.into()),
                        ])])
                    })
                    .unwrap_or_default();
                vec![ok_response(id, Json::Array(edits))]
            }
            "textDocument/semanticTokens/full" => {
                let data = params
                    .get("textDocument")
                    .and_then(|t| t.get("uri"))
                    .and_then(Json::as_str)
                    .and_then(|uri| self.docs.get(uri))
                    .map(|doc| {
                        doc.semantic_tokens()
                            .into_iter()
                            .map(Json::from)
                            .collect()
                    })
                    .unwrap_or_default();
                vec![ok_response(id, Json::obj([("data", Json::Array(data))]))]
            }
            _ => {
                // Only send MethodNotFound for requests (messages that include an `id`).
                if id.is_some() {
                    vec![err_response(
                        id,
                        -32601,
                        format!("method not found: {method}"),
                    )]
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn doc_and_pos<'a>(&'a self, params: &'a Json) -> Option<(&'a str, &'a DocumentState, Position)> {
        let uri = params.get("textDocument")?.get("uri")?.as_str()?;
        let pos = parse_position(params.get("position")?)?;
        let doc = self.docs.get(uri)?;
        Some((uri, doc, pos))
    }
}

fn ok_response(id: Option<Json>, result: Json) -> Json {
    Json::obj([
        ("jsonrpc", "2.0".into()),
        ("id", id.unwrap_or(Json::Null)),
        ("result", result),
    ])
}

fn err_response(id: Option<Json>, code: i64, message: String) -> Json {
    Json::obj([
        ("jsonrpc", "2.0".into()),
        ("id", id.unwrap_or(Json::Null)),
        (
            "error",
            Json::obj([("code", code.into()), ("message", message.into())]),
        ),
    ])
}

fn diagnostics_notification(uri: &str, doc: &DocumentState) -> Json {
    let items: Vec<Json> = doc
        .diagnostics
        .iter()
        .map(|d| {
            Json::obj([
                ("range", range_to_json(d.range)),
                ("severity", 1i64.into()), // Error
                ("source", "sprint".into()),
                ("message", d.message.clone().into()),
            ])
        })
        .collect();
    Json::obj([
        ("jsonrpc", "2.0".into()),
        ("method", "textDocument/publishDiagnostics".into()),
        (
            "params",
            Json::obj([
                ("uri", uri.into()),
                ("version", doc.version.into()),
                ("diagnostics", Json::Array(items)),
            ]),
        ),
    ])
}

fn doc_symbol_to_json(doc: &DocumentState, def: &SymbolDef, children: &[SymbolDef]) -> Json {
    let range = doc.lines.span_to_range(&doc.text, def.full_span);
    let sel = doc.lines.span_to_range(&doc.text, def.name_span);
    let mut pairs = vec![
        ("name", def.name.clone().into()),
        ("detail", def.detail.clone().into()),
        ("kind", def.kind.lsp_symbol_kind().into()),
        ("range", range_to_json(range)),
        ("selectionRange", range_to_json(sel)),
    ];
    if !children.is_empty() {
        let kids: Vec<Json> = children
            .iter()
            .map(|c| doc_symbol_to_json(doc, c, &[]))
            .collect();
        pairs.push(("children", Json::Array(kids)));
    }
    Json::obj(pairs)
}

fn pos_to_json(p: Position) -> Json {
    Json::obj([("line", p.line.into()), ("character", p.character.into())])
}

fn range_to_json(r: Range) -> Json {
    Json::obj([("start", pos_to_json(r.start)), ("end", pos_to_json(r.end))])
}

fn parse_position(v: &Json) -> Option<Position> {
    Some(Position {
        line: v.get("line")?.as_i64()? as u32,
        character: v.get("character")?.as_i64()? as u32,
    })
}

fn parse_range(v: &Json) -> Option<Range> {
    Some(Range {
        start: parse_position(v.get("start")?)?,
        end: parse_position(v.get("end")?)?,
    })
}

pub fn read_message<R: BufRead>(reader: &mut R) -> io::Result<Option<String>> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((key, val)) = trimmed.split_once(':')
            && key.trim().eq_ignore_ascii_case("Content-Length")
        {
            content_length = val.trim().parse::<usize>().ok();
        }
    }
    let Some(len) = content_length else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing Content-Length header",
        ));
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write_message<W: Write>(writer: &mut W, msg: &Json) -> io::Result<()> {
    let body = msg.serialize();
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}
