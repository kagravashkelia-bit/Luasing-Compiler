# Luasing library example (`.lsgh`)

A minimal Luasing library: the author writes the implementation in
`geometry.lsg` and, by hand, its public interface in `geometry.lsgh`.
The header starts with `namespace geometry`, so it may declare types,
constants and bodyless `task` signatures, but no task bodies.

- `geometry.lsgh` — the public interface consumers include.
- `geometry.lsg` — the implementation. It includes its own header, and
  tasks that are not declared there (here `square`) stay private.
- `main.lsg` — a consumer. It includes only the header and calls the
  library through the namespace (`geometry.length_squared(p)`); an
  unqualified call also works when only one included header declares
  the name.

Compile the consumer and the implementation together as separate
inputs; the linked program has exactly one `task main`:

```sh
lsgc examples/library/main.lsg examples/library/geometry.lsg \
    --target linux-x64 -o geometry_demo
./geometry_demo
```

Output:

```text
25
6
8
0
```

On Windows use `--target win-x64` and `-o geometry_demo.exe` instead.
