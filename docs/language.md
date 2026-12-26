# Writing a Sprint solution

Save source as a UTF-8 `.sp` file. Statements are terminated by semicolons (`;`), while block constructs (`fn`, `struct`, `if`, `for`, `while`, `@unchecked`, `stress`) and tail expressions in functions, `if`/`else` expressions, and lambdas omit them. Use `//` for a line comment, `///` for a doc comment, and `/* ... */` for a block comment.

## Read an array and find the cheapest pair

This program finds the smallest sum of two adjacent elements. The input starts with the number of elements, which must be at least two.

```text
n = read<int>();
a = read<int>(n);
assert n >= 2;
best = a[0] + a[1];
for i in 2..n {
    chmin(best, a[i-1] + a[i]);
}
println(best);
```

On input `5 4 2 8 -1 3` the answer is `2`. The first assignment declares a mutable variable. Use `val n = read<int>();` for an immutable binding or `x: i128 = 0;` for an explicit type. Use `_` as a discard wildcard in assignments (`_ = expr;`), tuple unpacks (`_, b, _ = t;`), `for` loops (`for _ in 0..n`), and function parameters (`fn f(_: int, _: str)`). `chmin` and `chmax` update their first argument when the candidate improves it and return whether it changed.

- `0..n` excludes n. `1..=n` includes n. Loop directly over a collection with `for x in a { ... }`, or destructure tuple elements with `for u, w in edges { ... }` (or `for (u, w) in edges { ... }`).
- `a[0]` is the first element. `a[^1]` and `a.last()` are the last. A negative index, an invalid shift count or checked arithmetic overflow traps. `@unchecked` transfers responsibility for valid arithmetic and indexing to the caller.
- `[x; n]` (or `Vec.new<T>(fill, n)`) creates a dynamic array of type `[T]` (an alias for `Vec<T>`). Nested arrays such as `[[0; w]; h]` have independent rows. For an empty array write `items: [int] = [];` or `items = Vec.new<int>();`, then use `items.push(3);` and `items.pop();`.
- `Vec<T>` and `[T; N]` also provide `.sort()` / `.sort(cmp)`, `.count(x_or_pred)`, `.filter(pred)`, `.map(f)`, `.min()`, and `.max()`.
- `read<int>(10)` returns as soon as whitespace or EOF ends the tenth integer. At a terminal, press Enter after the last number. Extra tokens remain available for the next read.
- `read<int, int>()` reads a pair in order. `read<str>()` reads one whitespace-delimited token. Assume well-formed contest input. Use `has_next()` to detect EOF and `flush()` after an interactive query.

## Output and formatted strings

`print` separates arguments with a space and leaves the line open. `println` does the same and ends the line. Use `println()` for a blank line. Output is buffered, so use `flush()` before waiting for an interactive reply.

```text
name = "Ada";
solved = 7;
ratio = solved / 8.0;
print(f"{name}: ");
println(f"{solved:02d}/08 ({ratio:.1%})");
```

This prints `Ada: 07/08 (87.5%)` on one line. See the [runnable example](../examples/formatting.sp) for a version that reads measurements.

An f-string produces a regular `str`. Prefix either quote style with `f`, as in `f"{a[i]}"` or `f'{x + y}'`. Each field contains a Sprint expression evaluated once, from left to right. Write `{{` and `}}` for literal braces. A trailing equals sign includes the expression in the output, so `f"{solved=}"` gives `solved=7`.

| Expression | Result |
| --- | --- |
| `f"{3.14159:.2f}"` | `3.14` |
| `f"{12.5:+08.2f}"` | `+0012.50` |
| `f"{1250:.2e}"` | `1.25e+03` |
| `f"{255:#06x}"` | `0x00ff` |
| `f"{7:08b}"` | `00000111` |
| `f"{1000000:,}"` | `1,000,000` |
| `f"{name:*^7}"` | `**Ada**` |

Sprint supports literal format specifications. Use `<`, `>`, or `^` for alignment, optionally preceded by an ASCII fill character. String widths and precision count Unicode code points. Integers support `d`, `b`, `o`, `x`, and `X`. Use `#` for a base prefix. Floating-point formats include `f`, `e`, `g`, their uppercase forms, and `%`. Numeric precision is limited to 1,000 digits. Python conversion flags such as `!r` and dynamic widths are unsupported.

`print` and `println` also accept dynamic vectors, fixed arrays, `HashMap`, `OrderedMap`, `HashSet`, and `OrderedSet`. Vectors use `[1, 2]`, maps use `{1: "one", 2: "two"}`, and sets use `{1, 2}`. Nesting is supported, and strings and characters inside a collection are quoted, with escapes such as `\n` shown explicitly. Ordered collections use their key or element order. Hash maps and sets sort their keys before output, so their printed form is deterministic across runs. The same representation is available in f-strings, including alignment and width.

```text
values = [1, 2];
labels = OrderedMap.new<int, str>();
labels[2] = "two";
labels[1] = "one";
seen = OrderedSet.new<int>();
seen.insert(2);
seen.insert(1);
println(values);
println(labels);
println(seen);
println(f"{values} / {labels}");
```

This prints `[1, 2]`, `{1: "one", 2: "two"}`, `{1, 2}`, and `[1, 2] / {1: "one", 2: "two"}` on separate lines. A collection is printable when its element types are printable; user-defined structs are not currently printable.

## Floating-point numbers

`float` is a 64-bit floating-point number. Write `0.5`, `.5`, or `5e-1`. Use `read<float>()`, `read<float>(n)`, `parse_float(text)`, or a `{float}` field in `scan`.

An integer mixed with a float converts to float. For example, `5 / 2` gives `2`, while `5 / 2.0` gives `2.5`. Use `a as float / b` for a floating-point ratio of integer variables. Large integers can lose precision when converted. A cast such as `-3.75 as int` truncates toward zero. Checked casts trap on non-finite or out-of-range results. Floating-point arithmetic follows IEEE 754, including infinities and NaN.

Use `sqrt`, `floor`, `ceil`, and `round` for floating-point results. `round` rounds halfway values away from zero. `abs`, `min`, `max`, `chmin`, and `chmax` also accept floats.

## Characters and strings

`char` is a Unicode scalar value. Character literals use single quotes and accept any Unicode character, including `'é'` and `'🌍'`, along with `'\n'`, `'\t'`, `'\r'`, `'\\'`, `'\''`, and `'\0'`.

Call `text.chars()` or `chars(text)` to split a string into a `[char]`. Direct iteration over a string also yields its characters in order.

```text
word = "café🌍";
letters: [char] = word.chars();
for c in word {
    print(c);
}
println();
println(letters.len(), letters[3], 'é' as int);
println('a' + 2, 'c' - 'a');
```

This prints `café🌍` on one line, then `5 é 233` and `c 2`. Indexing a string with `s[i]` returns a `char` (byte-indexed for O(1) access; use `s[i] as int` for the raw byte value). `.len()` and match positions also count UTF-8 bytes. Use `.chars()` or `for c in s` when an algorithm should work in Unicode characters rather than bytes.

Characters compare by Unicode scalar value. `char - char` produces an `int`, and `char + int`, `int + char`, and `char - int` produce a `char`. A result that is not a Unicode scalar value traps. Explicit casts convert between `char` and integer types; an invalid cast traps as well. `.chars()` and `read<char>()` trap on malformed UTF-8. Characters can be printed directly, formatted like strings, stored in arrays and collections, and used as ordered or hashed map keys.

## Functions, lambdas, and ownership

```text
fn bump(mut a: [int]) {
    a[0] += 1;
}

fn twice<T>(x: T) -> T { x + x }

values = [3, 5];
tmp = values.copy();
bump(mut tmp);
bump(mut values);
println(values[0], twice<int>(values[1]));
```

This prints `4 10`. The first call updates a copy. The second updates the original. Functions can omit `return` and `;` on a final tail expression (`fn twice<T>(x: T) -> T { x + x }`). `if`/`else` can also be used as an expression when both branches end with a value expression (`best = if a > b { a } else { b };`).

Inline lambdas use Rust-style pipe syntax (`|x, y| x > y`, `|| 42`, or `|x: int| { t = x + 1; t * 2 }`) and capture outer variables automatically. Function types are written `fn(T1, T2) -> R`. Parameter types are inferred from context in calls like `nums.sort(|a, b| a > b)`, `nums.filter(|x| x > 0)`, `nums.map(|x| x * 2)`, and `first_true(0, n, |x| x * x >= target)`.

Scalars and ordinary structs have value semantics. Use `mut` on both the parameter and the argument to update a caller’s variable in place.

Dynamic arrays, strings and owning collections follow these rules.

| Intent | Function parameter | Call | Loop |
| --- | --- | --- | --- |
| Read | `v: [int]` | `f(a)` | `for v in list` |
| Edit in place | `mut v: [int]` | `f(mut a)` | `for v in mut list` |
| Take ownership | `move v: [int]` | `f(move a)` | `for v in move list` |

For a nested array, `for v in mut list { v.push(42); }` appends to every original row. Keep the outer array unchanged during the loop. A consuming loop takes the whole array, even if you break early. Strings support read-only character iteration.

Assigning `b = a` transfers ownership of a dynamic array. You can also spell this `b = move a`. Assign a new value to `a` before using it again. Returning an owned array or pushing it into another array transfers ownership too. Use `b = a.clone()` or `b = a.copy()` to keep independent arrays. For a borrowed row use `row = list[i].copy()`. See the [ownership example](../examples/ownership.sp).

The compiler checks direct borrows conservatively. For example, passing two elements of the same array to a call that mutates one can be rejected even if the indices differ. Raw pointers remain the programmer’s responsibility.

Nested functions can capture earlier bindings. Use `@deep` before a recursive function when the call depth may exceed the available stack. See the [graph example](../examples/connected_components_deep.sp).

A fixed array type such as `[int; 26]` stores its elements inline. Initialize it with exactly that many values or a matching literal repeat count, as in `counts: [int; 26] = [0; 26];`. Fixed arrays support `.len()`, `.empty()`, `.last()`, `.sort()`, `.count()`, `.filter()`, `.map()`, `.min()`, and `.max()`. Use a dynamic array for a length determined at runtime. Negative lengths trap before allocation.

For pointer-based structures, use `arena = Arena.new();` and allocate a struct with `arena.new(...)`. Field access through a pointer uses a dot. A `*Node?` can hold `null`. Test it before access, use `p?.value ?? 0` for a fallback, or use `p!` to trap if it is null.

Keep pointers within the lifetime of the storage they reference. Resetting an arena, freeing a pool slot or reallocating an array can invalidate a pointer. Raw pointer indexing carries no length metadata. See the [linked list](../examples/linked_list.sp) and [custom allocator-backed vector](../examples/custom_vec.sp).

## Puzzle input

```text
total = 0;
for line in lines() {
    x, y = scan(line, "X+{int}, Y+{int}");
    total += x + y;
    debug(x, y);
}
println(total);
```

For a line containing `X+12, Y+9` the contribution is 21. Use `blocks()` for groups separated by blank lines. For delimited text, combine string methods like `line.trim()` and `line.split(",")` with the free function `parse_int(...)`. Debug output goes to stderr and is removed by `--submission`.

## Dynamic programming and testing

Place `@memo(n+1, cap+1)` on a two-parameter function to reserve a flat table for indices 0 through n and 0 through cap. A bare `@memo` uses hashed keys. A nested function gets a fresh cache per enclosing call. Keep captured values stable. If an input changes, clear the cache with `dp.clear()` before calling it again. See [knapsack](../examples/knapsack_memo.sp).

For differential testing, define a fast implementation and a small reference implementation, then compare them in a `stress` block. Run [the maximum-subarray example](../examples/stress_demo.sp) with `sprint test examples/stress_demo.sp --seed 42`. A failing equality reports both outputs, a seed and the reduced choices. Replay using the reported seed. Shrinking is heuristic. It does not guarantee the smallest possible counterexample.
