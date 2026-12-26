#include <bit>
struct SpBitSet {
    std::vector<uint64_t> words;
    int64_t n;
    explicit SpBitSet(int64_t size) : n(size) {
        if (n < 0) sp_trap("negative BitSet size");
        words.resize(((uint64_t)n + 63) / 64);
    }
    int64_t len() const { return n; }
    uint64_t mask(int64_t i) const {
        if ((uint64_t)i >= (uint64_t)n) sp_trap("BitSet index out of bounds");
        return uint64_t(1) << (i & 63);
    }
    bool get(int64_t i) const {
        auto bit = mask(i);
        return (words[i >> 6] & bit) != 0;
    }
    void set(int64_t i, bool value = true) {
        auto bit = mask(i);
        if (value) words[i >> 6] |= bit;
        else words[i >> 6] &= ~bit;
    }
    void flip(int64_t i) {
        auto bit = mask(i);
        words[i >> 6] ^= bit;
    }
    int64_t count() const {
        int64_t ans = 0;
        for (auto word : words) ans += std::popcount(word);
        return ans;
    }
};
