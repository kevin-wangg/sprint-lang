// Connected components with @deep heap-frame recursion (safe for 200k+ path depth on macOS/Windows/Linux).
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
