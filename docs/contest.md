# Sprint contest library

The compiler checks the argument types and emits the C++ runtime modules a solution uses. Unless specified, indices and counts are `int`. All ranges below are half-open. Collection methods that change contents require a mutable binding. Use `.copy()` for an independent copy.

## Counting and ordering

```text
n = read<int>();
a = read<int>(n);
counts = HashMap.new<int,int>();
best = 0;
for x in a {
    counts[x] += 1;
    chmax(best, counts[x]);
}
println(counts.len(), best);
```

| Constructor | Operations |
| --- | --- |
| `HashMap.new<K,V>()`, `OrderedMap.new<K,V>()` | `m[key]` inserts a default value for a missing key. `get(key, fallback)` leaves the map unchanged. |
| `HashSet.new<K>()`, `OrderedSet.new<K>()` | `insert(key)` reports whether the key was new. The ordered set also has `first()` and `last()`. |
| All maps and sets | `len()`, `empty()`, `contains(key)`, `remove(key)`, `clear()`. Removal returns whether a key existed. |
| `MinHeap.new<T>()`, `MaxHeap.new<T>()` | `push(x)`, `top()`, `pop()`, `len()`, `empty()`. The minimum or maximum is at the top. |
| `Deque.new<T>()` | `push_front(x)`, `push_back(x)`, `front()`, `back()`, `pop_front()`, `pop_back()`, `len()`, `empty()`. |

A pop returns the removed value. Taking an element from an empty heap, deque or ordered set traps. Hash tables use randomized open addressing with linear probing and backward-shift deletion. Tuple keys work directly, for example `visits = HashMap.new<(int,int),int>()` and `visits[(r,c)] += 1`. Ordered collections use balanced trees.

## Connectivity and ranges

- `DSU.new(n)` starts with one component per vertex. `unite(a,b)` returns true on a merge. Use `find(i)`, `same(a,b)`, `size(i)` and `components()` to query it.
- `Fenwick.new(n)` starts at zero. `add(i,delta)` applies a point update. `prefix(r)` sums indices before r. `sum(l,r)` returns the sum from l through r−1.
- `SegTree.new(n)` starts at zero, or use `SegTree.new(a)` to build from an integer array in linear time. `set(i,x)` replaces one value and `sum(l,r)` uses the same range convention as Fenwick.
- `BitSet.new(n)` stores n bits in 64-bit words. Use `get(i)`, `set(i)`, `set(i,false)`, `flip(i)`, `len()` and `count()`. Counting scans the words.

Tree sums check signed overflow. Negative sizes, invalid ranges and out-of-bounds indices trap.

## Integer math

| Function | Result |
| --- | --- |
| `gcd(a,b)`, `lcm(a,b)` | Nonnegative greatest common divisor or least common multiple. |
| `floor_div(a,b)`, `ceil_div(a,b)` | Signed quotient rounded toward negative or positive infinity. |
| `pow(a,e)`, `pow_mod(a,e,m)` | Exponentiation by squaring with nonnegative e. The modular variant requires positive m and uses 128-bit products. |
| `popcount(x)`, `clz(x)`, `ctz(x)` | Ones, leading zeros or trailing zeros in the 64-bit representation of an int or u64. Both zero counts return 64 for zero. |

Use `mod.new<998244353>(x)` for a compile-time modulus or `ModInt.new(x,m)` for a runtime modulus. Both normalize negative values, accept moduli from 2 through 4294967295, and support addition, subtraction, multiplication and division with matching moduli. Runtime multiplication uses Barrett reduction. `x.pow(e)` accepts a nonnegative exponent, `x.inv()` computes an inverse, and `x.value()` and `x.mod()` return integers. Division and inversion trap on noninvertible divisors.

Use `bigint.new(123)` or `bigint.new("-123456789012345678901234567890")` for arbitrary precision. Wrap a large input token with `bigint.new(read<str>())`. Operands must both be bigints. Arithmetic includes `+`, `-`, `*`, `/`, and `%`. Quotients truncate toward zero. Use `.str()` for decimal text or print the value directly. Multiplication uses the schoolbook algorithm, and division by a multi-limb value uses long division.

## Searching and strings

```text
target = 17;
fn enough(i: int) -> bool { return i*i >= target; }
println(first_true(0,100,enough));
```

The example prints `5`. Pass an inline lambda (e.g. `first_true(0, 100, |i| i * i >= target)`) or a named predicate taking one `int` and returning `bool`. For a false-to-true transition, `first_true(l,r,pred)` returns the first matching index or r. For a true-to-false transition, `last_true(l,r,pred)` returns the last matching index or l−1. The latter traps if the missing-result sentinel would underflow.

String indices and match positions count bytes. `s.chars()` (also available as `chars(s)`) decodes UTF-8 into a `[char]` and traps on invalid UTF-8. Iterating directly over a string also yields `char` values. `kmp(text,pattern)` returns all starting positions, including overlaps. The empty pattern matches at every boundary. `prefix_function(s)` returns the length of the longest proper prefix that ends at each position, and `z_function(s)` returns prefix match lengths starting at each position with the first entry set to zero.

## Sorted arrays and array utilities

`a.sort()` (or `sort(a)`) sorts in place in ascending order, and `a.sort(|x, y| ...)` sorts in place with a custom comparator (supporting any element type, including custom structs). `reverse(a)` reverses the array in place. On a sorted array `lower_bound(a,x)` gives the first index with value at least x, and `upper_bound(a,x)` gives the first index with value greater than x. Both return `a.len()` when no element qualifies. Their difference counts occurrences of x.

`Vec<T>` and `[T; N]` also provide `.count(x_or_pred)`, `.filter(pred)`, `.map(f)`, `.min()`, and `.max()`.

## Input, regular expressions and integer roots

`read<int>(n)` returns once the nth integer is complete. The numbers can span multiple lines. Use `print` for a partial line and `println` for a complete line. See [formatted strings](language.md#output-and-formatted-strings) for numeric formatting. For interactive problems, call `flush()` after printing a query so the judge sees it before you read the reply.

`has_next()` skips whitespace and checks for another token without consuming it. It waits until a token arrives or the input stream closes. Use `while has_next() { ... }` for inputs without a leading count. Read complete records inside the loop.

`regex_match(text,pattern)` tests the whole string. `regex_find_all(text,pattern)` collects non-overlapping matches into a string array. Both use the C++ ECMAScript grammar and trap on invalid patterns. `isqrt(n)` returns the integer floor of the square root and rejects negative inputs.

## Reusable object storage

`Pool.new<T>()` allocates stable slots in reusable slabs. Use `p = pool.new(value)` to obtain a `*T`, `pool.free(p)` to destroy the object and recycle its slot, and `pool.reset()` to destroy all remaining objects. `pool.len()` counts live objects. Allocation uses a free list. Free checks ownership by searching slab addresses. A freed pointer is invalid, even if a later allocation reuses its address. Reading a missing key in a map whose values are non-null pointers traps.
