/*
 * libm bit-pattern probe.
 *
 * Build: cc -O2 -fno-builtin -ffp-contract=off -o libm_probe libm_probe.c -lm
 *
 * Prints one line per call: <function> <arg bits...> <result bits>, all
 * lowercase 16-digit hex. Run the same binary on the host and inside the
 * PrusaSlicer sandbox to compare glibc versions.
 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static double from_bits(uint64_t bits) {
    double value;
    memcpy(&value, &bits, sizeof value);
    return value;
}

static uint64_t to_bits(double value) {
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    return bits;
}

static void probe1(const char *name, double (*function)(double), uint64_t input) {
    printf("%s %016llx %016llx\n", name, (unsigned long long)input,
           (unsigned long long)to_bits(function(from_bits(input))));
}

static void probe2(const char *name, double (*function)(double, double),
                uint64_t first, uint64_t second) {
    printf("%s %016llx %016llx %016llx\n", name,
           (unsigned long long)first, (unsigned long long)second,
           (unsigned long long)to_bits(
               function(from_bits(first), from_bits(second))));
}

int main(void) {
    const uint64_t zeros = 0x0000000000000000ULL;
    const uint64_t half = 0x3fe0000000000000ULL;
    const uint64_t quarter = 0x3fd0000000000000ULL;
    const uint64_t one = 0x3ff0000000000000ULL;
    const uint64_t two_v = 0x4000000000000000ULL;
    const uint64_t three = 0x4008000000000000ULL;
    const uint64_t ten = 0x4024000000000000ULL;
    const uint64_t e = 0x4005bf0a8b145769ULL;
    const uint64_t pi = 0x400921fb54442d18ULL;
    const uint64_t neg_half = 0xbfe0000000000000ULL;
    const uint64_t neg_one = 0xbff0000000000000ULL;
    const uint64_t neg_two = 0xc000000000000000ULL;
    const uint64_t tiny = 0x3e7ad7f29abcaf48ULL; /* 1e-8 */
    const uint64_t near_zero = 0x0010000000000000ULL;
    const uint64_t big = 0x412e848000000000ULL; /* 1e6 */
    const uint64_t huge = 0x7e37e43c8800759cULL; /* 1e300 */
    const uint64_t small_huge = 0x01a56e1fc2f8f359ULL; /* 1e-300 */
    const uint64_t seven = 0x401c000000000000ULL;
    const uint64_t three_negative = 0xc008000000000000ULL;
    const uint64_t ten_negative = 0xc024000000000000ULL;
    const uint64_t seven_hundred = 0x4085e00000000000ULL;
    const uint64_t seven_hundred_negative = 0xc085e00000000000ULL;

    const uint64_t single_inputs[] = {
        zeros, half, quarter, one, two_v, three, ten, e, pi,
        neg_half, neg_one, neg_two, tiny, near_zero, big, huge,
        small_huge, seven, three_negative, ten_negative,
        seven_hundred, seven_hundred_negative,
    };
    for (size_t i = 0; i < sizeof single_inputs / sizeof single_inputs[0]; ++i) {
        probe1("sin", sin, single_inputs[i]);
        probe1("cos", cos, single_inputs[i]);
        probe1("tan", tan, single_inputs[i]);
    }
    for (size_t i = 0; i < sizeof single_inputs / sizeof single_inputs[0]; ++i) {
        probe1("acos", acos, single_inputs[i]);
        probe1("asin", asin, single_inputs[i]);
        probe1("log", log, single_inputs[i]);
        probe1("exp", exp, single_inputs[i]);
    }
    probe2("atan2", atan2, one, one);
    probe2("atan2", atan2, one, neg_one);
    probe2("atan2", atan2, neg_one, neg_one);
    probe2("atan2", atan2, zeros, one);
    probe2("atan2", atan2, tiny, big);

    probe2("pow", pow, two_v, ten);
    probe2("pow", pow, e, three);
    probe2("pow", pow, two_v, neg_two);
    probe2("pow", pow, ten, half);
    probe2("pow", pow, tiny, half);
    probe2("pow", pow, neg_two, three);

    probe2("hypot", hypot, three, 0x4010000000000000ULL); /* (3,4) */
    probe2("hypot", hypot, huge, huge);
    probe2("hypot", hypot, small_huge, small_huge);
    probe2("hypot", hypot, one, tiny);

    probe2("fmod", fmod, ten, three);
    probe2("fmod", fmod, ten_negative, three);
    probe2("fmod", fmod, huge, seven);
    probe2("fmod", fmod, one, tiny);
    return 0;
}
