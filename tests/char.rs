use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn compile_and_run(src: &str, stdin_data: &[u8]) -> (bool, String, String) {
    let cpp = sprint::compile_to_cpp(src).expect("Sprint compile failed");
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let cpp_path = dir.join(format!("sp_char_{}_{}.cpp", std::process::id(), id));
    let bin_path = dir.join(format!("sp_char_{}_{}.out", std::process::id(), id));

    fs::write(&cpp_path, &cpp).unwrap();
    let cc = Command::new("clang++")
        .args(["-std=c++20", "-O0"])
        .arg(&cpp_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("failed to run clang++");
    let _ = fs::remove_file(&cpp_path);
    assert!(
        cc.status.success(),
        "C++ compile failed:\n{}\n--- generated C++ ---\n{}",
        String::from_utf8_lossy(&cc.stderr),
        cpp
    );

    let mut child = Command::new(&bin_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn binary");
    child.stdin.take().unwrap().write_all(stdin_data).unwrap();
    let out = child.wait_with_output().unwrap();
    let _ = fs::remove_file(&bin_path);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run(src: &str, input: &str, expected: &str) {
    let (ok, stdout, stderr) = compile_and_run(src, input.as_bytes());
    assert!(ok, "stderr: {stderr}");
    assert_eq!(stdout, expected);
}

#[test]
fn char_literals_unicode_lists_and_string_iteration() {
    run(
        r#"
        fn as_text(c: char) -> str { return f"{c}"; }

        text = "éa🌍";
        letters: [char] = text.chars();
        again = chars("éa🌍");
        println(letters.len(), again.len(), letters[0], letters[2]);
        println(as_text(letters[1]), f"{letters[2]:*^3}");
        println('a', 'é', '🌍', '\n' == '\n');

        for c in text {
            print(c);
        }
        println();

        // Indexing returns char (byte-indexed for O(1) access).
        ascii = "abc";
        ch: char = ascii[0];
        println(ch, ascii[^1], ascii[2] - ascii[0], text.len(), text[0] as int, 'é' as int);
    "#,
        "",
        "3 3 é 🌍\na *🌍*\na é 🌍 true\néa🌍\na c 2 7 195 233\n",
    );
}

#[test]
fn char_arithmetic_comparison_casts_and_containers() {
    run(
        r#"
        println('c' - 'a', 'a' + 2, 2 + 'a', 'z' - 1, 'a' < 'é');
        code = '🌍' as int;
        round = code as char;
        wide: i128 = round as i128;
        unsigned: u64 = round as u64;
        println(code, round, round == '🌍', wide == (code as i128), unsigned == (code as u64));

        sorted = ['z', 'é', 'a', '🌍'];
        sort(sorted);
        counts = HashMap.new<char, int>();
        for c in "abéé" {
            counts[c] += 1;
        }
        for c in sorted {
            print(c);
        }
        println(counts['é']);
    "#,
        "",
        "2 c c y true\n127757 🌍 true true true\nazé🌍2\n",
    );
}

#[test]
fn read_chars_and_deep_unicode_iteration() {
    run(
        r#"
        @deep
        fn walk(s: str) {
            for c in s {
                if c == 'x' {
                    walk("");
                } else {
                    print(c);
                }
            }
        }
        a, b, c = read<char, char, char>();
        println(a, b, c);
        walk("éx🌍");
        println();
    "#,
        "é 🌍 z\n",
        "é 🌍 z\né🌍\n",
    );

    run(
        "values = read<char>(3);\nprintln(values.len(), values[0], values[1], values[2]);\n",
        "aé🌍",
        "3 a é 🌍\n",
    );
}

#[test]
fn checked_char_conversion_and_arithmetic_trap() {
    for src in [
        "x = 55296 as char;\nprintln(x);",
        "x = '🌍' + 1000000;\nprintln(x);",
    ] {
        let (ok, _, stderr) = compile_and_run(src, b"");
        assert!(!ok);
        assert!(stderr.contains("invalid char code point"), "{stderr}");
    }
}

#[test]
fn malformed_char_literals_and_wrong_types_fail_to_compile() {
    for (src, expected) in [
        ("x = '';", "empty character literal"),
        ("x = 'ab';", "expected closing quote"),
        ("x: char = 97;", "type mismatch"),
    ] {
        let err = sprint::compile_to_cpp(src).expect_err(src);
        assert!(err.to_string().contains(expected), "{err}");
    }
}

#[test]
fn debug_prints_character_values() {
    let (ok, stdout, stderr) = compile_and_run("c = 'é';\ndebug(c);\n", b"");
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.is_empty());
    assert_eq!(stderr, "[debug] c = 'é'\n");
}

#[test]
fn debug_prints_nested_character_collections() {
    let src = "layers = [read<str>().chars(), read<str>().chars()];\ndebug(layers);\n";
    let (ok, stdout, stderr) = compile_and_run(src, "éa 🌍".as_bytes());
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.is_empty());
    assert_eq!(stderr, "[debug] layers = [['é', 'a'], ['🌍']]\n");
}

#[test]
fn editor_infers_character_types_from_literals_and_string_splitting() {
    use sprint::lsp::analysis::{DocumentState, Position};

    let doc = DocumentState::new(
        "fn identity(c: char) -> char { return c; }\nletters = \"éa\".chars();\nfor c in \"éa\" {\n    println(c);\n}\n".into(),
        1,
    );
    assert!(doc.diagnostics.is_empty(), "{:?}", doc.diagnostics);
    let (letters, _) = doc
        .hover(Position {
            line: 1,
            character: 1,
        })
        .unwrap();
    assert!(letters.contains("Vec<char>"), "{letters}");
    let (c, _) = doc
        .hover(Position {
            line: 2,
            character: 4,
        })
        .unwrap();
    assert!(c.contains("char"), "{c}");
}
