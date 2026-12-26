// Milestone 3 example: custom generic Vec<T> built directly in Sprint on top of Allocator + RAII drop.
struct MyVec<T> {
    data: *T?
    len: int
    cap: int
    alloc: Allocator
}

fn MyVec.new<T>(alloc: Allocator) -> MyVec<T> {
    return MyVec<T> { data: null, len: 0, cap: 0, alloc: alloc };
}

fn MyVec.push<T>(self: *MyVec<T>, x: T) {
    if self.len == self.cap {
        new_cap = max(4, self.cap * 2);
        new_data = self.alloc.array<T>(new_cap);
        for i in 0..self.len {
            new_data[i] = self.data![i];
        }
        if self.data != null {
            self.alloc.free(self.data!, self.cap);
        }
        self.data = new_data;
        self.cap = new_cap;
    }
    self.data![self.len] = x;
    self.len += 1;
}

fn MyVec.get<T>(self: *MyVec<T>, i: int) -> T {
    return self.data![i];
}

fn MyVec.drop<T>(self: *MyVec<T>) {
    if self.data != null {
        self.alloc.free(self.data!, self.cap);
        self.data = null;
    }
}

v1 = MyVec.new<int>(Heap);
for i in 1..=10 {
    v1.push(i * i);
}

arena = Arena.new();
v2 = MyVec.new<int>(arena.allocator());
for i in 0..v1.len {
    v2.push(v1.get(i));
}

ans = 0;
for i in 0..v2.len {
    ans += v2.get(i);
}
println(v1.len, v2.len, ans);
