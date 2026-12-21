#include <stdio.h>
#include <stdint.h>
static long sum_loop(long n){ long i=0, acc=0; while(i<n){ acc += i*3%7; i++; } return acc; }
static long arr_work(long n){ static unsigned char buf[1024]; long i=0; while(i<n){ buf[i%1024] = (unsigned char)((i*31)%251); i++; } long h=0; i=0; while(i<1024){ h = (h*131 + buf[i]) % 1000003; i++; } return h; }
int main(void){ printf("%ld\n%ld\n", sum_loop(20000000), arr_work(20000000)); return 0; }
