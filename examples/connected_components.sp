// Connected components example using adjacency lists `[[int]]`.
n, m = read<int, int>();
g: [[int]] = [[]; n];
for _ in 0..m {
    u, v = read<int, int>();
    g[u - 1].push(v - 1);
    g[v - 1].push(u - 1);
}
seen = [false; n];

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
