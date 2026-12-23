#include <stdio.h>
#include <stdint.h>
extern void luasing_init(void);
extern int64_t luasing_add(int64_t, int64_t);
extern double luasing_scale(double);
extern uint8_t luasing_bool(uint8_t);
extern void luasing_out(int64_t *);
extern int64_t luasing_check(void);

int main(void) {
    luasing_init();
    printf("add=%lld\n", (long long)luasing_add(40, 2));
    printf("scale=%.1f\n", luasing_scale(2.25));
    printf("bool=%u\n", (unsigned)luasing_bool(1));
    int64_t v = 5;
    luasing_out(&v);
    printf("out=%lld\n", (long long)v);
    printf("check=%lld\n", (long long)luasing_check());
    return 0;
}
