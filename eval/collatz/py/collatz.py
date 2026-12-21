def collatz(n):
    steps = 0
    x = n
    while x != 1:
        if x % 2 == 0:
            x //= 2
        else:
            x = 3 * x + 1
        steps += 1
    return steps

total = 0
for i in range(1, 100001):
    total += collatz(i)
print(total)
