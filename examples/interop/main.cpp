// C++ side of the interop example: C++ only crosses the boundary through
// extern "C" (the generated luasing.h already wraps its prototypes).
#include <cstdint>
#include <cstdio>

#include "luasing.h"

int main() {
    luasing_init();
    std::printf("luasing_add=%lld\n", (long long)luasing_add(40, 2));
    std::printf("luasing_scale=%.2f\n", luasing_scale(1.5, 3.0));
    std::printf("luasing_popcount=%lld\n", (long long)luasing_popcount(0xFF));
    std::printf("luasing_roundtrip=%lld\n", (long long)luasing_roundtrip(10, 5));
    return 0;
}
