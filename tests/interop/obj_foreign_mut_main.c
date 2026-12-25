/* AB03: C side of the plain foreign `mut` out-pointer test. */
#include <stdint.h>
#include <stdio.h>

void c_inc(int64_t *x) { *x += 1; }
void c_double(double *x) { *x *= 2.0; }

extern int64_t call_mut_integer(void);
extern double call_mut_real(void);

int main(void) {
    int64_t i = call_mut_integer();
    double r = call_mut_real();
    printf("mut_integer=%lld\n", (long long)i);
    printf("mut_real=%.1f\n", r);
    return (i == 42 && r == 4.0) ? 0 : 1;
}
