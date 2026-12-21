n = 65536
c = bytearray(n + 1)
count = 0
for i in range(2, n + 1):
    if not c[i]:
        count += 1
        c[i*i:n+1:i] = b"\x01" * (((n - i*i) // i) + 1)
print(count)
