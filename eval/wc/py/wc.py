data = open("input.txt", "rb").read()
print(data.count(b"\n"))
print(len(data.split()))
print(len(data))
