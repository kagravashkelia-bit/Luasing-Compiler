# Fixed-width integers and packed records (AA02)

This document fixes the semantics of the AA02 types before they are used:

## Types

| Type | Range | Memory width | Overflow | Comparison / division |
|---|---|---|---|---|
| `integer` | `-2^63 .. 2^63-1` | 8 | traps (74) as before | signed |
| `i64` | `-2^63 .. 2^63-1` | 8 | traps (same as `integer`) | signed |
| `u64` | `0 .. 2^64-1` | 8 | wraps modulo 2^64 | unsigned |
| `i32` | `-2^31 .. 2^31-1` | 4 | wraps modulo 2^32 (sign-extended) | signed |
| `u32` | `0 .. 2^32-1` | 4 | wraps modulo 2^32 | unsigned |
| `i16` | `-32768 .. 32767` | 2 | wraps modulo 2^16 (sign-extended) | signed |
| `u16` | `0 .. 65535` | 2 | wraps modulo 2^16 | unsigned |
| `i8` | `-128 .. 127` | 1 | wraps modulo 2^8 (sign-extended) | signed |
| `u8` | `0 .. 255` | 1 | wraps modulo 2^8 | unsigned |

`integer` keeps its exact old meaning (signed 64-bit, overflow traps).
`i64` has the same semantics as `integer`; `u64` is the wrapping unsigned
64-bit type.

- **Values are canonical**: a value of a fixed-width type always has its
  upper bits sign-extended (signed) or zero-extended (unsigned) in registers
  and 64-bit slots. When it is written to memory (record field, pointer
  target, global) only its exact width is written, and it is read back with
  the matching sign/zero extension.
- **Wrapping**: `+ - *` and unary `-` on fixed-width types wrap silently
  modulo the type width (the only "trap" that stays is division by zero).
  Narrow signed division is done in 64 bits and then canonicalized, so
  `i8(-128) / -1` wraps to `-128` instead of faulting.
- **Division by zero** traps with trap 73/74 (the usual division trap) for
  every integer type, including `u64`.
- **Comparisons** use signed conditions for `i8/i16/i32/i64/integer` and
  unsigned conditions for `u8/u16/u32/u64`.
- **Bit operations** (`& | ^ << >>`) wrap and canonicalize like arithmetic;
  right shift is logical (`shr`) for unsigned and arithmetic (`sar`) for
  signed.
- **No implicit conversions**: two operands must have the same fixed type.
  Mixing widths needs an explicit cast (`x as u16`). The only exception is an
  integer literal whose value fits in the fixed type: `make x: u8 = 200` and
  `x + 1` work, while `make x: u8 = 300`, `x + int_var` and
  `make y: u16 = x` (u8) are rejected with a diagnostic.
- **Casts** (`as`) between any integer types truncate or extend explicitly
  (`big as u8` keeps the low 8 bits; `n as integer` sign/zero-extends).
  `real` can be cast from/to fixed integers; `pointer` cannot be cast
  directly to a fixed integer (cast through `integer`).
- **C boundary**: fixed-width integers do not cross the ABI C v1 boundary
  (`foreign`/`export`) — cast to `integer` at the boundary (diagnostic with
  help). The boundary still uses `int64_t`.
- Literals are lexed as signed 64-bit values, so `u64` literals are limited
  to `0 .. 2^63-1`; build larger values with arithmetic/casts
  (for example `make e: u64 = 0; e = e - 1`).

## `packed record`

`packed record Name ... end` (and `packed union`) lays fields out with no
alignment padding and no trailing padding: the size is the exact sum of the
field widths and every field starts where the previous one ends. `sizeof`
reports the exact size.

```lsg
packed record Segment
    limit_lo: u16      # offset 0, 2 bytes
    base_lo: u16       # offset 2, 2 bytes
    base_mid: u8       # offset 4, 1 byte
    access: u8         # offset 5, 1 byte
    limit_flags: u8    # offset 6, 1 byte
    base_hi: u8        # offset 7, 1 byte
end                    # sizeof(Segment) == 8
```

A normal `record` keeps its natural layout: the existing alignment rules for
records, pointers, arrays, `real`, `text` and `int[N]` fields (8 bytes) are
unchanged, and `i16/u16` align to 2, `i32/u32` to 4. `integer` fields keep
their historical alignment-1 layout so existing programs and their offsets
do not change.

Field reads and writes use the exact field width (1, 2, 4 or 8 bytes), so a
packed record can be filled field by field and copied as a whole.

## Tests

`tests/lang/fixed_widths.lsg` (wrapping, division, comparisons, casts,
literals), `tests/lang/packed_record.lsg` (exact `sizeof` and field offsets
for packed and natural records) and the rejection tests
`sec_fixed_u8_range`, `sec_fixed_neg_unsigned`, `sec_fixed_mix`,
`sec_fixed_assign`, `sec_fixed_to_int`, `sec_fixed_boundary` run in both
suites.
