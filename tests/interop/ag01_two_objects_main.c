/* AG01: C main linked with two Luasing library objects (ag01_lib_a and
   ag01_lib_b, in either order). One luasing_init() call must initialise the
   globals of both objects: prints "a=11 b=22". */
#include <stdint.h>
#include <stdio.h>

extern void luasing_init(void);
extern int64_t get_a(void);
extern int64_t get_b(void);

int main(void) {
    luasing_init();
    printf("a=%lld b=%lld\n", (long long)get_a(), (long long)get_b());
    return 0;
}
