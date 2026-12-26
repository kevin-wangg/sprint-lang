#include <cstdint>
#include <cstdio>
#include <vector>

struct FastIn {
    static constexpr size_t SZ = 1 << 16;
    char buf[SZ];
    size_t pos = 0, len = 0;
    inline int gc() {
        if (pos >= len) {
            len = std::fread(buf, 1, SZ, stdin);
            pos = 0;
            if (!len) return -1;
        }
        return (unsigned char)buf[pos++];
    }
    inline int64_t read_i64() {
        int c = gc();
        while (c <= ' ' && c >= 0) c = gc();
        bool neg = false;
        if (c == '-') { neg = true; c = gc(); }
        uint64_t x = 0;
        while (c >= '0' && c <= '9') { x = x * 10 + (uint64_t)(c - '0'); c = gc(); }
        return neg ? (int64_t)(-x) : (int64_t)x;
    }
} fin;

int main() {
    int64_t n = fin.read_i64();
    std::vector<int64_t> a((size_t)n);
    for (int64_t i = 0; i < n; ++i) a[(size_t)i] = fin.read_i64();
    int64_t ans = 0;
    for (int64_t i = 0; i < n; ++i) ans += a[(size_t)i];
    std::printf("%lld\n", (long long)ans);
    return 0;
}
