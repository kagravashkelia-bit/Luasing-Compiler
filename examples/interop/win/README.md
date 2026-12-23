# Luasing ↔ C / Assembly / C++ on Windows (win-x64)

The Microsoft x64 side of the C ABI v1 boundary (`docs/abi-c-v1.md`):

| File | Role |
|---|---|
| `luasing_interop.lsg` | Luasing: `foreign task` into C (`c_add`, `c_scale`) and NASM (`asm_popcount`), and `export task` tasks called from C++. |
| `helper.c` | C helpers (`c_add`, `c_scale` with `double` in `xmm0`/`xmm1`). |
| `helper.asm` | NASM win64: `asm_popcount` (`popcnt rax, rcx`). |
| `main.cpp` | C++ `main` including the generated `luasing.h` (`extern "C"`). |

## Commands (from a shell with `gcc`, `g++` and `nasm` on PATH)

```sh
mkdir build
./target/release/lsgc examples/interop/win/luasing_interop.lsg \
    --target win-x64 --emit-object -o build/interop.obj \
    --emit-header build/luasing.h
gcc -c examples/interop/win/helper.c -o build/helper_c.o
nasm -f win64 examples/interop/win/helper.asm -o build/helper_asm.obj
g++ -c examples/interop/win/main.cpp -I build -o build/main_cpp.o
g++ -o build/interop.exe build/interop.obj build/helper_c.o build/helper_asm.obj build/main_cpp.o
./build/interop.exe
```

Expected output:

```text
luasing_add=42
luasing_scale=4.50
luasing_from_asm=8
luasing_roundtrip=15
luasing_c_scale=7.00
luasing_c_mix=35
```

The Windows suite (`tests/run_tests.ps1`) runs these steps when `gcc`,
`g++` and `nasm` are available (explicit SKIP otherwise). The same rules
hold as on Linux: `text` is borrowed, the Luasing heap is its own arena, a
trap ends the process, and call `luasing_init()` once before the first
exported task.
