// Milestone 4 example: differential testing comparing Kadane's algorithm against O(n^2) brute force.
fn fast(a: [int]) -> int {
    best = a[0];
    cur = a[0];
    for i in 1..a.len() {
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

stress 1000 {
    a = random_array(random(1..20), -100..100);
    assert fast(a.copy()) == brute(a.copy());
}
