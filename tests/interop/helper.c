#include <stdint.h>

int64_t c_add(int64_t a, int64_t b) { return a + b; }

int64_t c_sum8(int64_t a, int64_t b, int64_t c, int64_t d,
               int64_t e, int64_t f, int64_t g, int64_t h) {
    return a + b + c + d + e + f + g + h;
}

double c_scale(double x, double k) { return x * k; }

int64_t c_mix(int64_t a, double x, int64_t b, double y,
              int64_t c, int64_t d, int64_t e, int64_t f, int64_t g) {
    return a + b + c + d + e + f + g + (int64_t)(x * 10.0) + (int64_t)(y * 10.0);
}

void c_store(int64_t *p) { *p = 1234; }

uint8_t c_is_pos(int64_t x) { return x > 0 ? 1 : 0; }
