#include <utility>
struct SpDSU {
    // Path compression preserves the observable partition.
    mutable std::vector<int64_t> parent;
    int64_t count;
    explicit SpDSU(int64_t n) : count(n) {
        if (n < 0) sp_trap("negative DSU size");
        parent.assign(n, -1);
    }
    int64_t find(int64_t x) const {
        if ((uint64_t)x >= parent.size()) sp_trap("DSU index out of bounds");
        int64_t root = x;
        while (parent[root] >= 0) root = parent[root];
        while (x != root) {
            int64_t next = parent[x];
            parent[x] = root;
            x = next;
        }
        return root;
    }
    bool unite(int64_t a, int64_t b) {
        a = find(a);
        b = find(b);
        if (a == b) return false;
        if (parent[a] > parent[b]) std::swap(a, b);
        parent[a] += parent[b];
        parent[b] = a;
        --count;
        return true;
    }
    bool same(int64_t a, int64_t b) const { return find(a) == find(b); }
    int64_t size(int64_t x) const { return -parent[find(x)]; }
    int64_t components() const { return count; }
};
