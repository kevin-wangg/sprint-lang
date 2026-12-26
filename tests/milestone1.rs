use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn compile_and_run(src: &str, stdin_data: &str) -> (bool, String, String, String) {
    let cpp = sprint::compile_to_cpp(src).expect("Sprint compile failed");
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let cpp_path = dir.join(format!("sp_test_{}_{}.cpp", std::process::id(), id));
    let bin_path = dir.join(format!("sp_test_{}_{}.out", std::process::id(), id));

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
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin_data.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let _ = fs::remove_file(&bin_path);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        cpp,
    )
}

#[test]
fn array_sum_and_io() {
    let src = r#"
        n = read<int>();
        a = read<int>(n);
        ans = 0;
        for x in a {
            ans += x;
        }
        println(ans);
    "#;
    let (ok, stdout, stderr, cpp) = compile_and_run(src, "5\n10 -3 25 1000000000000 8\n");
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "1000000000040");
    // Tree-shaking checks: no unused i128 / str / tuple / mul helpers.
    assert!(!cpp.contains("read_i128"));
    assert!(!cpp.contains("sp_mul64"));
    assert!(!cpp.contains("#include <string>"));
    assert!(!cpp.contains("#include <tuple>"));
    assert!(
        cpp.len() < 4096,
        "emitted C++ too large: {} bytes",
        cpp.len()
    );
}

#[test]
fn scalar_types_u64_i128_bool() {
    let src = r#"
        // u64 wraps on overflow by design
        u: u64 = 18446744073709551615;
        u += 1;
        println(u);

        // i128 handles products that overflow 64-bit int
        a: i128 = 1000000000000000000;
        b: i128 = 1000000000000000000;
        println(a * b);

        // bool + comparisons + inclusive range
        total = 0;
        for i in 1..=10 {
            total += i;
        }
        println(total == 55);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout, "0\n1000000000000000000000000000000000000\ntrue\n");
}

#[test]
fn negative_index_traps_and_end_relative_works() {
    let ok_src = r#"
        a = [10, 20, 30, 40];
        println(a[^1], a[^2], a.last());
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(ok_src, "");
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout, "40 30 40\n");

    let neg_src = r#"
        a = [10, 20, 30];
        idx = -1;
        println(a[idx]);
    "#;
    let (ok, _, stderr, _) = compile_and_run(neg_src, "");
    assert!(!ok, "expected negative index to trap");
    assert!(stderr.contains("index out of bounds"), "stderr: {}", stderr);
}

#[test]
fn checked_overflow_traps_and_unchecked_allows_hot_loop() {
    let trap_src = r#"
        x = 9223372036854775807;
        y = x + 1;
        println(y);
    "#;
    let (ok, _, stderr, _) = compile_and_run(trap_src, "");
    assert!(!ok, "expected int overflow to trap");
    assert!(stderr.contains("int overflow"), "stderr: {}", stderr);

    let unchecked_src = r#"
        a = [1, 2, 3, 4, 5];
        s = 0;
        @unchecked {
            for i in 0..a.len() {
                s += a[i];
            }
        }
        println(s);
    "#;
    let (ok, stdout, stderr, cpp) = compile_and_run(unchecked_src, "");
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "15");
    // Unchecked block should not require checked add or checked index helpers.
    assert!(!cpp.contains("sp_add64"));
    assert!(!cpp.contains("sp_at("));
}

#[test]
fn independent_nested_arrays_and_pass_by_reference() {
    let src = r#"
        fn bump(mut v: [int]) {
            v[0] += 10;
        }

        g = [[0; 3]; 3];
        g[0][1] = 42;
        println(g[0][1], g[1][1], g[2][1]);

        a = [1, 2, 3];
        tmp = a.copy();
        bump(mut tmp);
        println(a[0]);
        bump(mut a);
        println(a[0]);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout, "42 0 0\n1\n11\n");
}

#[test]
fn tuple_unpack_recursion_and_generic_disambiguation() {
    let src = r#"
        fn gcd(a: int, b: int) -> int {
            if b == 0 {
                return a;
            }
            return gcd(b, a % b);
        }

        n, m = read<int, int>();
        less = n < m;
        println(gcd(n, m), less);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "48 180\n");
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout, "12 true\n");
}

#[test]
fn immutable_val_rejected_at_compile_time() {
    let src = r#"
        val x = 10;
        x = 20;
    "#;
    let err = sprint::compile_to_cpp(src).unwrap_err();
    assert!(err.message.contains("immutable"), "got: {}", err.message);
}

#[test]
fn methods_require_parentheses() {
    for src in [
        "a = [1, 2];\nprint(a.len);",
        "a = [1, 2];\nprint(a.last);",
        "a = [1, 2];\nx = a.pop;",
        "m = HashMap.new<int, int>();\nprint(m.len);",
    ] {
        let err = sprint::compile_to_cpp(src).unwrap_err();
        assert!(
            err.message.contains("parentheses"),
            "expected parentheses error for `{src}`, got: {}",
            err.message
        );
    }
}

#[test]
fn names_and_initializers_use_the_correct_scope() {
    let src = r#"
        fn inc(x: int) -> int {
            val x = x + 1;
            return x;
        }
        class = 4;
        u_class = 9;
        EOF = 17;
        _x = -2;
        println(class, u_class, EOF, abs(_x), inc(6));
        i = 4;
        sum = 0;
        for i in 0..i { sum += i; }
        for i in i..i+2 { sum += i; }
        if true {
            val i = i + 3;
            println(i);
        }
        println(sum, i);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "4 9 17 2 7\n7\n15 4\n");
}

#[test]
fn temporary_array_methods_and_compound_targets_evaluate_once() {
    let src = r#"
        calls = 0;
        fn next() -> int {
            calls += 1;
            return 0;
        }
        struct Item { value: int }
        items = [Item { value: 2 }];
        items[next()].value += 3;
        println(items[0].value, calls);
        println(read<int>(3).last(), [4, 5].pop(), [6, 7].copy(1, 2)[0]);
        rows = [[1, 2], [3, 4]];
        @unchecked {
            println(rows[next()].pop(), rows[next()].copy(0, 1)[0]);
        }
        println(calls, rows[0].len());
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "8 9 10\n");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "5 1\n10 5 7\n2 1\n3 1\n");
}

#[test]
fn fixed_arrays_validate_lengths_and_accept_matching_literals() {
    let src = r#"
        a: [int; 3] = [1, 2, 3];
        b: [bool; 2] = [true, false];
        c: [int; 0] = [];
        println(a.last(), b[0], b.last(), c.empty());
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "3 true false true\n");
    for src in [
        "a: [int; 3] = [1, 2];",
        "a: [int; 3] = [0; unknown];",
        "a: [int; 3] = [0; 18446744073709551619];",
        "a: [int; 18446744073709551619] = [0; 3];",
    ] {
        assert!(sprint::check(src).is_err(), "{src}");
    }
}

#[test]
fn nonvoid_functions_cannot_fall_through() {
    for src in [
        "fn missing() -> int {}",
        "fn maybe(x: int) -> int { if x > 0 { return x; } }",
        "fn f() -> int { while true { break; } }",
        "fn outer() { fn inner() -> int {} }",
        "fn id<T>(x: T) -> T {}\nprint(id<int>(1));",
    ] {
        let err = sprint::check(src).unwrap_err();
        assert!(err.message.contains("without returning"), "{src}: {err}");
    }
    sprint::check("fn f(x: bool) -> int { if x {return 1;} else {return 0;} }").unwrap();
    sprint::check("fn f() -> int { while true { while true { break; } return 1; } }").unwrap();
    let err = sprint::check("fn dup<T>(x:T, x:T) -> T { return x; }").unwrap_err();
    assert!(err.message.contains("duplicate parameter"));
}

#[test]
fn negative_array_counts_trap_before_allocation() {
    for src in ["a = read<int>(-1);", "a = [3; -1];", "a = [[1]; -1];"] {
        let (ok, _, stderr, _) = compile_and_run(src, "");
        assert!(
            !ok && stderr.contains("negative array length"),
            "{src}: {stderr}"
        );
    }
}

#[test]
fn iterating_a_row_of_a_temporary_matrix_keeps_it_alive() {
    let src = r#"
        fn rows() -> [[int]] { return [[1, 2], [3, 4]]; }
        total = 0;
        for x in rows()[0] { total += x; }
        for x in rows()[^1] { total += x; }
        for x in rows().last() { total += x; }
        @unchecked {
            for x in rows()[0] { total += x; }
            for x in rows()[^1] { total += x; }
            for x in rows().last() { total += x; }
        }
        println(total);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "34\n");
}

#[test]
fn if_else_expressions() {
    let src = r#"
        fn sign(x: int) -> int {
            return if x > 0 { 1 } else if x < 0 { -1 } else { 0 };
        }
        a = if 3 > 2 { 10 } else { 20 };
        b = if false {
            tmp = 5;
            tmp * 2
        } else {
            tmp = 7;
            tmp + 4
        };
        opt: int? = 42;
        c = if opt != null { opt + 1 } else { -1 };
        opt2: int? = if true { 9 } else { null };
        d = if true { 1 } else { 2.5 };
        // Statement-position if without else still works unchanged.
        flag = 0;
        if a == 10 {
            flag = 1;
        }
        println(a, b, sign(-5), sign(0), sign(9), c, opt2 ?? -1, d, flag);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "10 11 -1 0 1 43 9 1.0 1\n");

    for bad in [
        "x = if true { 1 };",
        "x = if true { } else { 1 };",
        "x = if true { y = 1; } else { 2 };",
        "x = if true { 1 } else { \"hi\" };",
        "x = if 123 { 1 } else { 2 };",
    ] {
        assert!(sprint::check(bad).is_err(), "expected error for: {bad}");
    }
}

#[test]
fn discard_wildcard() {
    let src = r#"
        fn ignore_both(_: int, _: str) -> int { return 7; }
        fn generic_ignore<T>(_: T, x: T, _: T) -> T { return x; }

        _ = 42;
        _ = "different type is fine";
        val _ = 3.14;
        _: int = 99;

        _, mid, _ = (1, "ok", true);
        val _, _ = (10, 20);

        count = 0;
        for _ in 0..3 {
            for _ in [1, 2] {
                count += 1;
            }
        }
        for _ in "ab" {
            count += 1;
        }
        println(ignore_both(1, "a"), generic_ignore(1, 2, 3), mid, count);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "7 2 ok 8\n");

    for bad in [
        "x = _;",
        "_ = 1;\nprintln(_);",
        "_ += 1;",
        "for _ in 0..3 { println(_); }",
        "fn f(_: int) -> int { return _; }",
    ] {
        assert!(sprint::check(bad).is_err(), "expected error for: {bad}");
    }
}

#[test]
fn inline_lambdas_and_custom_sort() {
    let src = r#"
        struct Frac { p: int, q: int }

        fn apply(x: int, f: fn(int) -> int) -> int {
            return f(x);
        }

        fn cmp_desc(a: int, b: int) -> bool {
            return a > b;
        }

        // 1. Custom sort with inline lambda (inferred param types)
        nums = [3, 1, 4, 1, 5, 9];
        nums.sort(|a, b| a > b);

        // 2. Custom sort on structs with non-key comparator
        fracs = [Frac { p: 1, q: 2 }, Frac { p: 1, q: 3 }, Frac { p: 2, q: 3 }];
        fracs.sort(|a, b| a.p * b.q < b.p * a.q);

        // 3. Named function passed as comparator, plus 0-arg method sort
        nums2 = [2, 8, 5];
        nums2.sort(cmp_desc);
        nums3 = [5, 2, 7];
        nums3.sort();

        // 4. Lambda with capture, block body, 0-arg, and higher-order call
        offset = 10;
        add_off = |x: int| x + offset;
        zero = || 42;
        r1 = apply(5, |x| x * 2);
        r2 = apply(5, |x| {
            t = x + offset;
            t * 3
        });

        // 5. first_true / last_true with inline lambda
        ft = first_true(0, 100, |x| x * x >= 50);
        lt = last_true(0, 100, |x| x * x <= 50);

        // 6. Vec .count(), .filter(), .map(), .min(), .max() and chaining
        base = [1, 2, 3, 2, 4, 5];
        c_val = base.count(2);
        c_pred = base.count(|x| x >= 3);
        evens = base.filter(|x| x % 2 == 0);
        labels = evens.map(|x| f"v{x}");
        flags = base.map(|x| x > 2);
        chained = base.filter(|x| x > 1).map(|x| x * 10).count(|x| x >= 30);
        mn = base.min();
        mx = base.max();

        println(
            nums[0], nums[5],
            fracs[0].p, fracs[0].q, fracs[2].p, fracs[2].q,
            nums2[0], nums2[2], nums3[0],
            add_off(7), zero(), r1, r2, ft, lt,
            c_val, c_pred, evens.len(), labels[0], labels[2], flags.count(true), chained, mn, mx
        );
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "9 1 1 3 2 3 8 2 2 17 42 10 45 8 7 2 3 3 v2 v4 3 3 1 5\n");

    // Empty vec min/max traps cleanly
    let (ok_empty, _, stderr_empty, _) = compile_and_run("a = Vec.new<int>();\nprintln(a.min());", "");
    assert!(!ok_empty);
    assert!(stderr_empty.contains("min on empty array"), "{stderr_empty}");
    assert!(sprint::check("a = Vec<int>.new();").is_err());

    for bad in [
        "f = |x| x + 1;",
        "a = [1, 2];\nsort(a, |x, y| x < y);",
        "a = [1, 2];\na.sort(|x, y| x + y);",
        "a = [1, 2];\na.sort(|x| x > 0);",
        "a = [1, 2];\na.filter(|x| x + 1);",
        "a = [1, 2];\na.count(|x| x + 1);",
        "a = [1, 2];\na.map(|x| { println(x); });",
        "first_true(0, 10, |x| x + 1);",
    ] {
        assert!(sprint::check(bad).is_err(), "expected error for: {bad}");
    }
}

#[test]
fn semicolons_required_and_multiline_expressions_work() {
    // Missing semicolons after statements must be rejected.
    for bad in [
        "x = 1",
        "x = 1\ny = 2;",
        "val x = 1",
        "a, b = (1, 2)",
        "fn f() -> int { return 1 }",
        "for i in 0..3 { break }",
        "for i in 0..3 { continue }",
        "assert(true)",
        "println(1)",
    ] {
        let err = sprint::check(bad).unwrap_err();
        assert!(
            err.message.contains("';'"),
            "expected missing ';' error for `{bad}`, got: {}",
            err.message
        );
    }

    // Multi-line expressions and multi-line method chains work cleanly.
    let src = r#"
        a = 10;
        b = 20;
        c = a
            + b
            * 2;
        nums = [1, 2, 3, 4, 5];
        chained = nums
            .filter(|x| x > 1)
            .map(|x| x * 10)
            .count(|x| x >= 30);
        println(c, chained);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "50 3\n");
}

#[test]
fn implicit_tail_returns_in_functions() {
    let src = r#"
        struct Vec2 { x: int, y: int }
        fn Vec2.norm2(self: *Vec2) -> int {
            self.x * self.x + self.y * self.y
        }

        fn add(a: int, b: int) -> int { a + b }
        fn id<T>(x: T) -> T { x }
        fn greet() { println("hi") }

        fn outer(k: int) -> int {
            fn inner(x: int) -> int {
                t = x + k;
                t * 2
            }
            inner(5)
        }

        @memo
        fn fib(n: int) -> int {
            if n <= 1 { return n; }
            fib(n - 1) + fib(n - 2)
        }

        p = Vec2 { x: 3, y: 4 };
        greet();
        println(add(2, 3), id(42), p.norm2(), outer(10), fib(10));
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "hi\n5 42 25 30 55\n");

    for bad in [
        "fn f() -> int { 1; }",
        "fn f() { 42 }",
        "fn f() -> int { \"hi\" }",
    ] {
        assert!(sprint::check(bad).is_err(), "expected error for: {bad}");
    }
}

#[test]
fn for_loop_tuple_destructuring() {
    let src = r#"
        edges = [(1, 10), (2, 20), (3, 30)];
        s1 = 0;
        for u, w in edges {
            s1 += u * w;
        }
        s2 = 0;
        for (u, w) in edges {
            s2 += w;
        }
        triples = [(1, "a", 5), (2, "b", 7)];
        s3 = 0;
        for _, _, z in triples {
            s3 += z;
        }
        println(s1, s2, s3);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run(src, "");
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "140 60 12\n");

    for bad in [
        "for a, b in 0..5 {}",
        "for a, b in [1, 2, 3] {}",
        "for a, b, c in [(1, 2)] {}",
        "for a, a in [(1, 2)] {}",
        "a = [(1, 2)];\nfor x, y in mut a {}",
    ] {
        assert!(sprint::check(bad).is_err(), "expected error for: {bad}");
    }
}
