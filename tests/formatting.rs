use sprint::lsp::analysis::{DocumentState, Position};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

fn execute(src: &str, input: &str) -> std::process::Output {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("sp-format-{}-{id}.sp", std::process::id()));
    std::fs::write(&path, src).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sprint"))
        .args(["run", "--submission"])
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    std::fs::remove_file(path).unwrap();
    out
}

fn run(src: &str, input: &str, expected: &str) {
    let out = execute(src, input);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
}

#[test]
fn output_separators_and_final_newline_are_explicit() {
    run(
        r#"
        print("A", 2);
        print();
        print("B");
        println("!", true);
        println();
        print("end");
    "#,
        "",
        "A 2B! true\n\nend",
    );
}

#[test]
fn interpolation_evaluates_each_field_once_in_order_and_returns_str() {
    run(
        r#"
        struct P { x: int }
        calls = 0;
        fn next() -> int {
            calls += 1;
            return calls;
        }
        fn label(n: int) -> str { return f"n={n}, calls={calls}"; }
        a = [5, 8, 11];
        s: str = f"{{{a[next()]}}} {next() + 3} {calls=} {calls == 2}";
        println(s, label(4));
        println(f'{P { x: 7 }.x} {f"nested {a.last()}"} { "}".len() }');
        println(f"\nπ\t{{x}} \"quoted\" {1 /* } */ + 2}");
        println(f"".len(), f"abc".len(), "ordinary {x}");
        print(f"{read<int>()}/{read<int>()}");
    "#,
        "8 3\n",
        "{8} 5 calls=2 true n=4, calls=2\n7 nested 11 1\n\nπ\t{x} \"quoted\" 3\n0 3 ordinary {x}\n8/3",
    );
}

#[test]
fn format_specifiers_cover_numeric_limits_and_unicode_text() {
    run(
        r##"
        x: i128 = -170141183460469231731687303715884105728;
        y: u64 = 18446744073709551615;
        println(f"{x} {y:#X} {255:#06x} {-12:05d} {7:08b} {8:#o}");
        println(f"{12345678:,} {42:+d} |{"é界👋":*^6.2s}| |{"hi":>4}|");
        println(f"{3.14159:.2f} {1.25e-1:.1%} {12.5:+08.2f} {1:.2f} {2.5:.2e}");
    "##,
        "",
        "-170141183460469231731687303715884105728 0XFFFFFFFFFFFFFFFF 0x00ff -0012 00000111 0o10\n12,345,678 +42 |**é界**| |  hi|\n3.14 12.5% +0012.50 1.00 2.50e+00\n",
    );
}

#[test]
fn binary64_input_math_promotions_and_conversions() {
    run(
        r#"
        fn half(x: float) -> float { return x / 2; }
        a, b = read<int, float>();
        xs = read<float>(2);
        v: float = a;
        v += .25;
        println(v, a/b, xs[0], xs[1], half(5), 5/2, 5.0/2);
        println(-3.75 as int, 2 as float, abs(-1.5), 1e-3, 2., 1_000.25, 2 < 2.5);
        x, y = scan("2.5,1.2e2", "{float},{float}");
        println(x, y, parse_float("-5.25"), floor(-1.1), round(2.7), ceil(1.1), sqrt(25));
        vs = [1, 2.5, 3];
        chmax(vs[0], 4);
        sort(vs);
        for i in 0..vs.len() { print(f"{vs[i]} "); }
        println(min(3, 1.5), max(1.5, 3));
    "#,
        "5 2.5 -1.25 +4e1\n",
        "5.25 2.0 -1.25 40.0 2.5 2 2.5\n-3 2.0 1.5 0.001 2.0 1000.25 true\n2.5 120.0 -5.25 -2.0 3.0 2.0 5.0\n2.5 3.0 4.0 1.5 3.0\n",
    );
}

#[test]
fn deep_recursion_and_formatted_strings() {
    run(
        r#"
        @deep
        fn countdown(n: int) -> str {
            if n == 0 { return "!"; }
            return f"{n}{countdown(n-1)}";
        }
        print(countdown(3));
    "#,
        "",
        "321!",
    );
}

#[test]
fn bad_fields_and_numeric_errors_are_rejected_in_the_frontend() {
    for src in [
        r#"println(f"{}");"#,
        r#"println(f"unclosed {1");"#,
        r#"println(f"unmatched }");"#,
        r#"println(f"{1:bogus}");"#,
        r#"println(f"{2.5:x}");"#,
        r#"println(f"{"abc":.2f}");"#,
        r#"println(f"{println(2)}");"#,
        r#"println(f"{"hi":.4000000000s}");"#,
        "x = 1e+;",
        "x = 1e999;",
        "x: int = 1.5;",
        "x = 1.5 & 2;",
        "x = [1,2];\nprintln(x[.5]);",
        "x = 1.2;\nx %= 2;",
    ] {
        assert!(sprint::check(src).is_err(), "accepted {src}");
    }
    let src = r#"println(f"π {missing + 2}");"#;
    let err = sprint::check(src).unwrap_err();
    assert_eq!(&src[err.span.start..err.span.end], "missing");
    let cpp = sprint::compile_to_cpp("println(42);").unwrap();
    assert!(!cpp.contains("SpFmt") && !cpp.contains("sp_float_text"));
}

#[test]
fn editor_resolves_names_inside_interpolations() {
    let src = "rate: float = .125;\nprintln(f\"rate {rate:.1%}\");";
    let doc = DocumentState::new(src.into(), 1);
    assert!(doc.diagnostics.is_empty(), "{:?}", doc.diagnostics);
    let pos = Position {
        line: 1,
        character: 17,
    };
    let edits = doc.rename(pos, "ratio").unwrap();
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[1].start.character, 16);
    assert!(doc.hover(pos).unwrap().0.contains("float"));
}

#[test]
fn invalid_input_and_out_of_range_casts_trap() {
    for (input, expected) in [
        ("123x", "invalid float input"),
        ("9.223372036854776e18", "float cast out of range"),
        ("NaN", "float cast out of range"),
    ] {
        let out = execute("println(read<float>() as int);", input);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains(expected),
            "{stderr}"
        );
    }
}
