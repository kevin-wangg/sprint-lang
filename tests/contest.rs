use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn run(src: &str, expected: &str) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("sprint-contest-{}-{id}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("test.sp");
    fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sprint"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    if let Some(message) = expected.strip_prefix("trap:") {
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(message),
            "{out:?}"
        );
    } else {
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
    }
}

#[test]
fn range_sums_connectivity_and_bits() {
    run(
        r#"
        d = DSU.new(6);
        d.unite(1,2);
        d.unite(3,2);
        println(d.same(1,3), d.unite(2,1), d.components(), d.size(3));
        f = Fenwick.new(5);
        t = SegTree.new([0,1,2,3,4]);
        for i in 0..5 { f.add(i,i); }
        f.add(2,-7);
        t.set(2,-5);
        println(f.sum(1,4), t.sum(1,4), t.sum(0,5), f.prefix(5), t.sum(5,5));
        b = BitSet.new(129);
        b.set(64);
        b.set(128);
        b.flip(63);
        b.set(64,false);
        println(b.len(), b.get(63), b.get(64), b.count());
    "#,
        "true false 4 3\n-1 -1 3 3 0\n129 true false 2\n",
    );
}

#[test]
fn heap_deque_ordered_and_hash_collections() {
    run(
        r#"
        lo = MinHeap.new<int>();
        hi = MaxHeap.new<int>();
        q = Deque.new<int>();
        for x in [2,3,1] {
            lo.push(x);
            hi.push(x);
            q.push_front(x);
        }
        println(lo.pop(), hi.top(), q.pop_back(), q.front(), lo.len());
        counts = HashMap.new<int,int>();
        s = HashSet.new<int>();
        for i in 0..5000 {
            counts[i] += i;
            s.insert(i);
        }
        for i in 0..2500 {
            counts.remove(i*2);
            s.remove(i*2);
        }
        total = 0;
        for i in 0..5000 {
            if s.contains(i) { total += counts[i]; }
        }
        println(total, s.len(), counts.len(), counts.get(2,-1));
        words = OrderedMap.new<str,int>();
        words["hi"] += 3;
        os = OrderedSet.new<int>();
        os.insert(10);
        os.insert(3);
        println(words["hi"], os.first(), os.last());
    "#,
        "1 3 2 1 2\n6250000 2500 2500 -1\n3 3 10\n",
    );
}

#[test]
fn structural_keys_and_vec_constructor() {
    run(
        r#"
        struct Grid {
            rows: int
            cols: int
            data: Vec<int>
        }
        v = Vec.new<int>();
        v.push(10);
        v.push(20);
        g = Grid { rows: 2, cols: 3, data: Vec.new<int>(0, 6) };
        g.data[1] = 9;
        p = Pos.new(0,0);
        s = HashSet.new<Pos>();
        s.insert(p);
        println(v.len(), g.rows, g.data[1], s.contains(Pos.new(0,0)), s.contains(Pos.new(1,1)));
        m = HashMap.new<(int,int),int>();
        m[(2,5)] += 9;
        println(m[(2,5)]);
    "#,
        "2 2 9 true false\n9\n",
    );
}

#[test]
fn checked_collections() {
    for source in [
        "x = DSU.new(-1);\nx.find(false);",
        "val q = Deque.new<int>();\nq.push_front(1);",
        "m = HashMap.new<int>();",
        "f = Fenwick.new(1);\nf.add(0);",
    ] {
        assert!(sprint::check(source).is_err(), "{source}");
    }
    run(
        "b = BitSet.new(65);\nb.flip(65);",
        "trap:BitSet index out of bounds",
    );
    let cpp = sprint::compile_to_cpp("d = DSU.new(1);").unwrap();
    assert!(cpp.contains("SpDSU") && !cpp.contains("SpHashMap"));
}

#[test]
fn math_search_strings() {
    run(
        r#"
        println(pow(2,10), pow_mod(-3,3,10), gcd(-12,18), lcm(6,8));
        println(floor_div(-7,3), ceil_div(-7,3), floor_div(7,-3), ceil_div(7,-3));
        mask: u64 = 18446744073709551615;
        println(popcount(mask), clz(1), ctz(0));
        limit = 19;
        fn enough(i: int) -> bool { return i >= limit; }
        fn small(i: int) -> bool { return i*i <= 50; }
        println(first_true(0,30,enough), last_true(0,10,small), first_true(0,3,enough));
        p = prefix_function("ababa");
        z = z_function("abcab");
        h = kmp("aaaa","aa");
        println(p.last(), z[3], h.len(), h.last());
        chars = "éa🌍".chars();
        println(chars.len(), chars[0], chars[2]);
    "#,
        "1024 3 6 24\n-3 -2 -3 -2\n64 63 64\n19 7 3\n3 2 3 2\n3 é 🌍\n",
    );
}

#[test]
fn dynamic_modular_arithmetic() {
    run(
        r#"
        x = ModInt.new(-2, 7);
        y = ModInt.new(4, 7);
        println(x, x + y, x - y, x * y, x / y, x.pow(0), y.inv());
        x *= y;
        println(x.value(), x.mod());
        z = ModInt.new(4294967294, 4294967295);
        println(z * z);
    "#,
        "5 2 1 6 3 1 2\n6 7\n1\n",
    );
    run(
        "println(ModInt.new(6,12).inv());",
        "trap:modular inverse does not exist",
    );
}

#[test]
fn large_signed_values() {
    run(
        r#"
        a = bigint.new("-12345678912345678901234567890123456789");
        b = bigint.new("11111111111111111111");
        println((a*b)/b, a%b, a/b, a<b);
        f = bigint.new(1);
        for i in 1..=50 { f *= bigint.new(i); }
        println(f, f/bigint.new(50) == f/bigint.new(25)/bigint.new(2));
        println(bigint.new("-0000"), bigint.new("00012000") - bigint.new(11999));
    "#,
        "-12345678912345678901234567890123456789 -1358024679246913578 -1111111102111111101 true\n30414093201713378043612608166064768844377641568960512000000000000 true\n0 1\n",
    );
}

#[test]
fn static_modulus_and_sorted_search() {
    run(
        r#"
        fn square(x: mod<998244353>) -> mod<998244353> { return x*x; }
        x = mod.new<998244353>(-7);
        y = square(x);
        println(y, y/x, x.pow(0), x*x.inv());
        a = [5,3,4,4,4,7];
        sort(a);
        println(lower_bound(a,4), upper_bound(a,4));
        reverse(a);
        println(a[0], a.last());
    "#,
        "49 998244346 1 1\n1 4\n7 3\n",
    );
    for src in [
        "x = mod.new<1>(2);",
        "x = mod.new<int>(2);",
        "x = mod.new<5>(1) + mod.new<7>(2);",
        "val a = [1,2];\nsort(a);",
    ] {
        assert!(sprint::check(src).is_err(), "{src}");
    }
}

#[test]
fn documented_examples_stay_executable() {
    let docs = include_str!("../docs/contest.md");
    for example in docs.split("```text\n").skip(1) {
        let src = example.split("```").next().unwrap();
        sprint::check(src)
            .unwrap_or_else(|e| panic!("{}\n{src}", e.format_with_source("docs/contest.md", src)));
    }
}

#[test]
fn absent_non_null_values_trap() {
    run(
        "struct Node { x: int }\nm = HashMap.new<int,*Node>();\nprint(m[0].x);",
        "trap:missing map key",
    );
}

#[test]
fn checked_edge_cases() {
    run(
        "println(isqrt(9223372036854775807), isqrt(0), isqrt(999999999999999999));\nflush();",
        "3037000499 0 999999999\n",
    );
    run(
        "println(ceil_div(-9223372036854775808,-1));",
        "trap:int overflow",
    );
    run(
        "println(ModInt.new(1,3) + ModInt.new(2,5));",
        "trap:mismatched moduli",
    );
}

#[test]
fn pool_reuses_storage_and_checks_ownership() {
    run(
        r#"
        struct Item { x: int }
        pool = Pool.new<Item>();
        p = pool.new(Item { x: 4 });
        for i in 0..1000 { pool.new(Item { x: i }); }
        println(p.x, pool.len());
        pool.free(p);
        q = pool.new(Item { x: 9 });
        println(q.x, pool.len());
        pool.reset();
        println(pool.len());
    "#,
        "4 1001\n9 1001\n0\n",
    );
    run(
        "a = Pool.new<int>();\nb = Pool.new<int>();\np = a.new(2);\nb.free(p);",
        "trap:does not belong",
    );
    run(
        "a = Pool.new<int>();\np = a.new(2);\na.free(p);\na.free(p);",
        "trap:already freed",
    );
}

#[test]
fn regex_full_match_and_search() {
    run(
        r#"
        println(regex_match("42","[0-9]+"), regex_match("x42","[0-9]+"));
        nums = regex_find_all("X=12 Y=-4", "-?[0-9]+");
        println(nums.len(), nums[0], nums.last());
    "#,
        "true false\n2 12 -4\n",
    );
}

#[test]
fn memo_dependencies_include_mutating_library_calls() {
    for (init, query, mutation) in [
        ("a = [3,1,2];", "a[i]", "sort(a);"),
        ("a = Fenwick.new(3);", "a.prefix(i)", "a.add(0,1);"),
        ("a = HashSet.new<int>();", "a.len() + i", "a.insert(4);"),
    ] {
        let src = format!(
            "{init}\n@memo(3)\nfn f(i: int) -> int {{ return {query}; }}\nprint(f(0));\n{mutation}\nprint(f(0));"
        );
        let err = sprint::check(&src).unwrap_err();
        assert!(err.message.contains("mutat"), "{src}\n{err}");
    }
}

#[test]
fn arena_and_pool_destroy_owned_values_once() {
    run(
        r#"
        struct Guard { count: *int }
        fn Guard.drop(self: *Guard) { *self.count += 1; }
        fn allocate(n: *int) {
            arena = Arena.new();
            arena.new(Guard { count: n });
            arena.new(Guard { count: n });
            println(*n);
            arena.reset();
            println(*n);
            arena.reset();
            arena.new(Guard { count: n });
            pool = Pool.new<Guard>();
            p = pool.new(Guard { count: n });
            pool.free(p);
            println(*n);
        }
        count = 0;
        allocate(&count);
        println(count);
    "#,
        "0\n2\n3\n4\n",
    );
    run(
        "arena = Arena.new();\np = arena.array<int>(2305843009213693952);",
        "trap:arena allocation too large",
    );
}

#[test]
fn nested_generic_arguments_preserve_shifts_and_comparisons() {
    run(
        r#"
        fn twice<T>(x: T) -> T { return x + x; }
        x: mod<7>=mod.new<7>(4);
        counts = HashMap.new<int,mod<7>>();
        counts[1] += twice<mod<7>>(x);
        println(counts[1], 32>>3, 9>=7, 2>1);
    "#,
        "1 4 true true\n",
    );
}

#[test]
fn inclusive_continue_advances_even_at_integer_limit() {
    run(
        r#"
        total = 0;
        for i in 1..=5 {
            if i == 2 && total == 1 {
                total += 10;
                continue;
            }
            total += i;
        }
        for i in 9223372036854775807..=9223372036854775807 {
            if total == 23 {
                total += 1;
                continue;
            }
            break;
        }
        println(total);
    "#,
        "24\n",
    );
}

#[test]
fn differential_assertions_isolate_mutated_arrays() {
    run(
        r#"
        fn fast(mut a: [int]) -> int {
            old = a[0];
            a[0] = 42;
            return old;
        }
        fn brute(a: [int]) -> int { return a[0]; }
        stress 50 {
            a = random_array(3, 0..10);
            assert fast(mut a) == brute(a);
            assert a[0] < 10;
        }
    "#,
        "",
    );
}

#[test]
fn optional_entry_point_and_checked_shift_counts() {
    run("fn main() { println(1 << 5); }", "32\n");
    run("fn main() { println(9); }\nmain();", "9\n");
    run(
        "x: u64 = 1;\nprint(x << 64);",
        "trap:shift count out of bounds",
    );
    run(
        "x: i128 = 1;\nprint(x >> -1);",
        "trap:shift count out of bounds",
    );
}

#[test]
fn memo_storage_is_checked_and_specialized() {
    let src = "@memo\nfn square(i: int) -> int { return i * i; }\nprintln(square(7));";
    let cpp = sprint::compile_to_cpp(src).unwrap();
    assert!(cpp.contains("SpHashMap<") && !cpp.contains("std::map<"));
    run(src, "49\n");
    run(
        "@memo(4294967296, 4294967296)\nfn f(i: int, j: int) -> int { return 0; }\nprint(f(0,0));",
        "trap:invalid @memo dimensions",
    );
}

#[test]
fn collection_ownership() {
    run(
        include_str!("../examples/ownership.sp"),
        "1 42\n2 42\n99\n99\n1\n",
    );
    run(
        r#"
fn bump<T>(mut a:[T], x:T) { a.push(x); }
fn inc(mut x:int) { x+=1; }
fn read_maps(m:HashMap<int,int>, t:OrderedMap<int,int>, d:DSU) -> int {
    return m[1]+t[1]+m[2]+t[2]+d.size(0);
}
m=HashMap.new<int,int>();
t=OrderedMap.new<int,int>();
m[1]=3;
t[1]=5;
println(read_maps(m,t,DSU.new(1)),m.len(),t.len());
a=[1];
b=a;
a=[3];
bump(mut a, 8);
inc(mut b[0]);
println(a.last(),b[0]);
"#,
        "9 1 1\n8 2\n",
    );
}

#[test]
fn collection_borrow_errors() {
    for (src, reason) in [
        ("a=[[1]];\nfor v in a {v.push(2);}", "immutable"),
        ("a=[1];\nfor x in a {a.push(x);}", "while iterating"),
        (
            "a=[1];\nfor x in mut a {println(a.len());}",
            "exclusively borrowed",
        ),
        ("a=[1];\nb=a;\nprintln(a.len());", "moved"),
        ("a=[1];\nb=[a];\nprintln(a.len());", "moved"),
        ("a=[1];\nif true {b=a;}\nprintln(a.len());", "moved"),
        ("a=[1];\nfor x in move a {}\nprintln(a.len());", "moved"),
        ("fn f(v:[int]) {v.push(3);}", "immutable"),
        ("fn f(v:[int]) -> [int] {return v;}", "borrowed"),
        (
            "fn f(mut x:[int], y:[int]) {}\na=[1];\nf(mut a,a);",
            "conflicting",
        ),
        ("fn f(mut x:[int]) {}\na=[1];\nf(a);", "expected mut"),
        (
            "fn f(move x:[int]) {}\na=[1];\nf(move a);\nprintln(a.len());",
            "moved",
        ),
        ("fn f(mut x:float) {}\na=1;\nf(mut a);", "match"),
    ] {
        let msg = sprint::check(src)
            .unwrap_err()
            .format_with_source("ownership.sp", src);
        assert!(msg.contains(reason), "{src}\n{msg}");
    }
}

#[test]
fn ownership_across_branches_captures_and_calls() {
    for (src, reason) in [
        ("a=[1];\na=move a;", "itself"),
        (
            "a=[[1]];\nfor x in a.last() {a.push([x]);}",
            "while iterating",
        ),
        ("a=[1];\nb=if true {a} else {[2]};\nprintln(a.len());", "moved"),
        (
            "a=[1];\nfn show(){println(a.len());}\nb=a;\nshow();",
            "moved capture",
        ),
        (
            "a=[1];\nfn grow(){a.push(3);}\nfor x in a {grow();}",
            "conflicts with iteration",
        ),
        ("a=[1];\nfor i in 0..3 {if i==1 {b=a;\ncontinue;}}", "moved"),
        (
            "a=[1];\nfor i in 0..3 {if i==1 {b=a;\nbreak;}}\nprintln(a.len());",
            "moved",
        ),
        (
            "fn take(move a:[int])->bool{return true;}\na=[1];\nwhile take(move a) {break;}",
            "moved",
        ),
        (
            "fn both(move a:[int], n:int){}\na=[1];\nboth(move a,a.len());",
            "conflicting",
        ),
        (
            "fn grow(mut a:[int])->int{a.push(3);\nreturn 1;}\nfn f(mut x:int,y:int){}\na=[1];\nf(mut a[0],grow(mut a));",
            "conflicting",
        ),
    ] {
        let msg = sprint::check(src)
            .unwrap_err()
            .format_with_source("ownership.sp", src);
        assert!(msg.contains(reason), "{src}\n{msg}");
    }
}

#[test]
fn mutable_bytes_and_deep_borrows() {
    run(
        r#"
fn flip(mut x:bool){ x=!x; }
a=[false,true];
flip(mut a[0]);
for x in mut a { flip(mut x); }
println(a[0],a[1]);
@deep
fn descend(a:[int], n:int)->int {
    if n==0 { return a[0]; }
    return descend([[n]][0],n-1)+a[0];
}
println(descend([0],2000));
row=[[1]].last();
b=if true {row} else {row};
row,n=([2],3);
println(b[0],row[0],n);
"#,
        "false false\n2001000\n1 2 3\n",
    );
}
