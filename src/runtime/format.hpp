// The compiler validates every specifier before emitting this descriptor.
struct SpFmt {
    char fill, align, sign, kind, grouping;
    bool alternate;
    uint32_t width;
    int precision;

    void pad(std::string& out, const std::string& s, size_t columns, bool numeric, size_t prefix = 0) const {
        size_t n = width > columns ? width - columns : 0;
        char a = align ? align : (numeric ? '>' : '<');
        size_t left = a == '<' ? 0 : a == '^' ? n/2 : n;
        size_t split = a == '=' ? prefix : 0;
        out.append(s, 0, split);
        out.append(left, fill);
        out.append(s, split);
        out.append(n - left, fill);
    }

    void text(std::string& out, const std::string& s) const {
        if (!width && precision < 0) { out += s; return; }
        // Count Unicode code points, not bytes. Never truncate a UTF-8 sequence.
        size_t columns = 0;
        for (size_t i = 0; i < s.size(); ++i) {
            if ((s[i] & 0xc0) == 0x80) continue;
            if (precision >= 0 && columns == (size_t)precision) {
                pad(out, s.substr(0, i), columns, false);
                return;
            }
            ++columns;
        }
        pad(out, s, columns, false);
    }

    void number(std::string& out, std::string digits, bool negative, const char* base = "", int group = 3) const {
        std::string prefix;
        if (negative) prefix = "-";
        else if (sign == '+' || sign == ' ') prefix += sign;
        if (alternate) prefix += base;
        if (grouping) {
            size_t end = group == 4 ? digits.size() : digits.find_first_not_of("0123456789");
            if (end == std::string::npos) end = digits.size();
            while (end > (size_t)group) {
                end -= group;
                digits.insert(end, 1, grouping);
            }
        }
        pad(out, prefix + digits, prefix.size() + digits.size(), true, prefix.size());
    }

    void integer(std::string& out, __int128 value) const {
        unsigned radix = kind == 'b' ? 2 : kind == 'o' ? 8 : (kind == 'x' || kind == 'X') ? 16 : 10;
        const char* prefix = radix == 10 ? "" : radix == 2 ? "0b" : radix == 8 ? "0o" : kind == 'X' ? "0X" : "0x";
        const char* alphabet = kind == 'X' ? "0123456789ABCDEF" : "0123456789abcdef";
        unsigned __int128 v = (unsigned __int128)value;
        if (value < 0) v = 0 - v;
        char buf[128];
        char* end = buf + sizeof buf;
        char* p = end;
        do { *--p = alphabet[v % radix]; v /= radix; } while (v);
        number(out, std::string(p, end), value < 0, prefix, radix == 10 ? 3 : 4);
    }
};
