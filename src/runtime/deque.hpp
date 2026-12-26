#include <deque>
template<class T> struct SpDeque {
    std::deque<T> q;
    int64_t len() const { return q.size(); }
    bool empty() const { return q.empty(); }
    void push_front(const T& x) { q.push_front(x); }
    void push_front(T&& x) { q.push_front(std::move(x)); }
    void push_back(const T& x) { q.push_back(x); }
    void push_back(T&& x) { q.push_back(std::move(x)); }
    T front() const {
        if (empty()) sp_trap("front on empty deque");
        return q.front();
    }
    T back() const {
        if (empty()) sp_trap("back on empty deque");
        return q.back();
    }
    T pop_front() {
        if (empty()) sp_trap("front on empty deque");
        T x = std::move(q.front());
        q.pop_front();
        return x;
    }
    T pop_back() {
        if (empty()) sp_trap("back on empty deque");
        T x = std::move(q.back());
        q.pop_back();
        return x;
    }
};
