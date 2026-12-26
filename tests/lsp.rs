use std::io::{BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use sprint::lsp::json::{self, Json};
use sprint::lsp::server::{read_message, write_message};

struct LspClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl LspClient {
    fn spawn() -> Self {
        let bin = env!("CARGO_BIN_EXE_sprint-lsp");
        let mut child = Command::new(bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn sprint-lsp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    fn send_request(&mut self, method: &str, params: Json) -> Json {
        let id = self.next_id;
        self.next_id += 1;
        let msg = Json::obj([
            ("jsonrpc", "2.0".into()),
            ("id", id.into()),
            ("method", method.into()),
            ("params", params),
        ]);
        write_message(&mut self.stdin, &msg).unwrap();
        self.stdin.flush().unwrap();
        loop {
            let raw = read_message(&mut self.stdout)
                .unwrap()
                .expect("unexpected EOF from sprint-lsp");
            let v = json::parse(&raw).unwrap();
            if v.get("id").and_then(Json::as_i64) == Some(id) {
                return v;
            }
        }
    }

    fn send_notification(&mut self, method: &str, params: Json) {
        let msg = Json::obj([
            ("jsonrpc", "2.0".into()),
            ("method", method.into()),
            ("params", params),
        ]);
        write_message(&mut self.stdin, &msg).unwrap();
        self.stdin.flush().unwrap();
    }

    fn read_notification(&mut self) -> Json {
        let raw = read_message(&mut self.stdout)
            .unwrap()
            .expect("expected notification from sprint-lsp");
        json::parse(&raw).unwrap()
    }

    fn initialize(&mut self) -> Json {
        let resp = self.send_request(
            "initialize",
            Json::obj([("capabilities", Json::obj([]))]),
        );
        self.send_notification("initialized", Json::obj([]));
        resp
    }

    fn open(&mut self, uri: &str, text: &str) -> Json {
        self.send_notification(
            "textDocument/didOpen",
            Json::obj([(
                "textDocument",
                Json::obj([
                    ("uri", uri.into()),
                    ("languageId", "sprint".into()),
                    ("version", 1i64.into()),
                    ("text", text.into()),
                ]),
            )]),
        );
        self.read_notification()
    }

    fn change_full(&mut self, uri: &str, version: i64, text: &str) -> Json {
        self.send_notification(
            "textDocument/didChange",
            Json::obj([
                (
                    "textDocument",
                    Json::obj([("uri", uri.into()), ("version", version.into())]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![Json::obj([("text", text.into())])]),
                ),
            ]),
        );
        self.read_notification()
    }

    fn shutdown(mut self) {
        let resp = self.send_request("shutdown", Json::Null);
        assert!(resp.get("error").is_none());
        self.send_notification("exit", Json::Null);
        let status = self.child.wait().unwrap();
        assert!(status.success(), "sprint-lsp exited with {status}");
    }
}

fn pos(line: u32, ch: u32) -> Json {
    Json::obj([("line", line.into()), ("character", ch.into())])
}

#[test]
fn lsp_diagnostics_hover_definition_references_and_rename() {
    let mut client = LspClient::spawn();
    let init = client.initialize();
    let caps = init.get("result").unwrap().get("capabilities").unwrap();
    assert_eq!(caps.get("hoverProvider"), Some(&Json::Bool(true)));
    assert_eq!(caps.get("definitionProvider"), Some(&Json::Bool(true)));
    assert_eq!(caps.get("renameProvider"), Some(&Json::Bool(true)));

    let uri = "file:///test/demo.sp";
    let src = "\
/// Compute sum of array
fn sum_arr(a: [int]) -> int {
    ans = 0;
    for x in a {
        ans += x;
    }
    return ans;
}
// Normal comment should NOT be treated as a docstring
fn helper(x: int) -> int {
    return x + 1;
}
nums = [1, 2, 3];
total = sum_arr(nums);
print(total, helper(total));
";
    let diag = client.open(uri, src);
    assert_eq!(
        diag.get("method").and_then(Json::as_str),
        Some("textDocument/publishDiagnostics")
    );
    assert!(
        diag.get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Hover on `total` (line 13, col 1): should show inferred type `total: int`.
    let hover = client.send_request(
        "textDocument/hover",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 1)),
        ]),
    );
    let hover_md = hover
        .get("result")
        .unwrap()
        .get("contents")
        .unwrap()
        .get("value")
        .and_then(Json::as_str)
        .unwrap();
    assert!(hover_md.contains("total: int"), "hover was: {hover_md}");

    // Hover on `sum_arr` call (line 13, col 10): should include signature and `///` docstring!
    let hover_fn = client.send_request(
        "textDocument/hover",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 10)),
        ]),
    );
    let fn_md = hover_fn
        .get("result")
        .unwrap()
        .get("contents")
        .unwrap()
        .get("value")
        .and_then(Json::as_str)
        .unwrap();
    assert!(
        fn_md.contains("fn sum_arr(a: [int]) -> int") && fn_md.contains("Compute sum of array"),
        "fn hover was: {fn_md}"
    );

    // Hover on `helper` call (line 14, col 15): normal `//` comment must NOT appear in hover!
    let hover_helper = client.send_request(
        "textDocument/hover",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(14, 15)),
        ]),
    );
    let helper_md = hover_helper
        .get("result")
        .unwrap()
        .get("contents")
        .unwrap()
        .get("value")
        .and_then(Json::as_str)
        .unwrap();
    assert!(
        helper_md.contains("fn helper(x: int) -> int")
            && !helper_md.contains("Normal comment"),
        "helper hover should not include // comment: {helper_md}"
    );

    // Go-to-definition from `sum_arr(nums)` (line 13, col 10) -> line 1 (`fn sum_arr`).
    let def = client.send_request(
        "textDocument/definition",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 10)),
        ]),
    );
    let def_line = def
        .get("result")
        .unwrap()
        .get("range")
        .unwrap()
        .get("start")
        .unwrap()
        .get("line")
        .and_then(Json::as_i64);
    assert_eq!(def_line, Some(1));

    // Find references for `ans` (declared line 2, used lines 4 and 6 -> 3 locations).
    let refs = client.send_request(
        "textDocument/references",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(4, 9)),
            ("context", Json::obj([("includeDeclaration", true.into())])),
        ]),
    );
    assert_eq!(refs.get("result").unwrap().as_array().unwrap().len(), 3);

    // Rename `ans` -> `acc` returns 3 edits.
    let ren = client.send_request(
        "textDocument/rename",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(4, 9)),
            ("newName", "acc".into()),
        ]),
    );
    let edits = ren
        .get("result")
        .unwrap()
        .get("changes")
        .unwrap()
        .get(uri)
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(edits.len(), 3);

    // Introduce an error (missing parens on `.len`): diagnostics should report it!
    let bad = client.change_full(uri, 2, "a = [1, 2];\nprint(a.len);\n");
    let diags = bad
        .get("params")
        .unwrap()
        .get("diagnostics")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(diags.len(), 1);
    assert!(
        diags[0]
            .get("message")
            .and_then(Json::as_str)
            .unwrap()
            .contains("parentheses")
    );

    // Fix it -> diagnostics clear.
    let fixed = client.change_full(uri, 3, "a = [1, 2];\nprint(a.len());\n");
    assert!(
        fixed
            .get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );

    client.shutdown();
}

#[test]
fn lsp_dot_completion_signature_help_symbols_and_semantic_tokens() {
    let mut client = LspClient::spawn();
    client.initialize();

    let uri = "file:///test/comp.sp";
    let src = "\
struct Node {
    value: int
    next: *Node?
}
fn Node.bump(self: *Node, delta: int) {
    self.value += delta;
}
arena = Arena.new();
p = arena.new(Node { value: 1, next: null });
a = [10, 20];
pos = Pos.new(1, 2);
d = DSU.new(10);
print(p.value, a.len(), pos.r, d.components());
";
    let diag = client.open(uri, src);
    assert!(
        diag.get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Document symbols should list Node (with child fields/methods), arena, p, a, pos.
    let syms = client.send_request(
        "textDocument/documentSymbol",
        Json::obj([("textDocument", Json::obj([("uri", uri.into())]))]),
    );
    let sym_arr = syms.get("result").unwrap().as_array().unwrap();
    let node_sym = sym_arr
        .iter()
        .find(|s| s.get("name").and_then(Json::as_str) == Some("Node"))
        .expect("Node symbol missing");
    let kids = node_sym.get("children").unwrap().as_array().unwrap();
    assert!(
        kids.iter()
            .any(|k| k.get("name").and_then(Json::as_str) == Some("value"))
    );
    assert!(
        kids.iter()
            .any(|k| k.get("name").and_then(Json::as_str) == Some("bump"))
    );

    // Semantic tokens should be non-empty and multiple of 5.
    let sem = client.send_request(
        "textDocument/semanticTokens/full",
        Json::obj([("textDocument", Json::obj([("uri", uri.into())]))]),
    );
    let data = sem
        .get("result")
        .unwrap()
        .get("data")
        .unwrap()
        .as_array()
        .unwrap();
    assert!(!data.is_empty() && data.len().is_multiple_of(5));

    // Simulate typing `p.` mid-edit (syntax error, falls back to last_good_index!).
    let mid_edit = format!("{src}p.\n");
    let _ = client.change_full(uri, 2, &mid_edit);
    let comp_p = client.send_request(
        "textDocument/completion",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 2)),
        ]),
    );
    let labels_p: Vec<&str> = comp_p
        .get("result")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i.get("label").and_then(Json::as_str))
        .collect();
    assert!(labels_p.contains(&"value"), "got: {labels_p:?}");
    assert!(labels_p.contains(&"next"), "got: {labels_p:?}");
    assert!(labels_p.contains(&"bump"), "got: {labels_p:?}");

    // Simulate typing `a.` -> should suggest `len` (with insertText `len()`), `push`, `pop`, `last`.
    let mid_a = format!("{src}a.\n");
    let _ = client.change_full(uri, 3, &mid_a);
    let comp_a = client.send_request(
        "textDocument/completion",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 2)),
        ]),
    );
    let arr_items = comp_a.get("result").unwrap().as_array().unwrap();
    let len_item = arr_items
        .iter()
        .find(|i| i.get("label").and_then(Json::as_str) == Some("len"))
        .expect("missing len completion");
    assert_eq!(
        len_item.get("insertText").and_then(Json::as_str),
        Some("len()")
    );

    // Simulate typing `@` -> should suggest `unchecked`, `deep`, `memo`.
    let mid_at = format!("{src}@\n");
    let _ = client.change_full(uri, 4, &mid_at);
    let comp_at = client.send_request(
        "textDocument/completion",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 1)),
        ]),
    );
    let attr_labels: Vec<&str> = comp_at
        .get("result")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i.get("label").and_then(Json::as_str))
        .collect();
    assert!(attr_labels.contains(&"deep") && attr_labels.contains(&"memo"));

    // Signature help inside `d.unite(0, |` -> activeParameter == 1.
    let sig_src = format!("{src}_ = d.unite(0, \n");
    let _ = client.change_full(uri, 5, &sig_src);
    let sig = client.send_request(
        "textDocument/signatureHelp",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(13, 15)),
        ]),
    );
    let sig_res = sig.get("result").unwrap();
    assert_eq!(
        sig_res.get("activeParameter").and_then(Json::as_i64),
        Some(1)
    );
    let label = sig_res
        .get("signatures")
        .unwrap()
        .as_array()
        .unwrap()[0]
        .get("label")
        .and_then(Json::as_str)
        .unwrap();
    assert!(label.contains("unite(a: int, b: int)"), "got: {label}");

    client.shutdown();
}

#[test]
fn lsp_builtins_hover_definition_completion_signature_and_incremental_eof() {
    let mut client = LspClient::spawn();
    client.initialize();

    let uri = "file:///test/builtins_check.sp";
    // Note: intentionally NO trailing newline, matching files like examples/custom_vec.sp.
    let src = "\
struct Box {
    alloc: Allocator
}
fn Box.make(self: *Box, n: int) -> *int {
    p = self.alloc.array<int>(n);
    self.alloc.free(p, n);
    return p;
}
n = read<int>();
a = read<int>(n);
g: [[int]] = [[]; n];
arena = Arena.new();
al = arena.allocator();
dsu = DSU.new(n);
pt = Pos.new(1, 2);
m = mod.new<998244353>(5);
b = bigint.new(123);
print(a.len(), g.len(), dsu.unite(0, 1), pt.r, m.pow(2), b.str(), max(1, 2));";

    let diag = client.open(uri, src);
    assert!(
        diag.get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty(),
        "expected no diagnostics, got: {diag:?}"
    );

    let hover_at = |client: &mut LspClient, line: u32, ch: u32| -> String {
        let resp = client.send_request(
            "textDocument/hover",
            Json::obj([
                ("textDocument", Json::obj([("uri", uri.into())])),
                ("position", pos(line, ch)),
            ]),
        );
        resp.get("result")
            .and_then(|r| r.get("contents"))
            .and_then(|c| c.get("value"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string()
    };

    // Built-in instance & static method hovers (and no false global collisions!).
    let h_array = hover_at(&mut client, 4, 21);
    assert!(
        h_array.contains("Allocator.array<T>(n: int) -> *T"),
        "alloc.array hover was: {h_array}"
    );
    let h_free = hover_at(&mut client, 5, 17);
    assert!(
        h_free.contains("Allocator.free(ptr: *T, count: int)"),
        "alloc.free hover was: {h_free}"
    );
    let h_anew = hover_at(&mut client, 11, 15);
    assert!(
        h_anew.contains("Arena.new() -> Arena"),
        "Arena.new hover was: {h_anew}"
    );
    let h_alloc = hover_at(&mut client, 12, 13);
    assert!(
        h_alloc.contains("Arena.allocator() -> Allocator"),
        "arena.allocator hover was: {h_alloc}"
    );
    let h_len = hover_at(&mut client, 17, 9);
    assert!(
        h_len.contains("Vec<int>.len() -> int"),
        "a.len hover was: {h_len}"
    );
    let h_unite = hover_at(&mut client, 17, 29);
    assert!(
        h_unite.contains("DSU.unite(a: int, b: int) -> bool"),
        "dsu.unite hover was: {h_unite}"
    );
    let h_pos_r = hover_at(&mut client, 17, 44);
    assert!(
        h_pos_r.contains("(field) Pos.r: int"),
        "pt.r hover was: {h_pos_r}"
    );
    let h_mpow = hover_at(&mut client, 17, 50);
    assert!(
        h_mpow.contains("pow(e: int) -> Self"),
        "m.pow hover was: {h_mpow}"
    );
    let h_bstr = hover_at(&mut client, 17, 60);
    assert!(
        h_bstr.contains("bigint.str() -> str"),
        "b.str hover was: {h_bstr}"
    );

    // Go-to-definition on built-in types, functions, static & instance methods -> builtins.sp!
    let def_at = |client: &mut LspClient, line: u32, ch: u32| -> (String, i64) {
        let resp = client.send_request(
            "textDocument/definition",
            Json::obj([
                ("textDocument", Json::obj([("uri", uri.into())])),
                ("position", pos(line, ch)),
            ]),
        );
        let res = resp.get("result").expect("missing definition result");
        let target_uri = res
            .get("uri")
            .and_then(Json::as_str)
            .expect("expected definition uri")
            .to_string();
        let target_line = res
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64)
            .expect("expected definition line");
        (target_uri, target_line)
    };

    let (stub_uri, alloc_line) = def_at(&mut client, 1, 13); // Allocator
    assert!(stub_uri.ends_with("/sprint-lsp/builtins.sp"), "got: {stub_uri}");
    let stub_path = stub_uri.strip_prefix("file://").unwrap();
    let stub_text = std::fs::read_to_string(stub_path).expect("builtins.sp should exist on disk");
    let stub_lines: Vec<&str> = stub_text.lines().collect();
    assert!(
        stub_lines[alloc_line as usize].contains("Allocator"),
        "line {alloc_line}: {}",
        stub_lines[alloc_line as usize]
    );

    let (_, array_line) = def_at(&mut client, 4, 21); // self.alloc.array
    assert!(
        stub_lines[array_line as usize].contains("Allocator.array<T>"),
        "line {array_line}: {}",
        stub_lines[array_line as usize]
    );

    let (_, anew_line) = def_at(&mut client, 11, 15); // Arena.new
    assert!(
        stub_lines[anew_line as usize].contains("Arena.new()"),
        "line {anew_line}: {}",
        stub_lines[anew_line as usize]
    );

    let (_, max_line) = def_at(&mut client, 17, 67); // max
    assert!(
        stub_lines[max_line as usize].contains("fn max("),
        "line {max_line}: {}",
        stub_lines[max_line as usize]
    );

    // Opening builtins.sp in the editor should produce zero diagnostics.
    let stub_diag = client.open(&stub_uri, &stub_text);
    assert!(
        stub_diag
            .get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty(),
        "builtins.sp should have no diagnostics"
    );

    // References on built-in `read` (lines 8 and 9).
    let read_refs = client.send_request(
        "textDocument/references",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(8, 5)),
            ("context", Json::obj([("includeDeclaration", true.into())])),
        ]),
    );
    assert_eq!(read_refs.get("result").unwrap().as_array().unwrap().len(), 2);

    // Renaming a built-in must fail cleanly.
    let bad_ren = client.send_request(
        "textDocument/rename",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(8, 5)),
            ("newName", "my_read".into()),
        ]),
    );
    assert!(bad_ren.get("error").is_some());

    // Signature help on generic built-in method `self.alloc.array<int>(`.
    let sig_array = client.send_request(
        "textDocument/signatureHelp",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(4, 30)),
        ]),
    );
    let sig_label = sig_array
        .get("result")
        .unwrap()
        .get("signatures")
        .unwrap()
        .as_array()
        .unwrap()[0]
        .get("label")
        .and_then(Json::as_str)
        .unwrap();
    assert!(sig_label.contains("array<T>(n: int)"), "got: {sig_label}");

    // Incremental didChange at EOF with `end.line == line_count` (exact shape Neovim sends!).
    let line_count = src.lines().count() as u32;
    let last_line_len = src.lines().last().unwrap().len() as u32;
    client.send_notification(
        "textDocument/didChange",
        Json::obj([
            (
                "textDocument",
                Json::obj([("uri", uri.into()), ("version", 2i64.into())]),
            ),
            (
                "contentChanges",
                Json::Array(vec![Json::obj([
                    (
                        "range",
                        Json::obj([
                            ("start", pos(line_count - 1, last_line_len)),
                            ("end", pos(line_count, 0)),
                        ]),
                    ),
                    ("text", "\narena.allocator().".into()),
                ])]),
            ),
        ]),
    );
    let _ = client.read_notification();

    // Completion after chained `arena.allocator().` on the newly appended line!
    let comp_chain = client.send_request(
        "textDocument/completion",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(line_count, 18)),
        ]),
    );
    let chain_items = comp_chain.get("result").unwrap().as_array().unwrap();
    let chain_labels: Vec<&str> = chain_items
        .iter()
        .filter_map(|i| i.get("label").and_then(Json::as_str))
        .collect();
    assert!(
        chain_labels.contains(&"new")
            && chain_labels.contains(&"array")
            && chain_labels.contains(&"free"),
        "chained allocator completions: {chain_labels:?}"
    );
    // Generic `array` should NOT insert `array()` (it requires `<T>(n)`).
    let arr_item = chain_items
        .iter()
        .find(|i| i.get("label").and_then(Json::as_str) == Some("array"))
        .unwrap();
    assert!(arr_item.get("insertText").is_none());

    // Case-insensitive completion: typing `hash` suggests `HashMap` and `HashSet`.
    let _ = client.change_full(uri, 3, &format!("{src}\nhash"));
    let comp_hash = client.send_request(
        "textDocument/completion",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(line_count, 4)),
        ]),
    );
    let hash_labels: Vec<&str> = comp_hash
        .get("result")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i.get("label").and_then(Json::as_str))
        .collect();
    assert!(
        hash_labels.contains(&"HashMap") && hash_labels.contains(&"HashSet"),
        "case-insensitive hash completions: {hash_labels:?}"
    );

    client.shutdown();
}

#[test]
fn lsp_range_and_prefix_not_len_and_docstrings() {
    let mut client = LspClient::spawn();
    client.initialize();

    let uri = "file:///test/range_len.sp";
    let src = "\
// File banner (normal comment)
/// A point container.
struct Item {
    /// Stored value.
    val_x: int
}

/// Detached docstring (blank line below)

//// Banner divider
fn sum_checked(v: [int], g: [[int]]) -> int {
    ans = 0;
    for i in 0..v.len() {
        ans += v[i];
    }
    if !v.empty() {
        ans += g[0].len();
    }
    return ans;
}
";
    let diag = client.open(uri, src);
    assert!(
        diag.get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty(),
        "unexpected diags: {diag:?}"
    );

    let hover_at = |client: &mut LspClient, line: u32, ch: u32| -> String {
        let resp = client.send_request(
            "textDocument/hover",
            Json::obj([
                ("textDocument", Json::obj([("uri", uri.into())])),
                ("position", pos(line, ch)),
            ]),
        );
        resp.get("result")
            .and_then(|r| r.get("contents"))
            .and_then(|c| c.get("value"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string()
    };

    // Hover on `v.len()` inside `for i in 0..v.len() {` (line 12, col 19)!
    let h_len = hover_at(&mut client, 12, 19);
    assert!(
        h_len.contains("Vec<int>.len() -> int"),
        "0..v.len() hover was: {h_len}"
    );

    // Go-to-definition on `v.len()` inside `0..v.len()` -> builtins.sp (`fn Vec.len()`)!
    let d_len = client.send_request(
        "textDocument/definition",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(12, 19)),
        ]),
    );
    let duri = d_len
        .get("result")
        .and_then(|r| r.get("uri"))
        .and_then(Json::as_str)
        .unwrap_or("");
    let dline = d_len
        .get("result")
        .and_then(|r| r.get("range"))
        .and_then(|r| r.get("start"))
        .and_then(|s| s.get("line"))
        .and_then(Json::as_i64)
        .unwrap_or(-1);
    assert!(
        duri.ends_with("/sprint-lsp/builtins.sp"),
        "0..v.len() def uri was: {duri}"
    );
    let stub_text = std::fs::read_to_string(duri.strip_prefix("file://").unwrap()).unwrap();
    let stub_line = stub_text.lines().nth(dline as usize).unwrap_or("");
    assert!(stub_line.contains("fn Vec.len()"), "got: {stub_line}");
    assert!(!stub_text.contains("struct Graph"), "Graph should not be in builtins.sp");
    assert!(!stub_text.contains("struct Grid"), "Grid should not be in builtins.sp");

    // Signature help inside `0..v.len(` (line 12, col 22).
    let sig_len = client.send_request(
        "textDocument/signatureHelp",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(12, 22)),
        ]),
    );
    let sig_lbl = sig_len
        .get("result")
        .unwrap()
        .get("signatures")
        .unwrap()
        .as_array()
        .unwrap()[0]
        .get("label")
        .and_then(Json::as_str)
        .unwrap();
    assert!(sig_lbl.contains("len() -> int"), "got: {sig_lbl}");

    // Hover on `!v.empty()` (line 15, col 11) and `g[0].len()` (line 16, col 21).
    let h_empty = hover_at(&mut client, 15, 11);
    assert!(
        h_empty.contains("Vec<int>.empty() -> bool"),
        "!v.empty() hover was: {h_empty}"
    );
    let h_adj_len = hover_at(&mut client, 16, 21);
    assert!(
        h_adj_len.contains("Vec<int>.len() -> int"),
        "g[0].len() hover was: {h_adj_len}"
    );

    // `///` attaches to `Item` and its field `val_x`, while `//` / `////` / detached `///` do NOT attach to `sum_checked`.
    let h_item = hover_at(&mut client, 2, 8);
    assert!(
        h_item.contains("A point container.") && !h_item.contains("File banner"),
        "Item hover was: {h_item}"
    );
    let h_field = hover_at(&mut client, 4, 5);
    assert!(
        h_field.contains("Stored value."),
        "Item.val_x hover was: {h_field}"
    );
    let h_sum = hover_at(&mut client, 10, 5);
    assert!(
        h_sum.contains("fn sum_checked")
            && !h_sum.contains("Detached")
            && !h_sum.contains("Banner"),
        "sum_checked hover was: {h_sum}"
    );

    // Completion after `0..v.` mid-edit should suggest `len`!
    let mid = src.replace("0..v.len()", "0..v.");
    let _ = client.change_full(uri, 2, &mid);
    let comp = client.send_request(
        "textDocument/completion",
        Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            ("position", pos(12, 18)),
        ]),
    );
    let labels: Vec<&str> = comp
        .get("result")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i.get("label").and_then(Json::as_str))
        .collect();
    assert!(labels.contains(&"len"), "0..v. completions: {labels:?}");

    client.shutdown();
}

#[test]
fn fixed_array_completions_match_the_compiler() {
    use sprint::lsp::analysis::{DocumentState, Position};
    let doc = DocumentState::new("a: [int; 2] = [4, 7];\nprint(a.last());".into(), 1);
    assert!(doc.diagnostics.is_empty());
    let items = doc.complete(Position {
        line: 1,
        character: 8,
    });
    for method in ["len", "empty", "last"] {
        assert!(items.iter().any(|item| item.label == method), "{method}");
    }
    assert!(!items.iter().any(|item| item.label == "push"));
}

#[test]
fn lsp_unterminated_utf8_block_comment_no_panic() {
    use sprint::lsp::analysis::DocumentState;

    let doc1 = DocumentState::new("/* é".into(), 1);
    let toks1 = doc1.semantic_tokens();
    assert_eq!(toks1.len(), 5);
    assert_eq!(toks1[0], 0); // deltaLine
    assert_eq!(toks1[1], 0); // deltaCol
    assert_eq!(toks1[2], 4); // UTF-16 length of "/* é"

    let doc2 = DocumentState::new("/* 😀".into(), 1);
    let toks2 = doc2.semantic_tokens();
    assert_eq!(toks2.len(), 5);
    assert_eq!(toks2[2], 5); // UTF-16 length of "/* 😀" (3 + 2 surrogate pair)
}

#[test]
fn lsp_json_malformed_unicode_and_surrogates() {
    // Non-ASCII byte inside \uXXXX escape must return Err without panicking on UTF-8 boundary.
    assert!(json::parse("\"\\u123é\"").is_err());
    // High surrogate followed by non-low-surrogate (< 0xDC00) must not underflow/panic.
    assert!(json::parse("\"\\uD800\\u0041\"").is_err());
    // High surrogate followed by > 0xDFFF must not produce corrupted char.
    assert!(json::parse("\"\\uD800\\uE000\"").is_err());
    // Unpaired high or low surrogates must error.
    assert!(json::parse("\"\\uD800\"").is_err());
    assert!(json::parse("\"\\uDC00\"").is_err());
    // Valid surrogate pair still decodes cleanly.
    assert_eq!(
        json::parse("\"\\uD83D\\uDE00\""),
        Ok(Json::Str("😀".to_string()))
    );
}

#[test]
fn lsp_rename_rejected_on_stale_offsets() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let mut doc = DocumentState::new("x = 1;\ny = x + 1;\n".into(), 1);
    assert!(doc.rename(Position { line: 0, character: 0 }, "z").is_ok());

    // Introduce a syntax error that shifts line offsets.
    doc.update_full("x = \ny = x + 1;\n".into(), 2);
    assert!(!doc.index_is_fresh);
    let err = doc
        .rename(Position { line: 0, character: 0 }, "z")
        .unwrap_err();
    assert!(
        err.contains("syntax errors"),
        "expected syntax-error rejection, got: {err}"
    );
}

#[test]
fn lsp_shared_fn_and_main_names_do_not_swap_types() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let src = "\
fn greet(x: str) -> str {
    tmp = x.trim();
    return tmp;
}
x = 42;
tmp = x + 1;
";
    let doc = DocumentState::new(src.into(), 1);
    assert!(doc.diagnostics.is_empty(), "diags: {:?}", doc.diagnostics);

    // Inside `greet`: param `x` and local `tmp` are `str`.
    let (h_fn_x, _) = doc.hover(Position { line: 0, character: 9 }).unwrap();
    assert!(h_fn_x.contains("x: str"), "fn param x hover: {h_fn_x}");
    let (h_fn_tmp, _) = doc.hover(Position { line: 1, character: 5 }).unwrap();
    assert!(h_fn_tmp.contains("tmp: str"), "fn local tmp hover: {h_fn_tmp}");

    // In `main`: `x` and `tmp` are `int`.
    let (h_main_x, _) = doc.hover(Position { line: 4, character: 0 }).unwrap();
    assert!(h_main_x.contains("x: int"), "main x hover: {h_main_x}");
    let (h_main_tmp, _) = doc.hover(Position { line: 5, character: 1 }).unwrap();
    assert!(h_main_tmp.contains("tmp: int"), "main tmp hover: {h_main_tmp}");
}

#[test]
fn lsp_top_level_fn_isolates_main_scope_while_nested_fn_captures() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let src = "\
x = 10;
fn isolated() -> int {
    x = 20;
    return x;
}
fn outer() -> int {
    acc = 0;
    fn bump(d: int) {
        acc += d;
    }
    bump(5);
    return acc;
}
y = x + isolated() + outer();
";
    let doc = DocumentState::new(src.into(), 1);
    assert!(doc.diagnostics.is_empty(), "diags: {:?}", doc.diagnostics);

    // `main`'s `x` (lines 0 and 13) must NOT include `isolated`'s `x` (lines 2 and 3).
    let main_x_refs = doc.references(Position { line: 0, character: 0 }, true);
    let main_x_lines: Vec<u32> = main_x_refs.iter().map(|r| r.start.line).collect();
    assert_eq!(main_x_lines, vec![0, 13], "main x refs: {main_x_refs:?}");

    // `isolated`'s `x` (lines 2 and 3) must NOT include `main`'s `x`.
    let fn_x_refs = doc.references(Position { line: 2, character: 4 }, true);
    let fn_x_lines: Vec<u32> = fn_x_refs.iter().map(|r| r.start.line).collect();
    assert_eq!(fn_x_lines, vec![2, 3], "fn x refs: {fn_x_refs:?}");

    // Nested `bump` still captures `outer`'s `acc` (lines 6, 8, 11).
    let acc_refs = doc.references(Position { line: 6, character: 4 }, true);
    let acc_lines: Vec<u32> = acc_refs.iter().map(|r| r.start.line).collect();
    assert_eq!(acc_lines, vec![6, 8, 11], "acc refs: {acc_refs:?}");
}

#[test]
fn lsp_struct_lit_field_and_method_owner_rename() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let src = "\
struct Point {
    x: int
    y: int
}
fn Point.sum(self: *Point) -> int {
    return self.x + self.y;
}
x = 10;
p = Point { x: x, y: 20 };
z = p.x + p.sum();
";
    let doc = DocumentState::new(src.into(), 1);
    assert!(doc.diagnostics.is_empty(), "diags: {:?}", doc.diagnostics);

    // Renaming field `Point.x` (line 1, col 4) must hit:
    // line 1 (`x: int`), line 5 (`self.x`), line 8 field name (`x:`), line 9 (`p.x`).
    // It must NOT hit local var `x` (line 7 or the value `x` at line 8 col 15).
    let field_edits = doc
        .rename(Position { line: 1, character: 4 }, "px")
        .unwrap();
    let field_locs: Vec<(u32, u32)> = field_edits
        .iter()
        .map(|r| (r.start.line, r.start.character))
        .collect();
    assert_eq!(
        field_locs,
        vec![(1, 4), (5, 16), (8, 12), (9, 6)],
        "field rename locs: {field_locs:?}"
    );

    // Renaming local var `x` (line 7, col 0) only hits line 7 and line 8 col 15.
    let var_edits = doc
        .rename(Position { line: 7, character: 0 }, "vx")
        .unwrap();
    let var_locs: Vec<(u32, u32)> = var_edits
        .iter()
        .map(|r| (r.start.line, r.start.character))
        .collect();
    assert_eq!(
        var_locs,
        vec![(7, 0), (8, 15)],
        "var rename locs: {var_locs:?}"
    );

    // Renaming `struct Point` (line 0, col 7) must also rename `Point` in `fn Point.sum`!
    let struct_edits = doc
        .rename(Position { line: 0, character: 7 }, "Pt")
        .unwrap();
    let struct_locs: Vec<(u32, u32)> = struct_edits
        .iter()
        .map(|r| (r.start.line, r.start.character))
        .collect();
    assert!(
        struct_locs.contains(&(0, 7))
            && struct_locs.contains(&(4, 3))
            && struct_locs.contains(&(4, 20))
            && struct_locs.contains(&(8, 4)),
        "struct rename locs: {struct_locs:?}"
    );
}

#[test]
fn lsp_crlf_semantic_tokens_within_line_lengths() {
    use sprint::lsp::analysis::DocumentState;

    let src = "// hi\r\n/* a\r\n\r\nb */\r\nx = 1;\r\n";
    let doc = DocumentState::new(src.into(), 1);
    let raw = doc.semantic_tokens();
    assert!(raw.len().is_multiple_of(5));

    let line_lens: Vec<u32> = src
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).encode_utf16().count() as u32)
        .collect();

    let mut line = 0u32;
    let mut col = 0u32;
    let mut decoded = Vec::new();
    for chunk in raw.as_chunks::<5>().0 {
        let d_line = chunk[0];
        let d_col = chunk[1];
        let len = chunk[2];
        line += d_line;
        col = if d_line == 0 { col + d_col } else { d_col };
        assert!(
            col + len <= line_lens[line as usize],
            "token on line {line} ({col}..{}) exceeds line length {}",
            col + len,
            line_lens[line as usize]
        );
        decoded.push((line, col, len, chunk[3]));
    }
    // Line 0 `// hi` must have length 5 (no `\r`).
    assert_eq!(decoded[0], (0, 0, 5, 10));
    // Line 2 (blank line inside `/* ... */`) must emit NO token.
    assert!(
        !decoded.iter().any(|&(l, _, _, _)| l == 2),
        "blank CRLF line in block comment emitted token: {decoded:?}"
    );
}

#[test]
fn lsp_path_to_file_uri_encodes_non_ascii() {
    use sprint::lsp::builtins_stub::path_to_file_uri;
    use std::path::Path;

    let uri = path_to_file_uri(Path::new("/tmp/café #1/sprint-lsp/builtins.sp"));
    assert_eq!(uri, "file:///tmp/caf%C3%A9%20%231/sprint-lsp/builtins.sp");
    assert!(uri.is_ascii());
}

#[test]
fn lsp_forward_declared_fn_and_struct_completion_sighelp_and_dot() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let src = "\
b = make_box(7);
v = b.value;
fn make_box(n: int) -> Box {
    return Box { value: n };
}
struct Box {
    value: int
}
";
    let doc = DocumentState::new(src.into(), 1);
    assert!(doc.diagnostics.is_empty(), "diags: {:?}", doc.diagnostics);

    // Completion at line 0 col 4 (`make_box` and `Box` declared later in file).
    let comp = doc.complete(Position { line: 0, character: 4 });
    let labels: Vec<&str> = comp.iter().map(|c| c.label.as_str()).collect();
    assert!(labels.contains(&"make_box"), "completions: {labels:?}");
    assert!(labels.contains(&"Box"), "completions: {labels:?}");

    // Signature help inside `make_box(7)` at line 0 col 13.
    let sig = doc
        .signature_help(Position { line: 0, character: 13 })
        .expect("expected signature help for forward-declared fn");
    assert!(sig.label.contains("fn make_box(n: int) -> Box"), "got: {}", sig.label);

    // Chained dot completion on forward-declared fn returning forward-declared struct: `make_box(7).`
    let mut doc2 = doc;
    doc2.update_full(
        "x = make_box(7).\nfn make_box(n: int) -> Box {\n    return Box { value: n };\n}\nstruct Box {\n    value: int\n}\n"
            .into(),
        2,
    );
    let dot_comp = doc2.complete(Position { line: 0, character: 16 });
    let dot_labels: Vec<&str> = dot_comp.iter().map(|c| c.label.as_str()).collect();
    assert!(dot_labels.contains(&"value"), "dot completions: {dot_labels:?}");
}

#[test]
fn lsp_document_symbol_does_not_leak_byte0_block_locals() {
    use sprint::lsp::analysis::DocumentState;

    let src = "\
if true {
    hidden = 1;
}
for i in 0..3 {
    inner = i;
}
top = 42;
";
    let doc = DocumentState::new(src.into(), 1);
    assert!(doc.diagnostics.is_empty(), "diags: {:?}", doc.diagnostics);
    let syms = doc.document_symbols();
    let names: Vec<&str> = syms.iter().map(|(d, _)| d.name.as_str()).collect();
    assert!(names.contains(&"top"), "expected top in {names:?}");
    assert!(
        !names.contains(&"hidden") && !names.contains(&"i") && !names.contains(&"inner"),
        "local variables leaked into documentSymbol: {names:?}"
    );
}

#[test]
fn lsp_non_ascii_lexer_diagnostic_range_is_nonzero() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let doc = DocumentState::new("é".into(), 1);
    assert_eq!(doc.diagnostics.len(), 1);
    let r = doc.diagnostics[0].range;
    assert_eq!(r.start, Position { line: 0, character: 0 });
    assert_eq!(r.end, Position { line: 0, character: 1 });
}

#[test]
fn lsp_signature_help_ignores_keywords() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let doc_if = DocumentState::new("if (".into(), 1);
    assert!(
        doc_if
            .signature_help(Position { line: 0, character: 4 })
            .is_none()
    );

    let doc_while = DocumentState::new("while (".into(), 1);
    assert!(
        doc_while
            .signature_help(Position { line: 0, character: 7 })
            .is_none()
    );
}

#[test]
fn lsp_rust_style_formatter_and_request() {
    use sprint::lsp::format::{FormatOptions, format_document};
    use sprint::lsp::json::Json;
    use sprint::lsp::server::LspServer;

    let messy = "\n\n/// Docstring\nstruct Pair<A,B>{\na:A\nb:B\n}\n\n\n\nfn solve(n:int,g:Vec<Vec<int>>,f:fn(int,int)->bool)->int{\n\nval x=-1;\nif !f(x,n)&&x<n{\nfor i in 0 .. n{\na=g[i][^1];\ny=a*2+1; // inline\n}\n}else{\nnums=[3,1,2];\nnums.sort(|a,b|a>b);\nz=||42;\n}\nreturn 0;\n\n}\n\n";
    let expected = "\
/// Docstring
struct Pair<A, B> {
    a: A
    b: B
}

fn solve(n: int, g: Vec<Vec<int>>, f: fn(int, int) -> bool) -> int {
    val x = -1;
    if !f(x, n) && x < n {
        for i in 0..n {
            a = g[i][^1];
            y = a * 2 + 1; // inline
        }
    } else {
        nums = [3, 1, 2];
        nums.sort(|a, b| a > b);
        z = || 42;
    }
    return 0;
}
";
    let formatted = format_document(messy, FormatOptions::default()).unwrap();
    assert_eq!(formatted, expected);
    // Idempotent
    assert_eq!(
        format_document(&formatted, FormatOptions::default()).unwrap(),
        expected
    );

    // Multi-line lambda block inside a call should indent only +1 level, not +2.
    let lambda_block = "nums.sort(|a,b|{\nt = a-b;\nreturn t>0;\n});\n";
    let lambda_expected = "\
nums.sort(|a, b| {
    t = a - b;
    return t > 0;
});
";
    assert_eq!(
        format_document(lambda_block, FormatOptions::default()).unwrap(),
        lambda_expected
    );

    // `else` and `else if` must be joined onto the same line as the closing `}`.
    let split_else = "if a {\nx = 1;\n}\nelse if b {\nx = 2;\n}\n\nelse {\nx = 3;\n}\n";
    let split_else_expected = "\
if a {
    x = 1;
} else if b {
    x = 2;
} else {
    x = 3;
}
";
    assert_eq!(
        format_document(split_else, FormatOptions::default()).unwrap(),
        split_else_expected
    );

    // End-to-end LSP textDocument/formatting request
    let mut server = LspServer::new();
    let init = server.handle_message("initialize", Some(Json::from(1i64)), &Json::Null);
    let caps = init[0].get("result").unwrap().get("capabilities").unwrap();
    assert_eq!(caps.get("documentFormattingProvider"), Some(&Json::Bool(true)));

    let uri = "file:///tmp/fmt_test.sp";
    server.handle_message(
        "textDocument/didOpen",
        None,
        &Json::obj([(
            "textDocument",
            Json::obj([
                ("uri", uri.into()),
                ("version", 1i64.into()),
                ("text", "x=1+2;\n".into()),
            ]),
        )]),
    );
    let resp = server.handle_message(
        "textDocument/formatting",
        Some(Json::from(2i64)),
        &Json::obj([
            ("textDocument", Json::obj([("uri", uri.into())])),
            (
                "options",
                Json::obj([("tabSize", 4i64.into()), ("insertSpaces", true.into())]),
            ),
        ]),
    );
    let edits = resp[0].get("result").unwrap().as_array().unwrap();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].get("newText").unwrap().as_str(), Some("x = 1 + 2;\n"));

    // Go-to-definition, hover, and completion on built-in `.new()` (generic and non-generic).
    use sprint::lsp::analysis::{DocumentState, Position};
    let doc = DocumentState::new(
        "v = Vec.new<int>();\nd = DSU.new(5);\nm = HashMap.new<str, int>();\n".into(),
        1,
    );
    assert!(doc.diagnostics.is_empty(), "{:?}", doc.diagnostics);
    let (uri1, _) = doc
        .definition(Position { line: 0, character: 9 }, "file:///t.sp")
        .expect("definition on Vec.new<int>");
    assert!(uri1.ends_with("builtins.sp"), "{uri1}");
    let (uri2, _) = doc
        .definition(Position { line: 1, character: 9 }, "file:///t.sp")
        .expect("definition on DSU.new");
    assert!(uri2.ends_with("builtins.sp"), "{uri2}");
    let (hover3, _) = doc
        .hover(Position { line: 2, character: 13 })
        .expect("hover on HashMap.new<str, int>");
    assert!(hover3.contains("HashMap.new<K, V>()"), "{hover3}");
}
