static inline double sp_scan_float(const std::string& s, size_t& pos) {
    const char* start = s.c_str() + pos;
    char* end;
    double value = std::strtod(start, &end);
    if (end == start) sp_trap("invalid float input");
    pos += (size_t)(end - start);
    return value;
}
static inline double sp_parse_float(const std::string& s) {
    size_t pos = 0;
    double value = sp_scan_float(s, pos);
    while (pos < s.size() && (s[pos] == ' ' || s[pos] == '\t' || s[pos] == '\r' || s[pos] == '\n')) ++pos;
    if (pos != s.size()) sp_trap("invalid float input");
    return value;
}
