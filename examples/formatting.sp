// Enter a name and two floating-point measurements, e.g. Ada 12.5 15
name = read<str>();
start, finish = read<float, float>();
change = (finish - start) / start;

print(f"{name}: ");
println(f"{start:.2f} -> {finish:.2f} ({change:+.1%})");
