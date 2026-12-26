# Sprint — a language for high-performance competitive programming

**Status** — Concept proposal. Sprint is a working name. The examples illustrate intended syntax. No compiler or benchmarks are assumed.

**Goal** — Minimize the time a human contestant spends turning an optimal algorithm into a fast, accepted solution for competitive programming (Codeforces, AtCoder) and algorithmic puzzles (Advent of Code). Prioritize **algorithmic efficiency and high performance** alongside ergonomics: predictable, zero-overhead abstractions, cache-friendly memory layouts, and C++-class throughput without C++'s boilerplate or silent undefined behavior.

## Design priorities

Combine Python’s brevity, C++/Zig’s transparent control over memory layout and allocators, Rust’s static checks, and Blood’s emphasis on fast feedback and property testing. Everything is built from one uniform `struct` concept—there are no special-case object kinds separating user types from standard library containers. A contestant should be able to build either a doubly linked list (`*Node` in an `Arena`) or a custom `Vec<T>` with cache-friendly contiguous memory and zero GC pauses—without lifetime annotations or reference counting.

| Area | Proposed behavior |
| - | - |
| Syntax | Braces, optional entry point, no required semicolons, explicit `<T>` generic disambiguation, `.` auto-deref on pointers, common algorithms in scope |
| Types | Static inference, mutable bindings by default (with optional `val`), one composite `struct` type, explicit pointers `*T` / nullable `*T?`, signed 64-bit `int` default, `u64` (wrapping & bit ops), `i128`, IEEE 754 binary64 `float`, Unicode scalar `char`, monomorphized generics with no boxing |
| Semantics | Value semantics for scalars, tuples, and plain `struct`s; explicit `*T` for pointer access and in-place mutation; owning collections borrow read-only by default in calls and loops, with explicit `mut` and `move` modes. Assignment moves ownership and `.copy()` or `.clone()` requests an independent copy |
| Safety | Checked indexing (negative indices trap) and checked integer arithmetic by default, opt-in `@unchecked` blocks for auto-vectorized hot loops, `*T?` optionals with flow-sensitive narrowing, `?.`, and `??`, plus debug-mode arena poisoning / sanitizer checks for dangling pointers |
| Collections | Zero-based indexing, end-relative `^1` / `.last()` (no silent negative wraparound), flat/contiguous layouts where possible, independent nested arrays, byte-indexable UTF-8 `str` (with `.chars()` or `chars(s)` for `[char]`), no slice views (pass indices or use explicit `.copy(l, r)`) |
| Control flow | Half-open `0..n`, inclusive `1..=n`, tuple unpacking, nested functions with automatic capture, `chmin`/`chmax`, `first_true`/`last_true` binary search |
| Performance | Match hand-written `-O2`/`-O3` C++ throughput and memory footprint, keep local debug rebuilds fast (`< 100 ms` target via precompiled minimal runtime header), and emit tree-shaken single-file C++20 under judge source-size limits (64 KB). |

## Output

`print(a, b)` writes values separated by a space. `println(a, b)` appends a newline, and `println()` writes a blank line. Vectors, maps, and sets print recursively with deterministic hash-collection ordering. An f-string such as `f"score={points:04d} ratio={ratio:.2f}"` evaluates its fields from left to right and produces a `str`. See the [formatting reference](docs/language.md#output-and-formatted-strings).

## What a solution should look like

Count connected components in an undirected graph using an adjacency list `[[int]]` (independent nested arrays). This example shows the traversal explicitly so the language can be evaluated directly on core features.

```text
n, m = read<int, int>()
g: [[int]] = [[]; n]
for _ in 0..m {
    u, v = read<int, int>()
    g[u - 1].push(v - 1)
    g[v - 1].push(u - 1)
}
seen = [false; n]

fn dfs(u: int) {
    seen[u] = true
    for v in g[u] {
        if !seen[v] {
            dfs(v)
        }
    }
}

ans = 0
for u in 0..n {
    if !seen[u] {
        dfs(u)
        ans += 1
    }
}
println(ans)
```

Deep recursion is common in contests, while C++ does not natively support growable stacks. Evaluate two strategies on a 200,000-vertex path while tracking peak memory and runtime: raising stack limits locally (`RLIMIT_STACK`) while relying on judge stack flags (e.g., `-Wl,--stack`), and compiler-transformed heap frame stacks for `@deep` recursive functions so generated C++ remains portable across macOS, Windows, and older judges.

## Memory model

### Uniform value types and explicit allocators

Sprint uses a single composite type (`struct`) with transparent stack-vs-heap placement and deterministic RAII cleanup—no garbage collector, no borrow checker, and no special `node` keyword:

- **Stack** — All scalars, tuples, `struct`s, pointers (`*T` / `*T?`), and collection headers live inline on the stack (or inline inside enclosing `struct`s/arrays) and are reclaimed on scope exit.
- **Explicit allocators & Heap** — Dynamic memory is requested through an `Allocator` (defaulting to the standard heap allocator, or an explicit `Arena`). Owning containers (`Vec<T>` / `[T]`, `HashMap`, `BitSet`, `str`, `bigint`) and `Arena` clean up deterministically via RAII (`drop`) when their owning scope ends.
- **No slice views** — Omitting slices avoids dangling-view hazards on reallocation without lifetime annotations or runtime borrow tracking; algorithms operate on `(collection, l, r)` index ranges or explicit `.copy(l, r)` subarrays.

### Pointers, `Arena`, and custom containers

For pointer-heavy structures (doubly linked lists, treaps, tries, persistent segment trees), allocate ordinary `struct`s from a chunked-slab `Arena`. Slabs never reallocate, so `*T` addresses remain stable; allocation is an $O(1)$ pointer bump with strong cache locality, and `arena.reset()` reclaims everything in $O(1)$ between test cases while reusing slabs without repeated `malloc`/`free`.

```text
struct Node {
    value: int
    prev: *Node?
    next: *Node?
}

fn link(a: *Node, b: *Node) {
    a.next = b
    b.prev = a
}

arena = Arena.new()
for _ in 0..t {
    arena.reset()
    a = arena.new(Node { value: 1, prev: null, next: null })
    b = arena.new(Node { value: 2, prev: null, next: null })
    link(a, b)
}
```

Because `Allocator` and `*T` are first-class primitives, users can also write custom data structures—such as a custom `Vec<T>` or ring buffer—using the exact same language features as the standard library:

```text
struct MyVec<T> {
    data: *T
    len: int
    cap: int
    alloc: Allocator
}
```

Unlinking a node leaves its storage in the arena until `arena.reset()` or `arena` drops. Because raw pointers trade static borrow checking for low contest friction and direct cycles, debug builds catch use-after-reset and dangling pointers via arena memory poisoning / sanitizer instrumentation (AddressSanitizer), while release builds run at full raw C++20 speed. For workloads with heavy churn inside a single test case, the stdlib also offers a reusable `Pool<T>`.

## Contest library and tooling

- **Input, parsing, and debugging** — High-throughput raw-buffer I/O (`read<int>(n)` and buffered output with explicit `flush()` for interactive problems), AoC-friendly text parsing (`lines()`, `blocks()`, regex, and typed pattern scanning like `scan(line, "X+{int}, Y+{int}")`), and a `debug(x, y)` statement that prints names and values to `stderr` (stripped in submission builds).

- **Math & bit-level ops** — Fast exponentiation, floor and ceiling division, GCD, LCM, hardware bit intrinsics (`popcount`, `clz`, `ctz`), compile-time `mod<998244353>` (enabling constant-divisor optimization) and runtime `ModInt` (Barrett reduction, both with checked invertibility), `i128` for overflow-safe intermediate products, and stdlib `bigint`.

- **Collections and algorithms** — Dynamic `Vec<T>` (`[T]`), word-packed `BitSet`, open-addressed **randomized anti-hack hash maps/sets** (faster and more cache-friendly than chaining `std::unordered_map`, seeded deterministically inside `stress`) with default-initializing updates (`counts[x] += 1`) and automatic structural hashing/equality on tuples and structs, explicit `MinHeap<T>` and `MaxHeap<T>`, deques, ordered collections, disjoint sets, Fenwick trees, segment trees, `first_true`/`last_true` binary search combinators, and string algorithms. Keep specialized algorithms in the library.

- **Dynamic programming** — Offer `@memo` with flat dense array storage when state bounds are known (avoiding hash-table overhead). Use **effective-immutability analysis** so `@memo` functions can read captured input arrays without requiring explicit `val` annotations, while rejecting any captured state that is mutated after the memoized function is declared or called. Reset `@memo` caches automatically per enclosing function call (or explicitly via `.clear()`).

- **Differential testing** — Run a fast solution against a brute-force reference on small random inputs with deterministic RNG and hash seeding. On failure, shrink the input and report both outputs and the seed. Give each implementation an independent input when either mutates it.

```text
stress 10000 {
    a = random_array(random(1..20), -100..100)
    assert fast(a.copy()) == brute(a.copy())
}
```

## Suggested first prototype

Build a **Rust frontend emitting a single, tree-shaken C++20 source file** (using minimal standard headers rather than `<bits/stdc++.h>`). Targeting C++20 gives immediate access to GCC/Clang's `-O2`/`-O3` optimizer, portable ABIs across macOS/Linux/Windows judges, and submissions well under Codeforces' 64 KB source limit. For fast local edit-run-stress cycles, pair minimal generated C++ with a precompiled runtime header at `-O0`; defer a direct native/LLVM backend unless local C++ compilation proves to be a real bottleneck.

1. **Core language & tree-shaken C++20 export** — Implement scalar types (`int`, `u64`, `i128`, `bool`), arrays, loops, functions, raw-buffer I/O, checked arithmetic/indexing (trapping on negative indices), `@unchecked`, and tree-shaken C++20 output. Compile and run an array-sum benchmark; measure runtime vs. hand-written C++, local compile time, and emitted C++ size.

2. **Closures, adjacency lists, and deep recursion** — Add nested functions with automatic capture and `@deep` heap-frame recursion on `[[int]]` adjacency lists. Run the connected-components example on isolated vertices, a cycle, and a 200,000-vertex path (benchmarking runtime and peak memory for OS stack limits vs. `@deep` heap-frame recursion).

3. **Pointers, `Arena`, and custom containers** — Implement `struct`, explicit `*T` / `*T?` pointers (with narrowing and `.` auto-deref), `Allocator` / chunked-slab `Arena`, and RAII `drop`. Test bidirectional linked lists (`*Node`), verify debug-mode poisoning catches use-after-reset, and implement a custom `Vec<T>` directly in Sprint on top of `Allocator`.

4. **Tooling & performance validation** — Add seeded `stress` blocks with shrinking, dense `@memo` with effective-immutability checks, and core `scan`/`lines`/`blocks` utilities. Verify that an intentionally buggy algorithm yields a minimal reproducible counterexample, and benchmark one representative Codeforces problem and one Advent of Code puzzle end-to-end against idiomatic hand-written C++.

Keep inheritance, async runtimes, complex build systems, and mandatory formal proofs outside the initial scope. The central question is whether contestants can write ordinary mutable algorithms concisely while matching hand-written C++ performance and retaining high-value safety checks.
