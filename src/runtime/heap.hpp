#include <queue>
#include <functional>
template<class T, class Compare> struct SpHeap {
    std::priority_queue<T, std::vector<T>, Compare> q;
    int64_t len() const { return q.size(); }
    bool empty() const { return q.empty(); }
    void push(const T& x) { q.push(x); }
    T top() const {
        if (empty()) sp_trap("top on empty heap");
        return q.top();
    }
    T pop() { T x = top(); q.pop(); return x; }
};
template<class T> using SpMinHeap = SpHeap<T, std::greater<T>>;
template<class T> using SpMaxHeap = SpHeap<T, std::less<T>>;
