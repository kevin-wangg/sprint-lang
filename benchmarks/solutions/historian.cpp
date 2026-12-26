#include <algorithm>
#include <cstdlib>
#include "fast_input.hpp"
#include <vector>

int main() {
    Input input;
    std::vector<long long> left, right;
    long long a, b;
    while (input.read(a) && input.read(b)) {
        left.push_back(a);
        right.push_back(b);
    }
    std::sort(left.begin(), left.end());
    std::sort(right.begin(), right.end());
    long long distance = 0;
    for (size_t i = 0; i < left.size(); ++i)
        distance += std::abs(left[i] - right[i]);
    std::printf("%lld\n", distance);
}
