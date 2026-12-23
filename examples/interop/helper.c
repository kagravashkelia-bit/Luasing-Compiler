/* C side of the interop example: one integer and one out-pointer helper.
   ABI C v1: integer is int64_t, boolean is uint8_t (0/1). */
#include <stdint.h>

int64_t c_add(int64_t a, int64_t b) { return a + b; }

int64_t c_double_in_place(int64_t *p) {
    *p *= 2;
    return *p;
}
