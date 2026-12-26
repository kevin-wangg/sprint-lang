static inline void sp_fmt_float(std::string& out, double value, SpFmt spec) {
    double x = std::fabs(value);
    if (spec.kind == '%') x *= 100;
    std::string digits;
    if (!spec.kind && spec.precision < 0) {
        digits = sp_float_text(x);
    } else {
        // The verb comes from the validated, fixed set eEfFgG. Numeric
        // precision is limited to 1000, plus up to 309 whole decimal digits.
        char verb = spec.kind == '%' ? 'f' : spec.kind ? spec.kind : 'g';
        char fmt[] = {'%', '.', '*', verb, 0};
        char alternate[] = {'%', '#', '.', '*', verb, 0};
        char buf[1320];
        std::snprintf(buf, sizeof buf, spec.alternate ? alternate : fmt, spec.precision < 0 ? 6 : spec.precision, x);
        digits = buf;
    }
    if (spec.kind == '%') digits += '%';
    spec.number(out, digits, std::signbit(value));
}
