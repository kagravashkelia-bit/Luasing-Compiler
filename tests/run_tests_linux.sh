#!/bin/bash
# run_tests_linux.sh - Luasing (lsgc) test suite for the linux-x64 target.
#
# Usage (from anywhere):
#   bash tests/run_tests_linux.sh
#
# Pass the compiler with LSGC=/path/to/lsgc; otherwise ./lsgc, then the
# release binary under target/, then debug. Generated programs are executed
# natively (run this script on Linux or WSL).
set -u
root="$(cd "$(dirname "$0")/.." && pwd)"
tests="$root/tests"
out="$tests/out/linux"
pass=0
fail=0
failed=()

if [ -z "${LSGC:-}" ]; then
    for candidate in "$root/target/release/lsgc" "$root/target/release/lsgc.exe" \
        "$root/target/x86_64-pc-windows-gnu/release/lsgc.exe" \
        "$root/target/debug/lsgc" "$root/target/debug/lsgc.exe" \
        "$root/lsgc" "$root/lsgc.exe"; do
        if [ -x "$candidate" ]; then LSGC="$candidate"; break; fi
    done
fi
if [ -z "${LSGC:-}" ] || [ ! -x "$LSGC" ]; then
    echo "lsgc not found; build it (cargo build --release) or set LSGC=..." >&2
    exit 2
fi
# Resolve a relative LSGC before changing to the repository root, so the
# script works from any working directory ("Usage (from anywhere)").
case "$LSGC" in
    /*) ;;
    *) LSGC="$(pwd)/$LSGC" ;;
esac
cd "$root" || exit 2
echo "compiler: $LSGC"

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
mkdir -p "$tests/out"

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

compile() { # src dst [extra compiler flags...] -> 0 on success
    local src="$1" dst="$2"
    shift 2
    "$LSGC" "$(hostpath "$src")" --target linux-x64 -o "$(hostpath "$dst")" "$@" >"$dst.log" 2>&1
    local code=$?
    chmod +x "$dst" 2>/dev/null
    return $code
}

# Run a program with a timeout, capturing stdout and stderr separately.
run_capture() { # exe [args...]
    timeout 10s "$@" >"$out/.run.out" 2>"$out/.run.err"
    run_code=$?
    run_out="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    run_err="$(cat "$out/.run.err")"
}

# ---- language execution (expected output, one line per test) ----
declare -A expected=(
    [flow]='19|5|medium'
    [flow5]='10|8|3|0|9|1|10|0|1|2|99|6|zero|small|neg|other|1|six|0|2|12'
    [arith]='3|-3|1|-1|1048576|-4|15|9|-4|3'
    [nested_arith]='-126|100|363|14|12|14|13|5000000021|5000000011|55000000000|-3|-3|-249|-3|-3|-249|true|0'
    [global_nest]='7'
    [local_later_type]='2'
    [ptr_compound_order]='11|9|10|10|11|3.5|7'
    [record_selfref]='3|16|42|7'
    [enum_alias]='3|7|10|20|10'
    [initializers]='3|7|7|5|hi|0|0|false|0|true|9'
    [and_or_not]='false|false|true|false|true|42'
    [nan_bool]='true|true|false|false|true'
    [trailing_commas]='3|7|6|9|true'
    [real_format]='1.7976931348623157e+308|4.9406564584124654e-324|-1.7976931348623157e+308|1e-300|1e+308|1e+16|0.0001|-0|1.2345678901234567e+20|2.2250738585072009e-308|NaN|inf|-inf'
    [utf8_invalid]='2|255|97|1|255|a|1|2|128|97|128|1|3|195|40|120|2|x|(|3|3|128|128|97|2|97|195|195|0|3|237|160|128|2|225|128512|1|6|192|128|244|128|1|255|SECRET-0123456789-abcdefghij'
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
    [casts_more]='255|255|true|false|false|true|65|ff|ab|A'
    [split]='4|[a][bb][][ccc]|[]|[a][b][]|[abc]|[a][b]|[no separator]|2|0|1|2|1'
    [compare]='true|true|false|true|true|true|true|true|true|true|true|true|false|false|true|true|if ok'
    [intarrays]='10|-20|40|406|107|7|499500'
    [reals]='3.5|3|0.5|0.5|-1.5|1.5|true|true|150|1234.5|0.3'
    [mutscalar]='42|43|2.5|true|false|30|2|1|10|12|105'
    [mutindex]='100'
    [global_bool]='true|false|yes'
    [expr_limit_ok]='400'
    [nested_when]='42'
    [big_record]='15728640'
    [give_literals]='42|1.5|-1.5|true|hi|v=3|true'
    [record_many]='5|10|65'
    [taskptr4]='100|10|true'
    [consts]='42|luasing|true|7|7|8|9'
    [pointers]='10|20|25|26|10|3|30|2|false|true|true|true|5|true|hola|65|66|false|true|8|8|1|8|16|24|8'
    [heap]='false|false|10|20|30|40|false|0|0|200|90|90|90|false|18|123|true|true|0|0'
    [heap_only_helpers]='65|true|true'
    [mem_negative]='0|0|1'
    [mut_record_escape]='42|7|99'
    [stack_align]='3|v=3|532'
    [features_doc]='7|a=3|5|two'
    [records_extra]='9|true|258|1|2|1'
    [record_local_frame]='7|42'
    [enum_extra]='20|blue'
    [heap_more]='true|0|true|true|true|55|true|55|true|1'
    [taskptr_more]='42'
    [global_misc]='2|hi!|true|9|7|99|7'
    [io_more]='0|hello|0|3|ABC'
    [advanced_alias]='65|66|67|5|12|20|3'
    [advanced]='7|17|20|33|1|9|2|9|1|99|16|99|2|7|24|65|16961|11|1|green|2|5|true|42|14|true|8'
    [records]='103|1|111|10|20|30|18|3|9|11|14|24'
)
echo '== language execution (linux-x64) =='
for name in "${!expected[@]}"; do
    if ! compile "$tests/lang/$name.lsg" "$out/$name"; then
        check "$name compiles" ok "error: $(head -1 "$out/$name.log")"
        continue
    fi
    run_capture "$out/$name"
    check "$name exit code" 0 "$run_code"
    check "$name output" "${expected[$name]}" "$run_out"
done

# ---- --triton optimization parity ----
echo '== --triton division parity (linux-x64) =='
if ! compile "$tests/lang/triton_div.lsg" "$out/triton_off"; then
    check "triton sweep compiles" ok "error: $(head -1 "$out/triton_off.log")"
elif ! compile "$tests/lang/triton_div.lsg" "$out/triton_on" --triton; then
    check "triton sweep compiles with --triton" ok "error: $(head -1 "$out/triton_on.log")"
else
    "$out/triton_off" >"$out/triton_off.out" 2>&1
    code_off=$?
    "$out/triton_on" >"$out/triton_on.out" 2>&1
    code_on=$?
    check "triton sweep exits with 0" "0 0" "$code_off $code_on"
    if cmp -s "$out/triton_off.out" "$out/triton_on.out"; then
        check "triton division matches default" ok ok
    else
        check "triton division matches default" ok "different output"
    fi
    check "triton sweep result count" 232 "$(wc -l <"$out/triton_off.out")"
fi
if compile "$tests/lang/constfold.lsg" "$out/cfold_off" && compile "$tests/lang/constfold.lsg" "$out/cfold_on" --triton; then
    "$out/cfold_off" >"$out/cfold_off.out" 2>&1
    "$out/cfold_on" >"$out/cfold_on.out" 2>&1
    if cmp -s "$out/cfold_off.out" "$out/cfold_on.out"; then
        check "triton constfold matches default" ok ok
    else
        check "triton constfold matches default" ok "different output"
    fi
else
    check "triton constfold compiles" ok "compile error"
fi

# ---- runtime traps (exit codes) ----
echo '== runtime traps (linux-x64) =='
declare -A traps=(
    [sec_oob]=70 [sec_oob_neg]=70 [sec_div0]=71 [sec_shift]=72
    [sec_div0_const]=71 [sec_rem0_const]=71 [sec_shift_const]=72
    [sec_min_div]=71 [sec_const_oob]=70 [sec_const_oob_neg]=70
    [sec_idx_overflow]=70 [sec_compound_div0]=71 [sec_compound_shift]=72
    [sec_index_text]=70
    [sec_int_oob]=70 [sec_int_oob_neg]=70 [sec_int_store_oob]=70
    [sec_mut_oob]=70 [sec_mut_oob_neg]=70
    [sec_overflow]=74 [sec_stack]=75 [sec_recursion]=75 [sec_arena]=73
    [sec_null]=76 [sec_double_free]=77 [sec_null_call]=76
    [sec_free_only]=77 [sec_bad_capacity]=77
    [sec_zero_capacity]=77 [sec_zero_capacity_realloc]=77
    [sec_forged_free]=77
)
for name in "${!traps[@]}"; do
    if ! compile "$tests/security/$name.lsg" "$out/$name"; then
        check "$name compiles" ok "error: $(head -1 "$out/$name.log")"
        continue
    fi
    timeout 10s "$out/$name" >"$out/$name.stdout" 2>"$out/$name.stderr"
    code=$?
    check "$name aborts with ${traps[$name]}" "${traps[$name]}" "$code"
    check "$name prints one message" 1 "$(wc -l <"$out/$name.stderr")"
done

if compile "$tests/syntax/a4_text_index_trap.lsg" "$out/a4_text_index_trap"; then
    timeout 10s "$out/a4_text_index_trap" >"$out/a4trap.out" 2>"$out/a4trap.err"
    check "a4_text_index_trap aborts with 70" 70 "$?"
    check "a4_text_index_trap prints one message" 1 "$(wc -l <"$out/a4trap.err")"
else
    check "a4_text_index_trap compiles" ok "compile error"
fi

# ---- compiler rejections ----
echo '== compiler rejections (linux-x64) =='
declare -A rejects=(
    [sec_ptr]='is not an array'
    [sec_ffi]="only 'task' functions"
    [sec_asm]='unknown function: asm'
    [sec_cmd]='__rt_vault_login'
    [sec_import]='unknown function: import'
    [sec_syscall]='unknown function: syscall'
    [sec_builtin_name]='reserved'
    [sec_deep]='nesting too deep'
    [sec_huge]='array too large'
    [sec_bigframe]='stack frame'
    [err_imut]='not mutable'
    [err_param]='not mutable'
    [fuzz_huge2]='out of range'
    [fuzz_bad_escape]='unknown escape'
    [fuzz_nul_str]='NUL'
    [fuzz_unterminated]='unclosed'
    [fuzz_index_nonint]='index must be'
    [fuzz_empty_file]='has no functions'
    [fuzz_only_comment]='has no functions'
    [sec_dup_fn]='duplicate task'
    [sec_rt_name]='unknown function: __rt_trap'
    [sec_fn_internal]='unknown function: __fn_0'
    [sec_assign_const]='not mutable'
    [sec_nothing_arg]='expected an expression'
    [sec_wrong_return]='return value: expected integer'
    [sec_if_int]="the 'when' condition must be 'boolean'"
    [sec_bool_shift]="only accept 'integer'"
    [sec_text_cmp]='same type'
    [sec_text_lt]='ordering comparisons only accept'
    [sec_expr_long]='expression too long (compiler limit: 512)'
    [sec_cast_long]='expression too long (compiler limit: 512)'
    [sec_when_long]='expression too long (compiler limit: 512)'
    [sec_bad_hex]='invalid \xNN escape'
    [sec_huge_record]='too large (compiler limit: 16 MiB)'
    [err_record_many]='P expects 5 initializer value(s)'
    [err_record_few]='P expects 5 initializer value(s)'
    [sec_tasktype_many]='at most 4 parameters per task type'
    [sec_tasktype_void]="a parameter cannot have type 'nothing'"
    [sec_tasktype_retarr]='a task type cannot return an array'
    [sec_call_main]='main cannot be called from the program'
    [sec_ffi_linux]='foreign tasks are only available on the win-x64 target'
    [sec_mut_record]="'mut' records are not supported"
    [sec_dup_case]="is already handled by another 'case'"
    [sec_invalid_cast]='cannot cast text to integer'
    [sec_taskptr_arith]='function pointers do not support arithmetic'
    [sec_global_taskptr]="a global pointer needs 'null' or 'zero'"
    [sec_too_many_params]='at most 4 parameters per function'
    [sec_main_params]='main cannot take parameters'
    [sec_missing_return]='must return a value on every path'
    [sec_old_fn]="use 'task' for functions"
    [sec_old_return]="use 'give'"
    [sec_old_if]="use 'when'"
    [sec_old_else]="use 'otherwise'"
    [sec_old_loop]="use 'repeat'"
    [sec_old_var]="use 'make' to declare a variable"
    [sec_old_function]="use 'task' for functions"
    [sec_alias_blowup]='expands to'
    [sec_alias_depth]='nested 65 levels deep (compiler limit: 64)'
    [sec_global_nest]='global initializer is nested too deeply (compiler limit: 96)'
    [sec_local_enum_name]="cannot be the enum 'Color'"
    [sec_local_record_name]="cannot be the record 'P'"
    [sec_record_selfvalue]='a record cannot contain itself by value; use pointer[P]'
    [sec_global_enum_int]="expected a member of enum 'E'"
    [sec_local_enum_int]="must be a member like 'E.<member>'"
    [sec_const_unsupported]="constants of type 'R' are not supported"
    [sec_union_init]="initialize a union through its first field 'i'"
    [sec_ffi_dup_param]="duplicate parameter 'a'"
    [sec_ffi_empty_dll]="the DLL name after 'foreign' cannot be empty"
    [sec_array_literal_size]='the array type declares 2 element(s) but the literal has 3'
    [sec_cast_bytes_type]='cannot cast bytes[4] to integer'
    [sec_fn_ret_array]="use a 'mut' array parameter"
    [sec_ffi_real]='foreign parameters support integer, boolean, text and pointer/task-pointer types'
    [sec_ffi_record]='foreign parameters support integer, boolean, text and pointer/task-pointer types'
    [sec_ffi_mut]="'mut' is not supported on foreign tasks"
    [sec_reserved_name]="'bool' is a reserved word and cannot be used as a name"
    [sec_foreign_type]="use 'boolean' as the type name"
    [sec_underscore]='underscores in numeric literals must be between two digits'
    [sec_real_underflow]='real literal underflows (out of range)'
    [sec_temp_assign]='cannot assign to a field of a temporary value'
    [sec_unicode_ident]='identifiers are ASCII only'
)
for name in "${!rejects[@]}"; do
    rm -f "$out/$name"
    if compile "$tests/security/$name.lsg" "$out/$name"; then
        check "rejects $name" "rejected" "compiled"
    elif grep -qF "${rejects[$name]}" "$out/$name.log"; then
        check "rejects $name" ok ok
    else
        check "rejects $name" "${rejects[$name]}" "$(head -1 "$out/$name.log")"
    fi
done

# ---- syntax tests ----
echo '== syntax tests (linux-x64) =='
declare -A syn=(
    [a1_multiline]=$'line one|line "two" with a quote|\tline three (tab)|true|a|b|hello world!'
    [a2_read_text]='true|true|hola mundo|10|false|0|0|hola mundo!|exists|missing|false|true|false'
    [a4_text_fns]='hola|||x  |  x|hola|hola|hola||a:b:c|abc|abc|HOLA, MUNDO!|hola, mundo!|true|true|false|97|99'
    [a5_bool]='yes|no|false|true|false|true|1|legacy'
)
for name in a1_multiline a2_read_text a4_text_fns a5_bool; do
    if ! compile "$tests/syntax/$name.lsg" "$out/syn_$name"; then
        check "syntax $name compiles" ok "error: $(head -1 "$out/syn_$name.log")"
        continue
    fi
    (cd "$root" && timeout 10s "$out/syn_$name" >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    actual="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    check "syntax $name exits with 0" 0 "$code"
    check "syntax $name output" "${syn[$name]}" "$actual"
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
    (cd "$root" && timeout 10s "$out/api" >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    actual="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    check "file/text API exit code" 0 "$code"
    check "file/text API" 'true|true|hola mundo|10|true|hola mundo!|0|11|hola mundo!|false' "$actual"
else
    check "file/text API compiles" ok "error: $(head -1 "$out/api.log")"
fi

# ---- filesystem, environment and time ----
echo '== filesystem, environment and time (linux-x64) =='
if compile "$tests/lang/fsenv.lsg" "$out/fsenv"; then
    (cd "$root" && LSGTEST=hello timeout 10s "$out/fsenv" tests/out/linux/fsdir >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    actual="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    check "filesystem/env/time exit code" 0 "$code"
    check "filesystem/env/time" '0|true|true|true|5|true|true|true|true|0|-1|-1|0|false|true|hello|0|true|5|true|true' "$actual"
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
    printf 'hola linea\n' | timeout 10s "$out/misc" uno >"$out/.run.out" 2>"$out/.run.err"
    code=$?
    actual="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    check "argc/arg/system/read_line exit code" 0 "$code"
    check "argc/arg/system/read_line" '2|uno||3|10|hola linea' "$actual"
else
    check "misc compiles" ok "error: $(head -1 "$out/misc.log")"
fi

# ---- linux file capacity, read_line and read_file ----
echo '== linux file capacity and read_line (linux-x64) =='
cat >"$out/linux_io.lsg" <<'LSG'
task main()
    make b: bytes[16] = zero
    b[0] = 65
    say(write_file("tests/out/linux/wf.bin", b, 100000))
    say(write_file("tests/out/linux/wf2.bin", b, -1))
    say(file_exists("tests/out/linux/wf.bin"))
    make a: bytes[64] = zero
    make c: bytes[64] = zero
    say(read_line(a))
    say(to_text(a))
    say(read_line(c))
    say(to_text(c))
    say(read_file("tests/lang/heap.lsg", b))
end
LSG
rm -f "$out/wf.bin" "$out/wf2.bin"
if compile "$out/linux_io.lsg" "$out/linux_io"; then
    (cd "$root" && printf 'uno\ndos\n' | timeout 10s "$out/linux_io" >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    actual="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    check "linux io exit code" 0 "$code"
    check "linux write_file capacity and read_line" '-4|-4|false|3|uno|3|dos|-2' "$actual"
else
    check "linux io compiles" ok "error: $(head -1 "$out/linux_io.log")"
fi

# ---- read_line: CRLF, LF and a full buffer ----
echo '== read_line CRLF, LF and buffer full (linux-x64) =='
if compile "$tests/lang/read_line.lsg" "$out/read_line"; then
    for feed in 'crlf' 'lf'; do
        if [ "$feed" = 'crlf' ]; then
            (cd "$root" && printf 'uno
dos
' | timeout 10s "$out/read_line" >"$out/.run.out" 2>"$out/.run.err")
        else
            (cd "$root" && printf 'uno
dos
' | timeout 10s "$out/read_line" >"$out/.run.out" 2>"$out/.run.err")
        fi
        code=$?
        actual="$(tr '
' '|' <"$out/.run.out" | sed 's/|$//')"
        check "read_line $feed exit code" 0 "$code"
        check "read_line $feed pipe" '3|uno|3|dos|-1' "$actual"
    done
else
    check "read_line compiles" ok "error: $(head -1 "$out/read_line.log")"
fi
if compile "$tests/lang/read_line_full.lsg" "$out/read_line_full"; then
    (cd "$root" && printf 'abcdef
' | timeout 10s "$out/read_line_full" >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    actual="$(tr '
' '|' <"$out/.run.out" | sed 's/|$//')"
    check "read_line buffer full exit code" 0 "$code"
    check "read_line buffer full continues" '3|abc|3|def|0' "$actual"
else
    check "read_line_full compiles" ok "error: $(head -1 "$out/read_line_full.log")"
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
    run_capture "$out/text"
    check "text helpers exit code" 0 "$run_code"
    check "text helpers" 'x|hola mundo|10|12345|a:b:c|ABC|abc|ola |mundo' "$run_out"
else
    check "text helpers compile" ok "error: $(head -1 "$out/text.log")"
fi

# ---- extra builtins: eprint/exit/sleep/read_password ----
echo '== extra builtins (linux-x64) =='
cat >"$out/builtins.lsg" <<'LSG'
task main()
    eprint("E")
    eprintln("P")
    say("out")
    sleep(-1)
    sleep(0)
    exit(7)
end
LSG
if compile "$out/builtins.lsg" "$out/builtins"; then
    timeout 10s "$out/builtins" >"$out/.run.out" 2>"$out/.run.err"
    code=$?
    out_b="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    err_b="$(tr '\n' '|' <"$out/.run.err" | sed 's/|$//')"
    check "eprint/exit code" 7 "$code"
    check "eprint stdout" 'out' "$out_b"
    check "eprint stderr" 'EP' "$err_b"
else
    check "builtins compiles" ok "error: $(head -1 "$out/builtins.log")"
fi
cat >"$out/pw.lsg" <<'LSG'
task main()
    make b: bytes[32] = zero
    make n: integer = read_password(b)
    say(n)
    say(to_text(b))
end
LSG
if compile "$out/pw.lsg" "$out/pw"; then
    printf 'secret\n' | timeout 10s "$out/pw" >"$out/.run.out" 2>"$out/.run.err"
    actual="$(tr '\n' '|' <"$out/.run.out" | sed 's/|$//')"
    check "read_password (pipe)" '|6|secret' "$actual"
else
    check "read_password compiles" ok "error: $(head -1 "$out/pw.log")"
fi

# ---- CLI behaviour ----
echo '== CLI behaviour (linux-x64) =='
$LSGC --help >"$out/.run.out" 2>&1; check "cli --help exit 0" 0 "$?"
check "cli --help text" ok "$(grep -q 'USAGE:' "$out/.run.out" && echo ok || echo missing)"
$LSGC --version >"$out/.run.out" 2>&1; check "cli --version exit 0" 0 "$?"
check "cli --version text" ok "$(grep -q 'lsgc 0.2.0' "$out/.run.out" && echo ok || echo missing)"
$LSGC --target bogus "$(hostpath "$tests/out/tmp/hello.lsg")" >"$out/.run.out" 2>"$out/.run.err"; check "cli invalid target exit 2" 2 "$?"
$LSGC --target bogus --help >"$out/.run.out" 2>"$out/.run.err"; check "cli invalid target before --help exit 2" 2 "$?"
cp examples/hola.lsg "$out/cli_hello.lsg"
$LSGC "$(hostpath "$out/cli_hello.lsg")" --target linux-x64 --target win-x64 >"$out/.run.out" 2>"$out/.run.err"; check "cli duplicate target exit 2" 2 "$?"
$LSGC "$(hostpath "$out/cli_hello.lsg")" --target=win-x64 "--output=$(hostpath "$out/cli_hello.exe")" >"$out/.run.out" 2>"$out/.run.err"
check "cli --output= compiles" 0 "$?"
cp examples/hola.lsg "$out/ext_win.lsg"
$LSGC "$(hostpath "$out/ext_win.lsg")" --target win-x64 >/dev/null 2>&1; check "cli default win extension" ok "$([ -f "$out/ext_win.exe" ] && echo ok || echo missing)"
cp examples/hola.lsg "$out/ext_uefi.lsg"
$LSGC "$(hostpath "$out/ext_uefi.lsg")" --target uefi-x64 >/dev/null 2>&1; check "cli default uefi extension" ok "$([ -f "$out/ext_uefi.efi" ] && echo ok || echo missing)"
cp examples/hola.lsg "$out/ext_lin.lsg"
$LSGC "$(hostpath "$out/ext_lin.lsg")" --target linux-x64 >/dev/null 2>&1; check "cli default linux extension" ok "$([ -f "$out/ext_lin" ] && echo ok || echo missing)"
head -c 9000000 /dev/zero | tr '\0' ' ' >"$out/huge.lsg"
$LSGC "$(hostpath "$out/huge.lsg")" --target linux-x64 -o "$(hostpath "$out/huge")" >"$out/.run.out" 2>"$out/.run.err"; check "cli >8 MiB exit 1" 1 "$?"
check "cli >8 MiB message" ok "$(grep -q '8 MiB' "$out/.run.err" && echo ok || echo missing)"
cp examples/hola.lsg "$out/cli_src.lsg"
ln "$out/cli_src.lsg" "$out/cli_hardlink" 2>/dev/null
if [ -f "$out/cli_hardlink" ]; then
    $LSGC "$(hostpath "$out/cli_src.lsg")" --target linux-x64 -o "$(hostpath "$out/cli_hardlink")" >"$out/.run.out" 2>"$out/.run.err"
    check "cli hardlink rejected" 2 "$?"
    check "cli hardlink source intact" ok "$(grep -q 'task main' "$out/cli_src.lsg" && echo ok || echo changed)"
fi
cp "$out/cli_hello.exe" "$out/atomic_out" 2>/dev/null || true
printf 'task main()\n    say(nope)\nend\n' >"$out/bad_cli.lsg"
if [ -f "$out/cli_hello.exe" ]; then
    before="$(sha256sum "$out/cli_hello.exe" | cut -d' ' -f1)"
    $LSGC "$(hostpath "$out/bad_cli.lsg")" --target win-x64 -o "$(hostpath "$out/cli_hello.exe")" >/dev/null 2>&1
    after="$(sha256sum "$out/cli_hello.exe" | cut -d' ' -f1)"
    check "failed compile keeps existing output" "$before" "$after"
fi

# ---- repository examples ----
echo '== repository examples (linux-x64) =='
if compile "$root/examples/hola.lsg" "$out/hola"; then
    run_capture "$out/hola"
    check "hello example exit code" 0 "$run_code"
    check "hello example output" 'hello, world|2 + 3 = 5' "$run_out"
else
    check "hello example compiles" ok "error: $(head -1 "$out/hola.log")"
fi
"$LSGC" "$(hostpath "$root/examples/arranque.lsg")" --target uefi-x64 -o "$(hostpath "$out/arranque.efi")" >"$out/arranque.log" 2>&1
check "arranque compiles for uefi-x64" 0 "$?"

echo
# ---- orphan test guard ----
# Every test file must be referenced by a table or a direct path in this
# runner, or be listed here with the reason it cannot run on Linux.
declare -A excluded_linux=(
    [lang/ffi]='foreign tasks are win-x64 only'
    [lang/ffi_args]='foreign tasks are win-x64 only'
    [lang/readpwd]='reads stdin; covered by the read_password pipe check'
    [lang/sleep_clamp]='Windows Sleep DWORD clamp test (Linux sleeps in real time)'
    [security/fuzz_big_string]='compile-limit fuzzer run by the Windows suite'
    [security/fuzz_deep_call]='compile-limit fuzzer run by the Windows suite'
    [security/fuzz_many_funcs]='compile-limit fuzzer run by the Windows suite'
)
orphans=0
for f in "$tests"/lang/*.lsg "$tests"/security/*.lsg "$tests"/syntax/*.lsg; do
    rel="${f#"$tests"/}"
    name="${rel%.lsg}"
    base="$(basename "$name")"
    if grep -qF "$rel" "$0" || grep -qF "[$base]=" "$0"; then
        continue
    fi
    if [ -z "${excluded_linux[$name]:-}" ]; then
        echo "  ORPHAN $rel is not run by any table and has no exclusion reason"
        orphans=$((orphans + 1))
    fi
done
check "no orphan tests" 0 "$orphans"

echo "result: $pass passed, $fail failed"
if [ "$fail" -gt 0 ]; then
    for n in "${failed[@]}"; do echo "  failure: $n"; done
    exit 1
fi
