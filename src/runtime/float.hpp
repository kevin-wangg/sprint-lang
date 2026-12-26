// Shortest round-trippable decimal, retaining the distinction between 2 and 2.0.
static inline size_t sp_float_to_buf(double value, char* buf, size_t cap) {
    auto end = std::to_chars(buf, buf + cap - 2, value, std::chars_format::general).ptr;
    size_t n = size_t(end - buf);
    if (std::isfinite(value)) {
        bool has_dot_or_exp = false;
        for (size_t i = 0; i < n; ++i) {
            if (buf[i] == '.' || buf[i] == 'e' || buf[i] == 'E') {
                has_dot_or_exp = true;
                break;
            }
        }
        if (!has_dot_or_exp) {
            buf[n++] = '.';
            buf[n++] = '0';
        }
    }
    return n;
}
static inline std::string sp_float_text(double value) {
    char buf[64];
    return std::string(buf, sp_float_to_buf(value, buf, sizeof buf));
}
