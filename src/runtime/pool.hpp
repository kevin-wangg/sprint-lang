#include <map>
#include <memory>
#include <utility>

// Slabs never move. The free list links slots without retaining dead objects.
template<class T> struct SpPool {
    struct Slot {
        alignas(T) unsigned char bytes[sizeof(T)];
        Slot* next = nullptr;
        bool occupied = false;
        T* ptr() { return reinterpret_cast<T*>(bytes); }
        ~Slot() { if (occupied) std::destroy_at(ptr()); }
    };
    static constexpr size_t N = sizeof(Slot) > 4096 ? 1 : 4096 / sizeof(Slot);
    std::map<uintptr_t, std::unique_ptr<Slot[]>> slabs;
    Slot* available = nullptr;
    int64_t live = 0;
    SpPool() = default;
    SpPool(const SpPool&) = delete;
    SpPool& operator=(const SpPool&) = delete;
    SpPool(SpPool&& other) noexcept : slabs(std::move(other.slabs)),
        available(std::exchange(other.available,nullptr)), live(std::exchange(other.live,0)) {}
    SpPool& operator=(SpPool&& other) noexcept {
        if (this != &other) {
            slabs = std::move(other.slabs);
            available = std::exchange(other.available, nullptr);
            live = std::exchange(other.live, 0);
        }
        return *this;
    }
    int64_t len() const { return live; }
    void release(Slot& slot) {
        if (slot.occupied) {
            slot.occupied = false;
            std::destroy_at(slot.ptr());
        }
        slot.next = available;
        available = &slot;
    }
    T* create(T value) {
        if (!available) {
            auto block = std::make_unique<Slot[]>(N);
            Slot* first = block.get();
            slabs.emplace(reinterpret_cast<uintptr_t>(first), std::move(block));
            for (size_t i = N; i; --i) release(first[i-1]);
        }
        Slot* s = available;
        T* ptr = std::construct_at(s->ptr(), std::move(value));
        available = s->next;
        s->occupied = true;
        ++live;
        return ptr;
    }
    void free(T* p) {
        auto addr = reinterpret_cast<uintptr_t>(p);
        auto it = slabs.upper_bound(addr);
        if (it == slabs.begin()) sp_trap("pointer does not belong to this pool");
        auto offset = addr - (--it)->first;
        if (offset >= sizeof(Slot)*N || offset % sizeof(Slot)) sp_trap("invalid pool pointer");
        Slot& s = it->second[offset / sizeof(Slot)];
        if (!s.occupied) sp_trap("pool slot already freed");
        --live;
        release(s);
    }
    void reset() {
        // Destroy all live objects first (marking occupied = false before destroy_at),
        // then rebuild a clean acyclic free list across every slab slot.
        for (auto& entry : slabs) {
            for (size_t i = N; i; --i) {
                Slot& s = entry.second[i - 1];
                if (s.occupied) {
                    s.occupied = false;
                    std::destroy_at(s.ptr());
                }
            }
        }
        available = nullptr;
        for (auto& entry : slabs) {
            for (size_t i = N; i; --i) {
                Slot& s = entry.second[i - 1];
                s.next = available;
                available = &s;
            }
        }
        live = 0;
    }
};
