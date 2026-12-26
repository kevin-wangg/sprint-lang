// These two contest tasks contain only nonnegative decimal inputs.
#include <cstdio>

class Input {
    char buffer[65536];
    size_t pos = 0, end = 0;

    int next() {
        if (pos == end) {
            end = std::fread(buffer, 1, sizeof buffer, stdin);
            pos = 0;
            if (!end) return EOF;
        }
        return buffer[pos++];
    }

public:
    bool read(long long& value) {
        int c;
        do { c = next(); } while (c != EOF && c <= ' ');
        if (c == EOF) return false;
        value = 0;
        while (c >= '0' && c <= '9') {
            value = 10 * value + c - '0';
            c = next();
        }
        return true;
    }
};
