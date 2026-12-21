#include <stdio.h>
int main(void) {
    FILE *f = fopen("input.txt", "rb");
    if (!f) return 1;
    unsigned char b;
    long n = 0, lines = 0, words = 0;
    int inword = 0;
    while (fread(&b, 1, 1, f) == 1) {
        n++;
        if (b == '\n') lines++;
        if (b == ' ' || b == '\n' || b == '\t' || b == '\r') inword = 0;
        else if (!inword) { words++; inword = 1; }
    }
    fclose(f);
    printf("%ld\n%ld\n%ld\n", lines, words, n);
    return 0;
}
