#include <algorithm>
#include <string>
static std::vector<int64_t> sp_prefix_function(const std::string& s) {
    std::vector<int64_t> pi(s.size());
    for (size_t i = 1; i < s.size(); ++i) {
        size_t j = pi[i-1];
        while (j && s[i] != s[j]) j = pi[j-1];
        pi[i] = j + (s[i] == s[j]);
    }
    return pi;
}
static std::vector<int64_t> sp_kmp(const std::string& s, const std::string& pattern) {
    auto pi = sp_prefix_function(pattern);
    std::vector<int64_t> hits;
    if (pattern.empty()) {
        for (size_t i = 0; i <= s.size(); ++i) hits.push_back(i);
        return hits;
    }
    for (size_t i = 0, j = 0; i < s.size(); ++i) {
        while (j && s[i] != pattern[j]) j = pi[j-1];
        if (s[i] == pattern[j]) ++j;
        if (j == pattern.size()) {
            hits.push_back(i+1-j);
            j = pi[j-1];
        }
    }
    return hits;
}
static std::vector<int64_t> sp_z_function(const std::string& s) {
    std::vector<int64_t> z(s.size());
    for (size_t i = 1, l = 0, r = 0; i < s.size(); ++i) {
        if (i < r) z[i] = std::min<size_t>(r-i, z[i-l]);
        while (i+z[i] < s.size() && s[z[i]] == s[i+z[i]]) ++z[i];
        if (i+z[i] > r) { l = i; r = i+z[i]; }
    }
    return z;
}
