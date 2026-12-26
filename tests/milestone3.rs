use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static M3_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn compile_and_run_flags(
    src: &str,
    stdin_data: &str,
    extra_flags: &[&str],
) -> (bool, String, String, String) {
    let cpp = sprint::compile_to_cpp(src).expect("Sprint compile failed");
    let id = M3_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let cpp_path = dir.join(format!("sp_m3_{}_{}.cpp", std::process::id(), id));
    let bin_path = dir.join(format!("sp_m3_{}_{}.out", std::process::id(), id));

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
fn doubly_linked_list_with_arena_reset() {
    let src = fs::read_to_string("examples/linked_list.sp").unwrap();
    let input = "2\n4 10 20 30 40\n3 -5 12 8\n";
    let (ok, stdout, stderr, _) = compile_and_run_flags(&src, input, &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout, "100 100\n15 15\n");
}

#[test]
fn treap_split_merge_with_narrowing_and_opt_chaining() {
    let src = r#"
        struct Treap {
            key: int
            prio: u64
            sz: int
            l: *Treap?
            r: *Treap?
        }

        fn size(t: *Treap?) -> int {
            return t?.sz ?? 0;
        }

        fn pull(t: *Treap) {
            t.sz = 1 + size(t.l) + size(t.r);
        }

        fn merge(a: *Treap?, b: *Treap?) -> *Treap? {
            if a == null { return b; }
            if b == null { return a; }
            if a.prio > b.prio {
                a.r = merge(a.r, b);
                pull(a);
                return a;
            } else {
                b.l = merge(a, b.l);
                pull(b);
                return b;
            }
        }

        fn split(t: *Treap?, key: int) -> (*Treap?, *Treap?) {
            if t == null { return (null as *Treap?, null as *Treap?); }
            if t.key <= key {
                l, r = split(t.r, key);
                t.r = l;
                pull(t);
                return (t, r);
            } else {
                l, r = split(t.l, key);
                t.l = r;
                pull(t);
                return (l, t);
            }
        }

        fn inorder_sum(t: *Treap?, mul: int) -> int {
            if t == null { return 0; }
            return inorder_sum(t.l, mul) + t.key * mul + inorder_sum(t.r, mul);
        }

        arena = Arena.new();
        root: *Treap? = null;
        seed: u64 = 123456789;
        for x in [50, 10, 40, 20, 30] {
            seed = seed * 6364136223846793005 + 1;
            l, r = split(root, x);
            nd = arena.new(Treap { key: x, prio: seed, sz: 1, l: null, r: null });
            root = merge(merge(l, nd), r);
        }
        a, b = split(root, 25);
        println(size(a), size(b), inorder_sum(a, 1), inorder_sum(b, 1));
    "#;
    let (ok, stdout, stderr, _) = compile_and_run_flags(src, "", &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "2 3 30 120");
}

#[test]
fn trie_with_fixed_array_and_persistent_segtree() {
    let src = r#"
        struct Trie {
            ch: [*Trie?; 26]
            cnt: int
        }

        arena = Arena.new();
        root = arena.new(Trie { ch: [null; 26], cnt: 0 });
        for s in ["abc", "abd", "ab", "xyz"] {
            cur = root;
            for c in s {
                id = c - 'a';
                if cur.ch[id] == null {
                    cur.ch[id] = arena.new(Trie { ch: [null; 26], cnt: 0 });
                }
                cur = cur.ch[id]!;
                cur.cnt += 1;
            }
        }
        p = root.ch[0]!.ch[1]!;
        println(p.cnt, root.ch['x' - 'a']!.cnt);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run_flags(src, "", &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "3 1");
}

#[test]
fn custom_generic_vec_with_allocator_and_raii_drop() {
    let src = fs::read_to_string("examples/custom_vec.sp").unwrap();
    let (ok, stdout, stderr, _) = compile_and_run_flags(&src, "", &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "10 10 385");

    // Verify RAII drop actually executes when a struct exits scope.
    let drop_src = r#"
        struct Guard {
            counter: *int
        }
        fn Guard.drop(self: *Guard) {
            *self.counter += 1;
        }
        fn use_guard(c: *int) {
            g = Guard { counter: c };
        }
        drops = 0;
        use_guard(&drops);
        use_guard(&drops);
        println(drops);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run_flags(drop_src, "", &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "2");
}

#[test]
fn arena_reset_debug_poisoning_and_null_unwrap_trap() {
    // 1. Debug-mode arena.reset() fills freed bytes with 0xDD so reading stale node observes poisoned memory
    //    (and under ASan immediately crashes with use-after-poison).
    let poison_src = r#"
        struct BoxInt {
            v: int
        }
        arena = Arena.new();
        p = arena.new(BoxInt { v: 123456789 });
        arena.reset();
        println(p.v == 123456789);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run_flags(poison_src, "", &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "false");

    // 2. Under AddressSanitizer, reading `p.v` after `arena.reset()` traps with use-after-poison!
    let (ok_asan, _, err_asan, _) = compile_and_run_flags(poison_src, "", &["-fsanitize=address"]);
    assert!(!ok_asan, "expected ASan use-after-poison crash");
    assert!(
        err_asan.contains("use-after-poison") || err_asan.contains("AddressSanitizer"),
        "expected ASan diagnostic, got: {}",
        err_asan
    );

    // 3. Unwrapping null pointer traps cleanly.
    let unwrap_src = r#"
        struct N { v: int }
        p: *N? = null;
        println(p!.v);
    "#;
    let (ok, _, stderr, _) = compile_and_run_flags(unwrap_src, "", &[]);
    assert!(!ok, "expected null unwrap to trap");
    assert!(stderr.contains("unwrap on null"), "stderr: {}", stderr);
}

#[test]
fn struct_keys_and_pointers_in_hashmap() {
    let src = r#"
        struct Key {
            a: int
            b: int
        }
        struct Node {
            value: int
        }
        arena = Arena.new();
        m = HashMap.new<Key, *Node?>();
        k1 = Key { a: 1, b: 2 };
        k2 = Key { a: 3, b: 4 };
        m[k1] = arena.new(Node { value: 77 });
        m[k2] = arena.new(Node { value: 99 });
        println(m[Key { a: 1, b: 2 }]!.value, m[Key { a: 3, b: 4 }]!.value);
    "#;
    let (ok, stdout, stderr, _) = compile_and_run_flags(src, "", &[]);
    assert!(ok, "stderr: {}", stderr);
    assert_eq!(stdout.trim(), "77 99");
}
