#include <stdio.h>
#include <stdlib.h>
int main(void) {
    const int n = 65536;
    unsigned char *c = calloc((size_t)n + 1, 1);
    int count = 0;
    if (!c) return 1;
    for (int i = 2; i <= n; i++) {
        if (!c[i]) {
            count++;
            for (long long j = (long long)i * i; j <= n; j += i) c[j] = 1;
        }
    }
    printf("%d\n", count);
    free(c);
    return 0;
}
