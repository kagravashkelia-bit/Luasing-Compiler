/* AG01: luasing_init() idempotence with a single library object
   (ag01_lib_a). After mutating the global through set_a, a second
   luasing_init() must keep the mutated value: prints "a=11" then "a=99". */
#include <stdint.h>
#include <stdio.h>

extern void luasing_init(void);
extern int64_t get_a(void);
extern void set_a(int64_t v);

int main(void) {
    luasing_init();
    printf("a=%lld\n", (long long)get_a());
    set_a(99);
    luasing_init();
    printf("a=%lld\n", (long long)get_a());
    return 0;
}
