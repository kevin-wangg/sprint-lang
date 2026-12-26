#include <numeric>
template<class F> static int64_t sp_first_true(int64_t l, int64_t r, F&& pred) {
    if (r < l) sp_trap("invalid binary search range");
    while (l < r) {
        auto mid = std::midpoint(l, r);
        if (pred(mid)) r = mid;
        else l = mid + 1;
    }
    return l;
}
template<class F> static int64_t sp_last_true(int64_t l, int64_t r, F&& pred) {
    auto end = sp_first_true(l, r, [&](int64_t i){ return !pred(i); });
    if (end == INT64_MIN) sp_trap("last_true sentinel underflow");
    return end - 1;
}
