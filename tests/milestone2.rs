use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static M2_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn compile_and_run_opt(src: &str, stdin_data: &str, opt: &str) -> (bool, String, String, String) {
    let cpp = sprint::compile_to_cpp(src).expect("Sprint compile failed");
    let id = M2_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir();
    let cpp_path = dir.join(format!("sp_m2_{}_{}.cpp", std::process::id(), id));
    let bin_path = dir.join(format!("sp_m2_{}_{}.out", std::process::id(), id));

    fs::write(&cpp_path, &cpp).unwrap();
    let cc = Command::new("clang++")
        .args(["-std=c++20", opt])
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
fn connected_components_isolated_and_cycle() {
    let src = fs::read_to_string("examples/connected_components.sp").unwrap();

    // Isolated vertices: 5 nodes, 0 edges -> 5 components
    let (ok, out, err, _) = compile_and_run_opt(&src, "5 0\n", "-O0");
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "5");

    // Single cycle of 6 nodes + 1 isolated node -> 2 components
    let input = "7 6\n1 2\n2 3\n3 4\n4 5\n5 6\n6 1\n";
    let (ok, out, err, _) = compile_and_run_opt(&src, input, "-O0");
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "2");
}

#[test]
fn deep_recursion_200k_path_and_value_returning() {
    // 1. 200,000-vertex path with @deep DFS (would overflow 8MB stack at -O0 without @deep!).
    let src = fs::read_to_string("examples/connected_components_deep.sp").unwrap();
    let n = 200_000;
    let mut input = String::with_capacity(n * 16);
    input.push_str(&format!("{} {}\n", n, n - 1));
    for i in 1..n {
        input.push_str(&format!("{} {}\n", i, i + 1));
    }
    let (ok, out, err, cpp) = compile_and_run_opt(&src, &input, "-O2");
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "1");
    assert!(
        cpp.len() < 8192,
        "emitted C++ too large: {} bytes",
        cpp.len()
    );

    // 2. Value-returning @deep recursion on a 200,000-vertex chain (subtree sizes).
    let tree_src = r#"
        n, m = read<int, int>();
        g: [[int]] = [[]; n];
        for _ in 0..m {
            u, v = read<int, int>();
            g[u - 1].push(v - 1);
            g[v - 1].push(u - 1);
        }
        sz = [0; n];

        @deep
        fn calc(u: int, p: int) -> int {
            res = 1;
            for v in g[u] {
                if v != p {
                    res += calc(v, u);
                }
            }
            sz[u] = res;
            return res;
        }

        total = calc(0, -1);
        println(total, sz[0], sz[n - 1]);
    "#;
    let (ok, out, err, _) = compile_and_run_opt(tree_src, &input, "-O2");
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "200000 200000 1");
}

#[test]
fn nested_fn_inside_fn_and_user_defined_graph_struct() {
    let src = r#"
        struct Graph {
            adj: [[int]]
        }

        fn Graph.new(n: int) -> Graph {
            empty: [[int]] = [[]; n];
            return Graph { adj: empty };
        }

        fn Graph.add_directed(self: *Graph, u: int, v: int) {
            self.adj[u].push(v);
        }

        fn Graph.add_edge(self: *Graph, u: int, v: int) {
            self.adj[u].push(v);
            self.adj[v].push(u);
        }

        fn count_reachable(n: int, start: int) -> int {
            g = Graph.new(n);
            g.add_directed(0, 1);
            g.add_directed(1, 2);
            g.add_edge(2, 3);
            seen = [false; n];
            cnt = 0;

            fn visit(u: int) {
                seen[u] = true;
                cnt += 1;
                for v in g.adj[u] {
                    if !seen[v] {
                        visit(v);
                    }
                }
            }

            visit(start);
            return cnt;
        }

        println(count_reachable(6, 0), count_reachable(6, 4));
    "#;
    let (ok, out, err, _) = compile_and_run_opt(src, "", "-O0");
    assert!(ok, "stderr: {}", err);
    assert_eq!(out.trim(), "4 1");
}
