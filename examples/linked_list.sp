// Milestone 3 example: doubly linked list using ordinary `struct` + `*Node?` + chunked-slab `Arena`.
struct Node {
    value: int
    prev: *Node?
    next: *Node?
}

fn link(a: *Node, b: *Node) {
    a.next = b;
    b.prev = a;
}

arena = Arena.new();
t = read<int>();
for _ in 0..t {
    arena.reset();
    n = read<int>();
    head: *Node? = null;
    tail: *Node? = null;
    for _ in 0..n {
        v = read<int>();
        nd = arena.new(Node { value: v, prev: null, next: null });
        if tail == null {
            head = nd;
            tail = nd;
        } else {
            link(tail, nd);
            tail = nd;
        }
    }
    fwd = 0;
    cur = head;
    while cur != null {
        fwd += cur.value;
        cur = cur.next;
    }
    bwd = 0;
    rcur = tail;
    while rcur != null {
        bwd += rcur.value;
        rcur = rcur.prev;
    }
    println(fwd, bwd);
}
