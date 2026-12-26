// Milestone 4 example: 0/1 Knapsack using dense @memo(n + 1, cap + 1) with captured read-only arrays.
n, cap = read<int, int>();
wt = read<int>(n);
prof = read<int>(n);

@memo(n + 1, cap + 1)
fn dp(i: int, rem: int) -> int {
    if i == n { return 0; }
    best = dp(i + 1, rem);
    if wt[i] <= rem {
        chmax(best, prof[i] + dp(i + 1, rem - wt[i]));
    }
    return best;
}

println(dp(0, cap));
