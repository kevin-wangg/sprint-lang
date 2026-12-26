#include <map>
#include <set>
template<class K, class V> struct SpOrderedMap : std::map<K,V> {
    int64_t len() const { return this->size(); }
    bool remove(const K& k) { return this->erase(k); }
    using std::map<K,V>::operator[];
    const V& operator[](const K& k) const {
        static const V missing{};
        auto it = this->find(k);
        return it == this->end() ? missing : it->second;
    }
    const V& read_existing(const K& k) const {
        auto it = this->find(k);
        if (it == this->end()) sp_trap("missing map key");
        return it->second;
    }
    V get(const K& k, const V& fallback) const {
        auto it = this->find(k);
        return it == this->end() ? fallback : it->second;
    }
};
template<class K> struct SpOrderedSet {
    std::set<K> items;
    int64_t len() const { return items.size(); }
    bool empty() const { return items.empty(); }
    bool insert(const K& x) { return items.insert(x).second; }
    bool remove(const K& x) { return items.erase(x); }
    bool contains(const K& x) const { return items.contains(x); }
    void clear() { items.clear(); }
    K first() const {
        if (empty()) sp_trap("first on empty set");
        return *items.begin();
    }
    K last() const {
        if (empty()) sp_trap("last on empty set");
        return *items.rbegin();
    }
};
