#include <regex>
#include <string>
static std::regex sp_pattern(const std::string& pattern) {
    try { return std::regex(pattern); }
    catch (const std::regex_error&) { sp_trap("invalid regular expression"); }
}
static bool sp_regex_match(const std::string& text, const std::string& pattern) {
    return std::regex_match(text, sp_pattern(pattern));
}
static std::vector<std::string> sp_regex_find_all(const std::string& text, const std::string& pattern) {
    auto re = sp_pattern(pattern);
    std::vector<std::string> matches;
    for (std::sregex_iterator it(text.begin(), text.end(), re), end; it != end; ++it)
        matches.push_back(it->str());
    return matches;
}
