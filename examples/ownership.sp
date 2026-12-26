fn append(mut row: [int], value: int) {
    row.push(value);
}

fn finish(move row: [int]) -> [int] {
    row.push(99);
    return row;
}

list = [[1], [2]];
original = list.clone();
for v in mut list {
    append(mut v, 42);
}
for v in list {
    println(v[0], v.last());
}
for v in move list {
    result = finish(move v);
    println(result.last());
}
println(original[0].len());
