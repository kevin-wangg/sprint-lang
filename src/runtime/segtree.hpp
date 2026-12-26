struct SpSegTree {
    std::vector<int64_t> tree;
    size_t n;
    explicit SpSegTree(int64_t size) : n(size) {
        if (size < 0 || n > tree.max_size() / 2) sp_trap("invalid segment tree size");
        tree.resize(2 * n);
    }
    explicit SpSegTree(const std::vector<int64_t>& v) : SpSegTree(v.size()) {
        for (size_t i = 0; i < n; ++i) tree[n + i] = v[i];
        for (size_t i = n; i > 1;) pull(--i);
    }
    void pull(size_t i) { tree[i] = sp_add64(tree[2*i], tree[2*i+1]); }
    void set(int64_t i, int64_t value) {
        if ((uint64_t)i >= n) sp_trap("segment tree index out of bounds");
        size_t j = n + i;
        tree[j] = value;
        while (j > 1) pull(j >>= 1);
    }
    int64_t sum(int64_t l, int64_t r) const {
        if (l < 0 || l > r || (uint64_t)r > n) sp_trap("invalid segment tree range");
        int64_t ans = 0;
        for (size_t a = n+l, b = n+r; a < b; a >>= 1, b >>= 1) {
            if (a & 1) ans = sp_add64(ans, tree[a++]);
            if (b & 1) ans = sp_add64(ans, tree[--b]);
        }
        return ans;
    }
};
