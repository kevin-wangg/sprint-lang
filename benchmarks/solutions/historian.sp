// Advent of Code 2024, day 1, part 1. Read pairs until EOF.
left: [int] = [];
right: [int] = [];
while has_next() {
    a, b = read<int,int>();
    left.push(a);
    right.push(b);
}
sort(left);
sort(right);
distance = 0;
for i in 0..left.len() {
    distance += abs(left[i] - right[i]);
}
println(distance);
