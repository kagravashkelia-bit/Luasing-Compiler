// C++ side of the Windows interop example: only extern "C" crosses the
// boundary (the generated luasing.h already wraps its prototypes).
#include <cstdint>
#include <cstdio>

#include "luasing.h"

int main() {
    luasing_init();
    std::printf("luasing_add=%lld\n", (long long)luasing_add(40, 2));
    std::printf("luasing_scale=%.2f\n", luasing_scale(1.5, 3.0));
    std::printf("luasing_from_asm=%lld\n", (long long)luasing_from_asm(0xFF));
    std::printf("luasing_roundtrip=%lld\n", (long long)luasing_roundtrip(10, 5));
    std::printf("luasing_c_scale=%.2f\n", luasing_c_scale(2.0, 3.5));
    std::printf("luasing_c_mix=%lld\n", (long long)luasing_c_mix());
    return 0;
}
