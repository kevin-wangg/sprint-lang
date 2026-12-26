use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn compile_and_run(src: &str) -> (bool, String, String) {
    let cpp = sprint::compile_to_cpp(src).expect("Sprint compile failed");
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let cpp_path = dir.join(format!("sp_print_{}_{}.cpp", std::process::id(), id));
    let bin_path = dir.join(format!("sp_print_{}_{}.out", std::process::id(), id));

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
    let out = Command::new(&bin_path).output().unwrap();
    let _ = fs::remove_file(&bin_path);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn run(src: &str, expected: &str) {
    let (ok, stdout, stderr) = compile_and_run(src);
    assert!(ok, "stderr: {stderr}");
    assert_eq!(stdout, expected);
}

#[test]
fn prints_dynamic_and_fixed_vectors_recursively() {
    run(
        r#"
        empty = Vec.new<int>();
        values = [1, 2, 3];
        nested = [[1, 2], [], [3]];
        fixed: [int; 3] = [4, 5, 6];
        words = ["a", "line\nbreak"];
        letters = "aé".chars();
        pairs = [(1, "x"), (2, "y")];
        wide = [-170141183460469231731687303715884105728, 170141183460469231731687303715884105727];
        unsigned: [u64; 2] = [0, 18446744073709551615];
        println(values);
        println(empty, nested, fixed);
        println(words);
        println(letters);
        println(pairs);
        println(wide);
        println(unsigned);
        print([true, false]);
        print([2.0, 3.25]);
        println();
    "#,
        "[1, 2, 3]\n[] [[1, 2], [], [3]] [4, 5, 6]\n[\"a\", \"line\\nbreak\"]\n['a', 'é']\n[(1, \"x\"), (2, \"y\")]\n[-170141183460469231731687303715884105728, 170141183460469231731687303715884105727]\n[0, 18446744073709551615]\n[true, false][2.0, 3.25]\n",
    );
}

#[test]
fn prints_ordered_and_hash_maps_and_sets_deterministically() {
    run(
        r#"
        om = OrderedMap.new<int, str>();
        om[10] = "ten";
        om[2] = "two";
        println(om);

        hm = HashMap.new<str, [int]>();
        hm["b"] = [2];
        hm["a"] = [1, 2];
        println(hm);

        hs = HashSet.new<int>();
        hs.insert(10);
        hs.insert(2);
        hs.insert(1);
        println(hs);

        os = OrderedSet.new<int>();
        os.insert(10);
        os.insert(2);
        os.insert(1);
        println(os);

        words = HashSet.new<str>();
        words.insert("z");
        words.insert("a");
        println(words);
        println(HashMap.new<int, int>(), OrderedMap.new<int, int>(), HashSet.new<int>(), OrderedSet.new<int>());
    "#,
        "{2: \"two\", 10: \"ten\"}\n{\"a\": [1, 2], \"b\": [2]}\n{1, 2, 10}\n{1, 2, 10}\n{\"a\", \"z\"}\n{} {} {} {}\n",
    );
}

#[test]
fn prints_nested_contest_values_and_formats_containers() {
    run(
        r#"
        mods = [ModInt.new(4, 5), ModInt.new(2, 5)];
        bigs = [bigint.new("12"), bigint.new("-345678901234567890")];
        println(mods);
        println(bigs);
        values = [1, 2];
        counts = OrderedMap.new<str, int>();
        counts["two"] = 2;
        flags = OrderedSet.new<char>();
        flags.insert('b');
        flags.insert('a');
        grouped = OrderedMap.new<str, HashSet<int>>();
        group = HashSet.new<int>();
        group.insert(3);
        group.insert(1);
        grouped["x"] = move group;
        println(f"values={values} counts={counts} flags={flags}");
        println(grouped);
        println(f"[{values:_^9}]");
        print(values, counts, flags);
        println();
    "#,
        "[4, 2]\n[12, -345678901234567890]\nvalues=[1, 2] counts={\"two\": 2} flags={'a', 'b'}\n{\"x\": {1, 3}}\n[_[1, 2]__]\n[1, 2] {\"two\": 2} {'a', 'b'}\n",
    );
}

#[test]
fn builds_container_f_strings_without_stdout() {
    run("values = [2.0, 3.25];\ntext: str = f\"{values}\";\n", "");
}

#[test]
fn rejects_containers_with_unprintable_elements() {
    for src in [
        "struct P { x: int }\nxs = [P { x: 1 }];\nprintln(xs);",
        "struct P { x: int }\nm = HashMap.new<P, int>();\nprintln(m);",
    ] {
        let err = sprint::compile_to_cpp(src).expect_err(src);
        assert!(
            err.to_string().contains("cannot print value of type"),
            "{err}"
        );
    }
}
