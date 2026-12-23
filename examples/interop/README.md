# Luasing ↔ C / Assembly / C++ (linux-x64)

This example shows the C ABI v1 boundary (`docs/abi-c-v1.md`) in action:

| File | Role |
|---|---|
| `luasing_interop.lsg` | Luasing code: `foreign task` calls into C (`c_add`) and assembly (`asm_popcount`), `export task` exposes `luasing_add`, `luasing_scale`, `luasing_popcount`, `luasing_roundtrip`. |
| `helper.c` | C helpers (`c_add`, `c_double_in_place`). |
| `helper.s` | GNU as (AT&T syntax): `asm_popcount`, argument in `%rdi`, result in `%rax`. |
| `main.cpp` | C++ `main`: includes the generated `luasing.h` (`extern "C"` guards), calls `luasing_init()` and the exported tasks. |

Everything is compiled on Linux x86-64 (or WSL) with `lsgc`, `gcc`, `g++`
and GNU `as`. The direct mode of `lsgc` is not involved here: the boundary
only exists in object mode (`--emit-object`).

## Commands

From the repository root:

```sh
mkdir -p build
./target/release/lsgc examples/interop/luasing_interop.lsg \
    --target linux-x64 --emit-object -o build/interop.o \
    --emit-header build/luasing.h
gcc -c examples/interop/helper.c -o build/helper_c.o
gcc -c examples/interop/helper.s -o build/helper_s.o
g++ -c examples/interop/main.cpp -I build -o build/main_cpp.o
g++ -o build/interop build/interop.o build/helper_c.o build/helper_s.o build/main_cpp.o
./build/interop
```

Expected output:

```text
luasing_add=42
luasing_scale=4.50
luasing_popcount=8
luasing_roundtrip=15
```

## Ownership rules

- `text` arguments are borrowed `const char *`; the callee neither frees nor
  stores them.
- Luasing's heap is its own arena: a Luasing pointer is never freed with C
  `free`, and a C pointer is never freed with Luasing's `free`.
- A trap in Luasing ends the process; it is not a C++ exception.
- V1 is single-threaded: call `luasing_init()` once from the thread that owns
  the process before the first exported task.
