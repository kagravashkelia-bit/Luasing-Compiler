#!/bin/bash
# run_tests_linux.sh - Luasing (lsgc) test suite for the linux-x64 target.
#
# Usage (from anywhere):
#   bash tests/run_tests_linux.sh
#
# Requires an lsgc binary that can emit linux-x64: pass its path with
# LSGC=/path/to/lsgc, or leave it unset to use ./lsgc (repo root) or the
# release binary under target/. The compiler itself may run on Windows or
# Linux; only the generated programs are executed here, so run this script
# on Linux (WSL works: the repo is reachable through /mnt/c/...).
set -u
root="$(cd "$(dirname "$0")/.." && pwd)"
tests="$root/tests"
out="$tests/out/linux"
pass=0
fail=0
failed=()

if [ -z "${LSGC:-}" ]; then
    for candidate in "$root/target/debug/lsgc" "$root/target/debug/lsgc.exe" \
        "$root/target/release/lsgc" "$root/target/release/lsgc.exe" \
        "$root/target/x86_64-pc-windows-gnu/release/lsgc.exe" \
        "$root/lsgc" "$root/lsgc.exe"; do
        if [ -x "$candidate" ]; then LSGC="$candidate"; break; fi
    done
fi
if [ -z "${LSGC:-}" ] || [ ! -x "$LSGC" ]; then
    echo "lsgc not found; build it (cargo build --release) or set LSGC=..." >&2
    exit 2
fi
echo "compiler: $LSGC"

# A Windows lsgc.exe can be run from WSL through interop, but it only
# understands Windows paths; convert them with wslpath. The generated
# programs are Linux ELF files, so they always run natively here.
win_compiler=0
if [ "$(head -c 2 "$LSGC")" = "MZ" ]; then win_compiler=1; fi
hostpath() {
    if [ "$win_compiler" = 1 ] && command -v wslpath >/dev/null; then
        wslpath -w "$1"
    else
        printf '%s' "$1"
    fi
}

rm -rf "$out"
mkdir -p "$out"

check() { # name expected actual
    if [ "$2" = "$3" ]; then
        pass=$((pass + 1))
        printf '  OK   %s\n' "$1"
    else
        fail=$((fail + 1))
        failed+=("$1")
        printf '  FAIL %s -> expected [%s] got [%s]\n' "$1" "$2" "$3"
    fi
}

compile() { # src dst -> 0 on success
    "$LSGC" "$(hostpath "$1")" --target linux-x64 -o "$(hostpath "$2")" >"$2.log" 2>&1
    local code=$?
    chmod +x "$2" 2>/dev/null
    return $code
}

# ---- language execution (expected output, one line per test) ----
declare -A expected=(
    [flow]='19|5|medium'
    [flow5]='10|8|3|0|9|1|10|0|1|2|99|6|zero|small|neg|other|1|six|0|2|12'
    [arith]='3|-3|1|-1|1048576|-4|15|9|-4|3'
    [nested_arith]='-126|100|363'
    [arrays]='6|112|7'
    [strs]='11|equal|AB'
    [assignexpr]='7|42'
    [recursion]='3628800|21'
    [constfold]='-3|-1|-1|-3|-7|0|3|-1|1|0|-4|-2|-3|1|-4611686018427387904|-2|0|6|15|folded|10|0|0|1'
    [printargs]='a1trueb|xfalsey|true|false|12truez'
    [compound]='22|7|0'
    [textops]='hello world|true|true|n=42|true|true|true|6|-1|01234'
    [bigframe]='42|7|99|0'
    [conversions]='x|123|-45|7|0|7|0|0|7|9223372036854775807|-9223372036854775808|true|true|true|true|48|1|16|ff|0|ffffffffffffffff|beef|fffffffffffffffe|101|0|1010'
    [split]='4|[a][bb][][ccc]|[]|[a][b][]|[abc]|[a][b]|[no separator]|2|0|1|2|1'
    [compare]='true|true|false|true|true|true|true|true|true|true|true|true|if ok'
    [intarrays]='10|-20|40|406|107|7|499500'
    [reals]='3.5|3|0.5|0.5|-1.5|1.5|true|true|150|1234.5|0.3'
    [mutscalar]='42|43|2.5|true|false|30|2|1|10|12|105'
    [consts]='42|luasing|true|7|7|8|9'
    [pointers]='10|20|25|26|10|3|30|2|false|true|true|true|5|true|hola|65|66|false|true|8|8|1|8|16|24|8'
    [heap]='false|false|10|20|30|40|false|0|0|200|90|90|90|false|18|123|true|true'
    [advanced]='7|17|20|33|1|9|2|9|1|99|16|99|2|7|24|65|16961|11|1|green|2|5|true|42|14|true|8'
    [records]='103|1|111|10|20|30|18|3|9|11|14|24'
)
echo '== language execution (linux-x64) =='
for name in "${!expected[@]}"; do
    if ! compile "$tests/lang/$name.lsg" "$out/$name"; then
        check "$name compiles" ok "error: $(head -1 "$out/$name.log")"
        continue
    fi
    actual="$("$out/$name" 2>&1 | tr '\n' '|' | sed 's/|$//')"
    code=$?
    check "$name exit code" 0 "$code"
    check "$name output" "${expected[$name]}" "$actual"
done

# ---- runtime traps (exit codes) ----
echo '== runtime traps (linux-x64) =='
declare -A traps=(
    [sec_oob]=70 [sec_oob_neg]=70 [sec_div0]=71 [sec_shift]=72
    [sec_div0_const]=71 [sec_rem0_const]=71 [sec_shift_const]=72
    [sec_min_div]=71 [sec_const_oob]=70 [sec_const_oob_neg]=70
    [sec_idx_overflow]=70 [sec_compound_div0]=71 [sec_compound_shift]=72
    [sec_index_text]=70
    [sec_int_oob]=70 [sec_int_oob_neg]=70 [sec_int_store_oob]=70 [sec_overflow]=74 [sec_stack]=75
    [sec_null]=76 [sec_double_free]=77
)
for name in "${!traps[@]}"; do
    if ! compile "$tests/security/$name.lsg" "$out/$name"; then
        check "$name compiles" ok "error: $(head -1 "$out/$name.log")"
        continue
    fi
    "$out/$name" >"$out/$name.stdout" 2>"$out/$name.stderr"
    code=$?
    check "$name aborts with ${traps[$name]}" "${traps[$name]}" "$code"
    check "$name prints one message" 1 "$(wc -l <"$out/$name.stderr")"
done

# ---- file and text API ----
echo '== file and text API (linux-x64) =='
cat >"$out/api.lsg" <<'LSG'
task main()
    make path: text = "tests/out/linux/api.txt"
    say(write_text_file(path, "hola mundo"))
    say(file_exists(path))
    make t: text = read_text(path)
    say(t)
    say(len(t))
    say(append_text(path, "!"))
    say(read_text(path))
    say(len(read_text("tests/out/linux/api_missing.txt")))
    make buf: bytes[32] = zero
    make n: integer = read_file(path, buf)
    say(n)
    say(to_text(buf))
    say(file_exists("tests/out/linux/api_missing.txt"))
end
LSG
if compile "$out/api.lsg" "$out/api"; then
    actual="$(cd "$root" && "$out/api" 2>&1 | tr '\n' '|' | sed 's/|$//')"
    check "file/text API" 'true|true|hola mundo|10|true|hola mundo!|0|11|hola mundo!|false' "$actual"
else
    check "file/text API compiles" ok "error: $(head -1 "$out/api.log")"
fi

# ---- filesystem, environment and time ----
echo '== filesystem, environment and time (linux-x64) =='
if compile "$tests/lang/fsenv.lsg" "$out/fsenv"; then
    actual="$(cd "$root" && LSGTEST=hello "$out/fsenv" tests/out/linux/fsdir 2>&1 | tr '\n' '|' | sed 's/|$//')"
    check "filesystem/env/time" '0|true|true|true|5|true|true|true|true|0|0|false|true|hello|0|true|5|true|true' "$actual"
else
    check "fsenv compiles" ok "error: $(head -1 "$out/fsenv.log")"
fi

# ---- arguments, system, stdin ----
echo '== arguments, system and stdin (linux-x64) =='
cat >"$out/misc.lsg" <<'LSG'
task main()
    say(argc())
    say(arg(1))
    say(arg(9))
    say(system("exit 3"))
    make buf: bytes[32] = zero
    make n: integer = read_line(buf)
    say(n)
    say(to_text(buf))
end
LSG
if compile "$out/misc.lsg" "$out/misc"; then
    actual="$(printf 'hola linea\n' | "$out/misc" uno 2>&1 | tr '\n' '|' | sed 's/|$//')"
    check "argc/arg/system/read_line" '2|uno||3|10|hola linea' "$actual"
else
    check "misc compiles" ok "error: $(head -1 "$out/misc.log")"
fi

# ---- text helpers from the prelude ----
echo '== text helpers (linux-x64) =='
cat >"$out/text.lsg" <<'LSG'
task main()
    make u: text = "hola" + " mundo"
    say(trim("  x  "))
    say(u)
    say(len(u))
    say(to_string(12345))
    say(replace("a-b-c", "-", ":"))
    say(upper("abc"))
    say(lower("ABC"))
    say(substr(u, 1, 4))
    say(slice(u, 5, 10))
end
LSG
if compile "$out/text.lsg" "$out/text"; then
    actual="$("$out/text" 2>&1 | tr '\n' '|' | sed 's/|$//')"
    check "text helpers" 'x|hola mundo|10|12345|a:b:c|ABC|abc|ola |mundo' "$actual"
else
    check "text helpers compile" ok "error: $(head -1 "$out/text.log")"
fi

echo
echo "result: $pass passed, $fail failed"
if [ "$fail" -gt 0 ]; then
    for n in "${failed[@]}"; do echo "  failure: $n"; done
    exit 1
fi
