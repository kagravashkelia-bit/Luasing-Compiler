#include <stdio.h>
#include <stdint.h>
static long bytes_work(long n){ static unsigned char buf[1024]; long i=0; while(i<n){ buf[i%1024] = (unsigned char)((i*31)%251); i++; } long h=0; i=0; while(i<1024){ h = (h*131 + buf[i]) % 1000003; i++; } return h; }
static long ints_work(long n){ static long buf[1024]; long i=0; while(i<n){ buf[i%1024] = (i*31)%251; i++; } long h=0; i=0; while(i<1024){ h = (h*131 + buf[i]) % 1000003; i++; } return h; }
int main(void){ printf("%ld\n%ld\n", bytes_work(20000000), ints_work(20000000)); return 0; }
