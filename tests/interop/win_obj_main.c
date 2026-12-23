/* Z05: C main used by the Windows suite to link the COFF object and run it.
   ext_add is the foreign symbol the Luasing object leaves undefined. */
#include <stdint.h>
#include <stdio.h>

int64_t ext_add(int64_t a, int64_t b) { return a + b + 100; }

extern void luasing_init(void);
extern int64_t win_add(int64_t, int64_t);
extern int64_t win_helper(int64_t);

int main(void) {
    luasing_init();
    printf("win_add=%lld\n", (long long)win_add(1, 2));
    printf("win_helper=%lld\n", (long long)win_helper(21));
    return 0;
}
