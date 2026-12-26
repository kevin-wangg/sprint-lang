#include <algorithm>
template<class V> static void sp_sort(V& v) { std::sort(v.begin(), v.end()); }
template<class V, class Cmp> static void sp_sort(V& v, Cmp cmp) { std::sort(v.begin(), v.end(), cmp); }
template<class V> static void sp_reverse(V& v) { std::reverse(v.begin(), v.end()); }
template<class V, class T> static int64_t sp_lower_bound(const V& v, const T& x) {
    return std::lower_bound(v.begin(), v.end(), x) - v.begin();
}
template<class V, class T> static int64_t sp_upper_bound(const V& v, const T& x) {
    return std::upper_bound(v.begin(), v.end(), x) - v.begin();
}
