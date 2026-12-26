# Sprint

Sprint is a statically typed language for programming contests and algorithmic puzzles. Its Rust compiler produces a standalone C++20 file. You can type-check a solution locally, run it with sample input, compare it against a brute-force implementation, then export the submission.

Write executable statements at the top level or use `fn main() { ... }` in a file of declarations. A top-level program controls when it calls `main`. The default `int` is signed and 64 bits wide. Arithmetic and array indexing are checked by default, and `u64` arithmetic wraps. Use `@unchecked` only where you have verified the bounds and arithmetic yourself.

## Quick start

Install stable Rust 1.91 or later and a recent Clang or GCC with C++20 and 128-bit integer support. The CLI honors `CXX`. The milestone integration tests also invoke `clang++` directly and exercise AddressSanitizer.

```sh
cargo build --release
cargo test
```

Try a sum, build a local executable, export a graph solution or run a seeded differential test. The first command prints `140`.

```sh
printf '5\n10 -3 25 100 8\n' | ./target/release/sprint run examples/array_sum.sp
./target/release/sprint build examples/array_sum.sp --pch --stats
./target/release/sprint emit examples/connected_components.sp --submission -o solution.cpp
./target/release/sprint test examples/stress_demo.sp --seed 42
```

## Formatting output

```text
score = 7;
print("Score ");
println(f"{score}/8 ({score / 8.0:.1%})");
```

This prints `Score 7/8 (87.5%)`. Use `print` to continue on the same line and `println` to end it. See [formatted strings](docs/language.md#output-and-formatted-strings) and [64-bit floats](docs/language.md#floating-point-numbers).

## Connected components with adjacency lists and deep recursion

```text
n, m = read<int, int>();
g: [[int]] = [[]; n];
for _ in 0..m {
    u, v = read<int, int>();
    g[u - 1].push(v - 1);
    g[v - 1].push(u - 1);
}
seen = [false; n];

@deep
fn dfs(u: int) {
    seen[u] = true;
    for v in g[u] {
        if !seen[v] {
            dfs(v);
        }
    }
}

ans = 0;
for u in 0..n {
    if !seen[u] {
        dfs(u);
        ans += 1;
    }
}
println(ans);
```

The edge-reading loop subtracts one from each endpoint to convert one-based vertex numbers to zero-based indices and pushes both directions into `g: [[int]]`. The nested DFS captures `seen` and `g`. Its `@deep` annotation puts recursive frames on the heap, useful when a long path could exhaust the judge's stack.

## More examples

| Task | Sprint source |
| --- | --- |
| Compare checked and unchecked loops | [Checked sum](examples/array_sum.sp) and [unchecked sum](examples/array_sum_unchecked.sp) |
| Compare recursive traversal strategies | [Ordinary DFS](examples/connected_components.sp) and [heap-backed DFS](examples/connected_components_deep.sp) |
| Borrow, move and clone arrays | [Collection ownership](examples/ownership.sp) |
| Work with pointers | [Linked list](examples/linked_list.sp) and [generic vector](examples/custom_vec.sp) |
| Cache subproblems and test against brute force | [Knapsack](examples/knapsack_memo.sp) and [maximum subarray](examples/stress_demo.sp) |
| Solve a contest problem or a puzzle | [T-primes](benchmarks/solutions/t_primes.sp) and [Historian Hysteria](benchmarks/solutions/historian.sp) |

### Safety and scope

- `*T?` can be null. Use flow-sensitive checks, `?.`, `??` or a checked unwrap with `!`. Raw pointers still require you to respect allocation lifetimes. Use `--asan` for local diagnostics.
- Arena reset reuses slabs in constant time for trivially destructible objects in release mode. Owned resources require cleanup, and debug builds poison used storage. `Pool<T>` supports individual frees.
- `@memo(d1,d2,...)` uses a checked flat cache. Bare `@memo` uses a hash table. Mutating captured inputs can invalidate results. Use the function's `.clear()` before calling it again after an update.
- In a stress equality such as `assert fast(a) == brute(a)`, direct collection arguments are copied for each implementation. Pointers still refer to their original targets. Keep external state independent.

## Benchmarks

The benchmarks generate their inputs locally and check the computed answers.

```sh
python3 benchmarks/solutions.py --runs 7 --seed 2024
python3 benchmarks/graph_benchmark.py
python3 benchmarks/rebuild.py --runs 7
```

See [performance measurements](docs/performance.md) for source sizes, build times, peak memory, OS stack settings and comparisons against hand-written C++.

## Documentation

- [Writing a Sprint solution](docs/language.md)
- [Original design proposal](SPEC.md)
- [Command-line interface (`check`, `emit`, `build`, `run`, `test`, `--pch`, `--asan`, `--submission`)](docs/cli.md)
- [Language server (`sprint-lsp`)](docs/lsp.md)
- [Contest library reference](docs/contest.md)
- [Performance & benchmark methodology](docs/performance.md)
