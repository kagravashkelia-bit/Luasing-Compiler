#include <stdio.h>
long long collatz(long long n) {
    long long steps = 0, x = n;
    while (x != 1) {
        if (x % 2 == 0) x /= 2; else x = 3 * x + 1;
        steps++;
    }
    return steps;
}
int main(void) {
    long long total = 0;
    for (long long i = 1; i <= 100000; i++) total += collatz(i);
    printf("%lld\n", total);
    return 0;
}
