#include <stdio.h>
int main(void) {
    unsigned char a[4] = {0};
    int i = 10;
    a[i] = 65;
    printf("wrote %d (no check)\n", a[i]);
    return 0;
}
