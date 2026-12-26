struct SpFenwick {
    std::vector<int64_t> tree;
    explicit SpFenwick(int64_t n) {
        if (n < 0) sp_trap("negative Fenwick size");
        tree.resize(n);
    }
    void add(int64_t i, int64_t delta) {
        if ((uint64_t)i >= tree.size()) sp_trap("Fenwick index out of bounds");
        for (size_t j = i; j < tree.size(); j |= j + 1)
            tree[j] = sp_add64(tree[j], delta);
    }
    int64_t prefix(int64_t end) const {
        if ((uint64_t)end > tree.size()) sp_trap("Fenwick endpoint out of bounds");
        int64_t sum = 0;
        for (; end; end &= end - 1) sum = sp_add64(sum, tree[end - 1]);
        return sum;
    }
    int64_t sum(int64_t l, int64_t r) const {
        if (l > r) sp_trap("invalid Fenwick range");
        return sp_sub64(prefix(r), prefix(l));
    }
};
