#include <stdint.h>
#include <stdio.h>

typedef int64_t (*cb_t)(int64_t, double, int64_t *);

int64_t c_apply(cb_t f, int64_t a, double x, int64_t *out) {
    return f(a, x, out);
}

extern void luasing_init(void);
extern int64_t run_callback(void);

int main(void) {
    luasing_init();
    printf("cb=%lld\n", (long long)run_callback());
    return 0;
}
