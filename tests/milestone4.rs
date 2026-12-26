use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static M4_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn compile_and_run_flags(
    src: &str,
    stdin_data: &str,
    extra_flags: &[&str],
) -> (bool, String, String, String) {
    let cpp = sprint::compile_to_cpp(src).expect("Sprint compile failed");
    let id = M4_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let cpp_path = dir.join(format!("sp_m4_{}_{}.cpp", std::process::id(), id));
    let bin_path = dir.join(format!("sp_m4_{}_{}.out", std::process::id(), id));

    fs::write(&cpp_path, &cpp).unwrap();
    let mut cc = Command::new("clang++");
    cc.args(["-std=c++20", "-O0"]);
    for fl in extra_flags {
        cc.arg(fl);
    }
    cc.arg(&cpp_path).arg("-o").arg(&bin_path);
    let out_cc = cc.output().expect("failed to run clang++");
    let _ = fs::remove_file(&cpp_path);
    assert!(
        out_cc.status.success(),
        "C++ compile failed:\n{}\n--- generated C++ ---\n{}",
        String::from_utf8_lossy(&out_cc.stderr),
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
fn stress_passing_and_shrinking_counterexample() {
    // 1. Correct Kadane vs brute passes 1000 random tests.
    let ok_src = fs::read_to_string("examples/stress_demo.sp").unwrap();
    let (ok, _, err, _) = compile_and_run_flags(&ok_src, "", &["-DSP_SEED=42"]);
    assert!(ok, "stderr: {}", err);

    // 2. Buggy Kadane (initializes best = 0, wrong on all-negative arrays) fails and shrinks to [-1]!
    let buggy_src = r#"
        fn fast(a: [int]) -> int {
            best = 0;
            cur = 0;
            for i in 0..a.len() {
                cur = max(a[i], cur + a[i]);
                chmax(best, cur);
            }
            return best;
        }

        fn brute(a: [int]) -> int {
            best = a[0];
            for i in 0..a.len() {
                s = 0;
                for j in i..a.len() {
                    s += a[j];
                    chmax(best, s);
                }
            }
            return best;
        }

        stress 2000 {
            a = random_array(random(1..20), -100..100);
            assert fast(a.copy()) == brute(a.copy());
        }
    "#;
    let (ok1, _, err1, _) = compile_and_run_flags(buggy_src, "", &["-DSP_SEED=7"]);
    assert!(!ok1, "expected buggy algorithm to fail stress test");
    assert!(err1.contains("[stress] failure"), "err: {}", err1);
    assert!(err1.contains("lhs = 0"), "expected lhs=0, got: {}", err1);
    assert!(
        err1.contains("rhs = -1"),
        "expected shrunk rhs=-1, got: {}",
        err1
    );
    assert!(
        err1.contains("[-1]"),
        "expected shrunk array [-1], got: {}",
        err1
    );

    // Reproducibility: same seed yields identical report.
    let (ok2, _, err2, _) = compile_and_run_flags(buggy_src, "", &["-DSP_SEED=7"]);
    assert!(!ok2);
    assert_eq!(err1, err2);
}

#[test]
fn memo_dense_and_hash_and_effective_immutability() {
    // 1. Dense @memo knapsack
    let knap = fs::read_to_string("examples/knapsack_memo.sp").unwrap();
    let (ok, out, err, _) = compile_and_run_flags(&knap, "4 7\n1 3 4 5\n1 4 5 7\n", &[]);
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "9");

    // 2. Hash @memo Fibonacci(60)
    let fib_src = r#"
        @memo
        fn fib(n: int) -> int {
            if n <= 1 { return n; }
            return fib(n - 1) + fib(n - 2);
        }
        println(fib(60));
    "#;
    let (ok, out, err, _) = compile_and_run_flags(fib_src, "", &[]);
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "1548008755920");

    // 3. Mutating a captured variable inside @memo is rejected at compile time.
    let bad_inside = r#"
        k = 1;
        @memo
        fn f(x: int) -> int {
            k += 1;
            return x + k;
        }
        println(f(5));
    "#;
    let e1 = sprint::compile_to_cpp(bad_inside).unwrap_err();
    assert!(
        e1.message.contains("mutates captured variable 'k'"),
        "got: {}",
        e1.message
    );

    // 4. Mutating a captured array after @memo declaration without .clear() is rejected!
    let bad_after = r#"
        a = [1, 2, 3];
        @memo(4)
        fn f(i: int) -> int {
            return a[i];
        }
        x = f(0);
        a[0] = 99;
        y = f(0);
        println(x, y);
    "#;
    let e2 = sprint::compile_to_cpp(bad_after).unwrap_err();
    assert!(
        e2.message.contains("was mutated after declaration"),
        "got: {}",
        e2.message
    );

    // 5. Calling dp.clear() after mutation is allowed and produces updated answer!
    let ok_clear = r#"
        a = [1, 2, 3];
        @memo(4)
        fn f(i: int) -> int {
            return a[i];
        }
        x = f(0);
        a[0] = 99;
        f.clear();
        y = f(0);
        println(x, y);
    "#;
    let (ok, out, err, _) = compile_and_run_flags(ok_clear, "", &[]);
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "1 99");
}

#[test]
fn aoc_parsing_scan_blocks_split_and_debug() {
    let src = r#"
        bs = blocks();
        total = 0;
        for blk in bs {
            ax, ay = scan(blk[0], "Button A: X+{int}, Y+{int}");
            bx, by = scan(blk[1], "Button B: X+{int}, Y+{int}");
            parts = blk[2].trim().split(",");
            bonus = parse_int(parts[0]) + parse_int(parts[1]);
            total += ax + ay + bx + by + bonus;
            debug(ax, bonus);
        }
        println(total);
    "#;
    let input = "Button A: X+94, Y+34\nButton B: X+22, Y+67\n  10,20  \n\nButton A: X+1, Y+2\nButton B: X+3, Y+4\n5,6\n";
    let (ok, out, err, _) = compile_and_run_flags(src, input, &[]);
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "268");
    assert!(
        err.contains("[debug] ax = 94, bonus = 30"),
        "stderr: {}",
        err
    );

    // Under -DSP_SUBMISSION, debug(...) produces zero stderr output.
    let (ok_sub, out_sub, err_sub, _) = compile_and_run_flags(src, input, &["-DSP_SUBMISSION"]);
    assert!(ok_sub, "stderr: {}", err_sub);
    assert_eq!(out_sub.trim(), "268");
    assert!(
        err_sub.is_empty(),
        "expected empty stderr in submission mode, got: {}",
        err_sub
    );
}
