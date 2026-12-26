#!/bin/bash
# run_tests_linux.sh - Luasing (lsgc) test suite for the linux-x64 target.
#
# Usage (from anywhere):
#   bash tests/run_tests_linux.sh
#
# Compiler selection: LSGC (if set and executable, resolved against the
# directory the script is invoked from and required to exist), then
# target/release/lsgc(.exe), target/x86_64-pc-windows-gnu/release/lsgc.exe,
# target/debug/lsgc(.exe), ./lsgc(.exe) under the repository root.
#
# Covers the language, trap, rejection and syntax tables, stdin/CRLF pipes,
# triton parity, compiler-limit and long-argument CLI checks, uefi-x64
# compiles and the orphan-test guard. Generated programs are executed
# natively, so run this on Linux or in WSL; a Windows lsgc.exe can drive it
# (paths go through wslpath), but the symlink and long-argument checks need
# a native binary.
set -u
# Resolve the script to an absolute path before changing directory so the
# orphan guard and relative invocations from another cwd work.
script_dir="$(cd "$(dirname "$0")" && pwd)"
script_path="$script_dir/$(basename "$0")"
root="$(cd "$script_dir/.." && pwd)"
tests="$root/tests"
out="$tests/out/linux"
pass=0
fail=0
skipped=0
failed=()

if [[ -z "${LSGC:-}" ]]; then
    for candidate in "$root/target/release/lsgc" "$root/target/release/lsgc.exe" \
        "$root/target/x86_64-pc-windows-gnu/release/lsgc.exe" \
        "$root/target/debug/lsgc" "$root/target/debug/lsgc.exe" \
        "$root/lsgc" "$root/lsgc.exe"; do
        if [[ -x "$candidate" ]]; then LSGC="$candidate"; break; fi
    done
fi
if [[ -z "${LSGC:-}" ]] || [[ ! -x "$LSGC" ]]; then
    if [[ -n "${LSGC:-}" ]]; then
        echo "LSGC=$LSGC is not an executable file" >&2
    else
        echo "lsgc not found; build it (cargo build --release) or set LSGC=..." >&2
    fi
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
if [[ "$(head -c 2 "$LSGC")" = "MZ" ]]; then win_compiler=1; fi
hostpath() {
    if [[ "$win_compiler" = 1 ]] && command -v wslpath >/dev/null; then
        wslpath -w "$1"
    else
        printf '%s' "$1"
    fi
}

rm -rf "$out"
mkdir -p "$out"
mkdir -p "$tests/out"

# Record a skipped block: $1 is how many checks the block would have run
# (counted at each call site, loops expanded), $2 the reason. The summary
# line reports skipped checks, not skipped lines, so pass+fail+skipped
# stays comparable with the declared total when tools are missing.
skip_checks() { # count message
    skipped=$((skipped + $1))
    printf '  SKIP %s [%s checks skipped]\n' "$2" "$1"
}

check() { # name expected actual
    if [[ "$2" = "$3" ]]; then
        pass=$((pass + 1))
        printf '  OK   %s\n' "$1"
    else
        fail=$((fail + 1))
        failed+=("$1")
        printf '  FAIL %s -> expected [%s] got [%s]\n' "$1" "$2" "$3"
    fi
}

# Compare a captured stdout file against an expected value written with '|'
# as the line separator: newline differences (including the final newline)
# and a literal '|' in program output are compared byte for byte with cmp.
check_file() { # name out_file expected_pipe_string
    local exp="$out/.expected.txt"
    if [[ -n "$3" ]]; then
        printf '%s' "$3" | tr '|' '\n' >"$exp"
        printf '\n' >>"$exp"
    else
        : >"$exp"
    fi
    if cmp -s "$2" "$exp"; then
        pass=$((pass + 1))
        printf '  OK   %s\n' "$1"
    else
        fail=$((fail + 1))
        failed+=("$1")
        printf '  FAIL %s -> expected [%s] got [%s]\n' "$1" "$3" "$(tr '\n' '|' <"$2")"
    fi
}

check_cmp() { # name file_a file_b
    if cmp -s "$2" "$3"; then
        pass=$((pass + 1))
        printf '  OK   %s\n' "$1"
    else
        fail=$((fail + 1))
        failed+=("$1")
        printf '  FAIL %s -> files differ\n' "$1"
    fi
}

lsgc_cli() { timeout 30s "$LSGC" "$@"; }

compile() { # src dst [extra compiler flags...] -> 0 on success
    local src="$1" dst="$2"
    shift 2
    timeout 60s "$LSGC" "$(hostpath "$src")" --target linux-x64 -o "$(hostpath "$dst")" "$@" >"$dst.log" 2>&1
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
    [fixed_widths]='44|100|156|-56|-128|0|0|2147483647|true|-3|-1|10|-5|44|255|-1|128|0|15|true|-12345|true|37856'
    [packed_record]='8|12|65535|4660|86|154|207|171|154|200|70000|50000'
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
    [record_mutual]='10|20|10|16|16|4|20|3'
    [record_local_frame]='7|42'
    [enum_extra]='20|blue'
    [heap_more]='true|0|true|true|true|55|true|true|1'
    [taskptr_more]='42'
    [taskptr_mut]='42|3|true'
    [params_stack]='55|204|650|11440'
    [params_mut_stack]='15|15|11|8|21|7|102|70|21|13|59|13|16|481|101|202'
    [params_record_stack]='12|24|451|2511|24|144'
    [params_nested]='92|171|294|191|15'
    [params_real_text]='2.5|true|hola|77|10|0.5|false|x|77|10|4|true||77|10'
    [params_indirect]='654321|654321|654321|10|15|26|true'
    [readonly_chain]='A|129'
    [const_array_readonly]='60|64|true'
    [global_misc]='2|hi!|true|9|7|99|7'
    [io_more]='0|hello|0|3|ABC'
    [global_array]='65|AB|5|2|65|3|0|1|2|2|5|3'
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
    timeout 10s "$out/$name" >"$out/$name.stdout" 2>"$out/$name.stderr"
    code=$?
    check "$name exit code" 0 "$code"
    check "$name stderr empty" "" "$(cat "$out/$name.stderr")"
    check_file "$name output" "$out/$name.stdout" "${expected[$name]}"
done

# ---- --triton optimization parity ----
echo '== --triton division parity (linux-x64) =='
if ! compile "$tests/lang/triton_div.lsg" "$out/triton_off"; then
    check "triton sweep compiles" ok "error: $(head -1 "$out/triton_off.log")"
elif ! compile "$tests/lang/triton_div.lsg" "$out/triton_on" --triton; then
    check "triton sweep compiles with --triton" ok "error: $(head -1 "$out/triton_on.log")"
else
    timeout 10s "$out/triton_off" >"$out/triton_off.out" 2>&1
    code_off=$?
    timeout 10s "$out/triton_on" >"$out/triton_on.out" 2>&1
    code_on=$?
    check "triton sweep exits with 0" "0 0" "$code_off $code_on"
    if cmp -s "$out/triton_off.out" "$out/triton_on.out"; then
        check "triton division matches default" ok ok
    else
        check "triton division matches default" ok "different output"
    fi
    check "triton sweep result count" 232 "$(wc -l <"$out/triton_off.out")"
    check_cmp "triton division matches golden (default)" "$out/triton_off.out" "$tests/lang/triton_div.expected"
    check_cmp "triton division matches golden (--triton)" "$out/triton_on.out" "$tests/lang/triton_div.expected"
fi
if compile "$tests/lang/constfold.lsg" "$out/cfold_off" && compile "$tests/lang/constfold.lsg" "$out/cfold_on" --triton; then
    timeout 10s "$out/cfold_off" >"$out/cfold_off.out" 2>&1
    timeout 10s "$out/cfold_on" >"$out/cfold_on.out" 2>&1
    if cmp -s "$out/cfold_off.out" "$out/cfold_on.out"; then
        check "triton constfold matches default" ok ok
    else
        check "triton constfold matches default" ok "different output"
    fi
else
    check "triton constfold compiles" ok "compile error"
fi
if compile "$tests/lang/triton_opt.lsg" "$out/topt_off" && compile "$tests/lang/triton_opt.lsg" "$out/topt_on" --triton; then
    timeout 10s "$out/topt_off" >"$out/topt_off.out" 2>"$out/topt_off.err"
    code_off=$?
    timeout 10s "$out/topt_on" >"$out/topt_on.out" 2>"$out/topt_on.err"
    code_on=$?
    check "triton opt exits with 0" "0 0" "$code_off $code_on"
    check "triton opt stderr empty" "" "$(cat "$out/topt_off.err" "$out/topt_on.err")"
    check_cmp "triton opt matches golden (default)" "$out/topt_off.out" "$tests/lang/triton_opt.expected"
    check_cmp "triton opt matches golden (--triton)" "$out/topt_on.out" "$tests/lang/triton_opt.expected"
    if cmp -s "$out/topt_off.out" "$out/topt_on.out"; then
        check "triton opt matches default" ok ok
    else
        check "triton opt matches default" ok "different output"
    fi
else
    check "triton opt compiles" ok "compile error"
fi

# ---- runtime traps (exit codes) ----
trap_phrase() {
    case "$1" in
        70) printf 'index out of range' ;;
        71) printf 'invalid division' ;;
        72) printf 'invalid shift' ;;
        73) printf 'text memory exhausted' ;;
        74) printf 'integer overflow' ;;
        75) printf 'call stack exhausted' ;;
        76) printf 'null pointer dereference' ;;
        77) printf 'invalid heap pointer' ;;
    esac
}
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
    [sec_forged_alloc]=77 [sec_forged_alloc_small]=77 [sec_forged_realloc]=77
    [sec_forged_capacity]=77 [sec_forged_capacity_neg]=77
    [sec_forged_capacity_odd]=77 [sec_forged_capacity_realloc]=77
    [sec_forged_capacity_coalesce]=77 [sec_forged_capacity_live]=77
    [sec_forged_cycle]=77 [sec_forged_cycle_calloc]=77
    [sec_forged_cycle_free]=77 [sec_forged_cycle_free_self]=77
    [sec_abs_overflow]=74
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
    check "$name trap message" ok "$(grep -q '^error: ' "$out/$name.stderr" && grep -qF "$(trap_phrase "${traps[$name]}")" "$out/$name.stderr" && echo ok || echo bad)"
done

# Trap messages must carry the failing line and task (abs overflow used to
# print a bare 'integer overflow').
check "sec_abs_overflow names line and task" ok "$(grep -qF 'integer overflow (line 4 in task main)' "$out/sec_abs_overflow.stderr" && echo ok || echo bad)"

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
    [sec_tasktype_many]='at most 32 parameters per task type'
    [sec_tasktype_void]="a parameter cannot have type 'nothing'"
    [sec_tasktype_retarr]='a task type cannot return an array'
    [sec_call_main]='main cannot be called from the program'
    [sec_ffi_linux]='is not a linux-x64 shared library'
    [sec_mut_record]="'mut' records are not supported"
    [sec_dup_case]="is already handled by another 'case'"
    [sec_invalid_cast]='cannot cast text to integer'
    [sec_taskptr_arith]='function pointers do not support arithmetic'
    [sec_global_taskptr]="a global pointer needs 'null' or 'zero'"
    [sec_too_many_params]='at most 32 parameters per function'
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
    [sec_ffi_record]='foreign parameters support integer, real, boolean, text and pointer types'
    [sec_ffi_mut]="'mut' is not supported on foreign \"dll\" tasks"
    [sec_foreign_dll_mut_real]="'mut' is not supported on foreign \"dll\" tasks"
    [sec_foreign_dll_mut_record]="'mut' is not supported on foreign \"dll\" tasks"
    [sec_foreign_dll_mut_array]="'mut' is not supported on foreign \"dll\" tasks"
    [sec_foreign_mut_bool]='a `mut` boolean cannot cross the C ABI boundary'
    [sec_reserved_name]="'bool' is a reserved word and cannot be used as a name"
    [sec_foreign_type]="use 'boolean' as the type name"
    [sec_underscore]='underscores in numeric literals must be between two digits'
    [sec_real_underflow]='real literal underflows (out of range)'
    [sec_temp_assign]='cannot assign to a field of a temporary value'
    [sec_unicode_ident]='identifiers are ASCII only'
    [sec_record_mutual_value]='a record cannot contain itself by value; use pointer[A]'
    [sec_record_forward_value]="type 'B' is defined later; move its declaration above"
    [sec_local_builtin_name]="a local name cannot be the builtin 'say'"
    [sec_param_builtin_name]="a local name cannot be the builtin 'upper'"
    [sec_read_line_buffer]='read_line needs a buffer of at least bytes[2]'
    [sec_global_union_init]="initialize a union through its first field 'i'"
    [sec_compound_bool_ptr]='compound assignment is not supported for this type'
    [sec_type_keyword]="'let' is a reserved word and cannot be used as a type"
    [sec_say_empty]='say expects at least 1 argument'
    [sec_enum_member]='unknown enum value Color.b'
    [sec_taskptr_mut_scalar]='expected task(integer) but got task(mut integer)'
    [sec_taskptr_mut_const]='passing an array to a function requires a mutable array'
    [sec_taskptr_mut_readonly]='passing an array to a function requires a mutable array'
    [sec_taskptr_mut_localconst]='passing an array to a function requires a mutable array'
    [sec_taskptr_mut_alias]='expected task(integer[3]) but got task(mut integer[3])'
    [sec_taskptr_mut_param]='expected task(integer) but got task(mut integer)'
    [sec_taskptr_mut_call]="a 'mut' parameter needs somewhere to write back to"
    [sec_readonly_to_mut]='passing an array to a function requires a mutable array'
    [sec_readonly_readline]='read_line requires a mutable array'
    [sec_const_array_to_mut]='passing an array to a function requires a mutable array'
    [sec_field_array]='`b` is `bytes[64]`, which has no fields'
    [sec_field_unknown]='unknown name `Nope` in `Nope.b`'
    [sec_say_array_hint]="index the array or use 'len_bytes'/'to_text'"
    [sec_read_line_text]='must be a bytes[N] buffer, not text'
    [sec_abs_args]='abs expects 1 argument, got 0'
    [sec_call_many_args]='say accepts at most 4 arguments per call'
    [sec_export_direct]='`export task` is only valid in object mode'
    [sec_fixed_u8_range]='does not fit in u8'
    [sec_fixed_neg_unsigned]='does not fit in u8'
    [sec_fixed_mix]='cast explicitly (as u8)'
    [sec_fixed_assign]='expected u16 but got u8'
    [sec_fixed_to_int]='expected integer but got u8'
    [sec_fixed_boundary]='fixed-width integer cannot cross the C ABI v1 boundary'
    [sec_hosted_mmio]='only the baremetal-x64 target allows'
    [sec_hosted_port]='only the baremetal-x64 target allows'
    [sec_hosted_heapdecl]='only valid on baremetal-x64'
    [sec_foreign_nodll]='`foreign task` without a DLL resolves through the system linker'
    [sec_export_record]='a record or array cannot cross the C ABI boundary by value'
    [sec_export_callback]='a task-pointer cannot cross from C into an exported task'
    [sec_foreign_callback]='callback parameters support integer, real, boolean, text and pointer types'
    [sec_boundary_dup]="duplicate exported task 'c_add': already declared as a foreign task"
    [sec_export_mut_array]='a record or array cannot cross the C ABI boundary by value'
    [sec_triton_dead_branch]="arithmetic and bit operations only accept 'integer'"
    [sec_triton_dead_while]="arithmetic and bit operations only accept 'integer'"
    [sec_triton_dead_tail]="arithmetic and bit operations only accept 'integer'"
)
for name in "${!rejects[@]}"; do
    rm -f "$out/$name"
    compile "$tests/security/$name.lsg" "$out/$name"
    code=$?
    detail=""
    if [[ "$code" -eq 0 ]]; then
        detail="compiled"
    elif [[ "$code" -ne 1 ]]; then
        detail="exit $code"
    elif [[ -e "$out/$name" ]]; then
        detail="output file created"
    elif ! grep -qF "${rejects[$name]}" "$out/$name.log"; then
        detail="$(head -1 "$out/$name.log")"
    fi
    if [[ -z "$detail" ]]; then
        check "rejects $name" ok ok
    else
        check "rejects $name" "${rejects[$name]}" "$detail"
    fi
done

# ---- diagnostic wording (W06) ----
echo '== diagnostic wording (linux-x64) =='
# A keyword in type position must not be answered with a keyword swap or a
# statement hint; the help names types instead.
for kw in let var if else return si; do
    printf 'task main()\n    make x: %s = 5\nend\n' "$kw" >"$out/type_kw.lsg"
    timeout 30s "$LSGC" "$out/type_kw.lsg" --target linux-x64 -o "$out/type_kw" >"$out/.run.out" 2>"$out/.run.err"
    code=$?
    check "type keyword $kw is rejected" 1 "$code"
    check "type keyword $kw help names types" ok "$(grep -qF 'help: use a type name' "$out/.run.err" \
        && ! grep -qF 'replace' "$out/.run.err" \
        && ! grep -qF "use 'make' to declare" "$out/.run.err" \
        && ! grep -qF "use 'when'" "$out/.run.err" \
        && ! grep -qF "use 'give'" "$out/.run.err" \
        && ! grep -qF "use 'otherwise'" "$out/.run.err" && echo ok || echo bad)"
done
# The bytes[1] read_line hint must talk about the minimum buffer size, not
# about switching away from text (the buffer is already bytes[1]).
check 'read_line bytes[1] hint names bytes[2]' ok "$(grep -qF 'declare the buffer with at least' "$out/sec_read_line_buffer.log" && ! grep -qF 'instead of \`text\`' "$out/sec_read_line_buffer.log" && echo ok || echo bad)"
# NUL-in-text errors still suggest a bytes buffer.
printf 'task main()\n    say("a\\x00b")\nend\n' >"$out/nul_text.lsg"
timeout 30s "$LSGC" "$out/nul_text.lsg" --target linux-x64 -o "$out/nul_text" >"$out/.run.out" 2>"$out/.run.err"
check 'NUL in text still suggests bytes[N]' ok "$(grep -qF 'bytes[N]' "$out/.run.err" && echo ok || echo bad)"
# The enum member diagnostic names the enum, the member and a hint.
check 'enum member diagnostic names enum and member' ok "$(grep -qF 'unknown enum value Color.b' "$out/sec_enum_member.log" \
    && grep -qF 'has no member' "$out/sec_enum_member.log" && echo ok || echo bad)"
# Many deprecation warnings stay bounded: at most 20 warning lines plus one
# '... and K more warnings' line, so a huge source cannot flood stderr. A
# program with three warnings still shows all three and no summary.
gen_warn() { # file blocks
    {
        printf 'task main()
 make b: boolean = true
'
        i=0
        while [[ "$i" -lt "$2" ]]; do
            printf ' when b == 1
  say(0)
 end
'
            i=$((i + 1))
        done
        printf 'end
'
    } >"$1"
}
gen_warn "$out/many_warn.lsg" 100
timeout 30s "$LSGC" "$(hostpath "$out/many_warn.lsg")" --target linux-x64 -o "$(hostpath "$out/many_warn")" >"$out/.run.out" 2>"$out/.run.err"
code=$?
check 'many warnings exit 0' 0 "$code"
check 'many warnings capped at 20' 20 "$(grep -c '^warning: ' "$out/.run.err")"
check 'many warnings summary names the rest' ok "$(grep -qF '... and 80 more warnings' "$out/.run.err" && echo ok || echo bad)"
check 'many warnings stderr under 4 KiB' ok "$([[ "$(wc -c <"$out/.run.err")" -lt 4096 ]] && echo ok || echo "$(wc -c <"$out/.run.err") bytes")"
gen_warn "$out/three_warn.lsg" 3
timeout 30s "$LSGC" "$(hostpath "$out/three_warn.lsg")" --target linux-x64 -o "$(hostpath "$out/three_warn")" >"$out/.run.out" 2>"$out/.run.err"
code=$?
check 'three warnings exit 0' 0 "$code"
check 'three warnings shown individually' 3 "$(grep -c '^warning: ' "$out/.run.err")"
check 'three warnings no summary line' ok "$(grep -q 'more warnings' "$out/.run.err" && echo bad || echo ok)"
# Control characters in a CLI argument are escaped, never written raw to
# stderr (a terminal-escape injection through `--target=`).
esc_target="$(printf '\033[2J\007x')"
timeout 30s "$LSGC" "$out/type_kw.lsg" "--target=$esc_target" >"$out/.run.out" 2>"$out/.run.err"
code=$?
check 'control chars in --target= exit 2' 2 "$code"
check 'control chars in --target= are escaped' ok "$(grep -qF '\x1b[2J\x07x' "$out/.run.err" && [[ "$(tr -cd '\033\007' <"$out/.run.err" | wc -c | tr -d ' ')" = 0 ]] && echo ok || echo bad)"
# Giant CLI option values and paths must keep stderr under 2 KiB.
long_target="$(printf 'x %.0s' $(seq 1 40000))"
timeout 30s "$LSGC" "$out/type_kw.lsg" "--target=$long_target" >"$out/.run.out" 2>"$out/.run.err"
code=$?
check 'giant --target= exits with 2' 2 "$code"
check 'giant --target= stderr under 2 KiB' ok "$([[ "$(wc -c <"$out/.run.err")" -lt 2048 ]] && echo ok || echo "$(wc -c <"$out/.run.err") bytes")"
long_target="$(printf 'x\n%.0s' $(seq 1 40000))"
timeout 30s "$LSGC" "$out/type_kw.lsg" "--target=$long_target" >"$out/.run.out" 2>"$out/.run.err"
check 'giant --target= with newlines stderr under 2 KiB' ok "$([[ "$(wc -c <"$out/.run.err")" -lt 2048 ]] && echo ok || echo "$(wc -c <"$out/.run.err") bytes")"
long_path="$(printf 'z%.0s' $(seq 1 100000))"
timeout 30s "$LSGC" "$tests/lang/flow.lsg" --target linux-x64 -o "/$long_path" >"$out/.run.out" 2>"$out/.run.err"
code=$?
check 'giant -o path exits with 1' 1 "$code"
check 'giant -o path stderr under 2 KiB' ok "$([[ "$(wc -c <"$out/.run.err")" -lt 2048 ]] && echo ok || echo "$(wc -c <"$out/.run.err") bytes")"

# verify_asset.py: a PE that only delay-imports a forbidden DLL (or an
# unknown DLL) is rejected, while a system DLL in the delay-import directory
# is accepted. The script builds synthetic PE images, so no compiler is used.
python3 scripts/test_verify_asset.py >"$out/verify_asset.log" 2>&1
code=$?
check 'verify_asset.py rejects forbidden delay-imports' 0 "$code"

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
    check "syntax $name exits with 0" 0 "$code"
    check_file "syntax $name output" "$out/.run.out" "${syn[$name]}"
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
    check "file/text API exit code" 0 "$code"
    check_file "file/text API" "$out/.run.out" 'true|true|hola mundo|10|true|hola mundo!|0|11|hola mundo!|false' 
else
    check "file/text API compiles" ok "error: $(head -1 "$out/api.log")"
fi

# ---- filesystem, environment and time ----
echo '== filesystem, environment and time (linux-x64) =='
if compile "$tests/lang/fsenv.lsg" "$out/fsenv"; then
    (cd "$root" && LSGTEST=hello timeout 10s "$out/fsenv" tests/out/linux/fsdir >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    check "filesystem/env/time exit code" 0 "$code"
    check_file "filesystem/env/time" "$out/.run.out" '0|true|true|true|5|true|true|true|true|0|-1|-1|0|false|true|hello|0|true|5|true|true' 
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
    check "argc/arg/system/read_line exit code" 0 "$code"
    check_file "argc/arg/system/read_line" "$out/.run.out" '2|uno||3|10|hola linea' 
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
    check "linux io exit code" 0 "$code"
    check_file "linux write_file capacity and read_line" "$out/.run.out" '-4|-4|false|3|uno|3|dos|-2' 
else
    check "linux io compiles" ok "error: $(head -1 "$out/linux_io.log")"
fi

# ---- read_line: CRLF, LF and a full buffer ----
echo '== read_line CRLF, LF and buffer full (linux-x64) =='
if compile "$tests/lang/read_line.lsg" "$out/read_line"; then
    for feed in crlf lf; do
        if [[ "$feed" = crlf ]]; then
            (cd "$root" && printf 'uno\r\ndos\r\n' | timeout 10s "$out/read_line" >"$out/.run.out" 2>"$out/.run.err")
        else
            (cd "$root" && printf 'uno\ndos\n' | timeout 10s "$out/read_line" >"$out/.run.out" 2>"$out/.run.err")
        fi
        code=$?
        check "read_line $feed exit code" 0 "$code"
        check_file "read_line $feed pipe" "$out/.run.out" '3|uno|3|dos|-1'
    done
else
    check "read_line compiles" ok "error: $(head -1 "$out/read_line.log")"
fi
if compile "$tests/lang/global_read_line.lsg" "$out/global_read_line"; then
    (cd "$root" && printf 'hola\n' | timeout 10s "$out/global_read_line" >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    check "global read_line exit code" 0 "$code"
    check_file "global read_line reads into a global buffer" "$out/.run.out" '4|hola'
else
    check "global_read_line compiles" ok "error: $(head -1 "$out/global_read_line.log")"
fi
if compile "$tests/lang/read_line_full.lsg" "$out/read_line_full"; then
    (cd "$root" && printf 'abcdef\n' | timeout 10s "$out/read_line_full" >"$out/.run.out" 2>"$out/.run.err")
    code=$?
    check "read_line buffer full exit code" 0 "$code"
    check_file "read_line buffer full continues" "$out/.run.out" '3|abc|3|def|0'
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
    timeout 10s "$out/text" >"$out/.run.out" 2>"$out/.run.err"
    code=$?
    check "text helpers exit code" 0 "$code"
    check_file "text helpers" "$out/.run.out" 'x|hola mundo|10|12345|a:b:c|ABC|abc|ola |mundo'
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
    check "eprint/exit code" 7 "$code"
    check_file "eprint stdout" "$out/.run.out" 'out'
    check_file "eprint stderr" "$out/.run.err" 'EP' 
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
    check_file "read_password (pipe)" "$out/.run.out" '|6|secret' 
else
    check "read_password compiles" ok "error: $(head -1 "$out/pw.log")"
fi

# ---- CLI behaviour ----
echo '== CLI behaviour (linux-x64) =='
lsgc_cli --help >"$out/.run.out" 2>&1; check "cli --help exit 0" 0 "$?"
check "cli --help text" ok "$(grep -q 'USAGE:' "$out/.run.out" && echo ok || echo missing)"
# The version string comes from Cargo.toml so a version bump cannot leave
# the suite asserting the previous one.
crate_version="$(sed -n '/^\[package\]/,/^\[/s/^version *= *"\([^"]*\)"/\1/p' Cargo.toml | head -1 | tr -d '\r')"
lsgc_cli --version >"$out/.run.out" 2>&1; check "cli --version exit 0" 0 "$?"
check "cli --version text" ok "$(grep -qF "lsgc $crate_version" "$out/.run.out" && echo ok || echo missing)"
lsgc_cli --target bogus "$(hostpath "$tests/out/tmp/hello.lsg")" >"$out/.run.out" 2>"$out/.run.err"; check "cli invalid target exit 2" 2 "$?"
lsgc_cli --target bogus --help >"$out/.run.out" 2>"$out/.run.err"; check "cli invalid target before --help exit 2" 2 "$?"
cp examples/hola.lsg "$out/cli_hello.lsg"
lsgc_cli "$(hostpath "$out/cli_hello.lsg")" --target linux-x64 --target win-x64 >"$out/.run.out" 2>"$out/.run.err"; check "cli duplicate target exit 2" 2 "$?"
lsgc_cli --help --target bogus >"$out/.run.out" 2>"$out/.run.err"; check "cli --help with invalid target exit 2" 2 "$?"
lsgc_cli --version --target bogus >"$out/.run.out" 2>"$out/.run.err"; check "cli --version with invalid target exit 2" 2 "$?"
lsgc_cli "$(hostpath "$out/cli_hello.lsg")" --triton --triton >"$out/.run.out" 2>"$out/.run.err"; check "cli duplicate --triton exit 2" 2 "$?"
lsgc_cli "$(hostpath "$out/cli_hello.lsg")" --target linux-x64 --output= >"$out/.run.out" 2>"$out/.run.err"; check "cli empty --output= exit 2" 2 "$?"
lsgc_cli "$(hostpath "$out/cli_hello.lsg")" --target linux-x64 -o --triton >"$out/.run.out" 2>"$out/.run.err"; check "cli -o rejects option-like path exit 2" 2 "$?"
lsgc_cli "$(hostpath "$out/no_such_input.lsg")" --target linux-x64 >"$out/.run.out" 2>"$out/.run.err"; check "cli missing input exit 2" 2 "$?"
lsgc_cli "$(hostpath "$out")" --target linux-x64 >"$out/.run.out" 2>"$out/.run.err"; check "cli directory input exit 2" 2 "$?"
cp examples/hola.lsg "$out/same_name"
lsgc_cli "$(hostpath "$out/same_name")" --target linux-x64 >"$out/.run.out" 2>"$out/.run.err"; check "cli output same as input exit 2" 2 "$?"
check "cli output same as input suggests -o" ok "$(grep -q 'same file' "$out/.run.err" && grep -q -- '-o' "$out/.run.err" && echo ok || echo missing)"
printf 'KEEP' >"$out/victim.bin"
rm -f "$out/sym_out"
ln -s "$out/victim.bin" "$out/sym_out"
lsgc_cli "$(hostpath "$out/cli_hello.lsg")" --target linux-x64 -o "$(hostpath "$out/sym_out")" >"$out/.run.out" 2>"$out/.run.err"
check "cli writes over symlink output exit 0" 0 "$?"
check "cli output becomes a regular file" ok "$([[ -f "$out/sym_out" ]] && [[ ! -L "$out/sym_out" ]] && echo ok || echo bad)"
check "cli symlink target untouched" "KEEP" "$(cat "$out/victim.bin")"
check "cli leaves no temp files" 0 "$(find "$out" -maxdepth 1 -name '.*.tmp-*' | wc -l | tr -d ' ')"
printf 'task main()\n    say(' >"$out/huge_name.lsg"
head -c 1048576 /dev/zero | tr '\0' 'a' >>"$out/huge_name.lsg"
printf '())\nend\n' >>"$out/huge_name.lsg"
lsgc_cli "$(hostpath "$out/huge_name.lsg")" --target linux-x64 -o "$(hostpath "$out/huge_name")" >"$out/.run.out" 2>"$out/.run.err"
check "cli huge identifier exit 1" 1 "$?"
check "cli huge identifier diagnostic under 2 KiB" ok "$([[ "$(wc -c <"$out/.run.err" | tr -d ' ')" -lt 2048 ]] && echo ok || echo big)"
# Linux caps one argv entry at 128 KiB (MAX_ARG_STRLEN), so the largest
# option a process can actually receive is just under that. Without the
# diagnostic cap this would print ~100 KiB to stderr.
head -c 100000 /dev/zero | tr '\0' 'a' >"$out/big_option.txt"
big_option="$(cat "$out/big_option.txt")"
lsgc_cli "--target=$big_option" >"$out/.run.out" 2>"$out/.run.err"
check "cli huge target value exit 2" 2 "$?"
check "cli huge target value stderr under 2 KiB" ok "$([[ "$(wc -c <"$out/.run.err" | tr -d ' ')" -lt 2048 ]] && echo ok || echo big)"
lsgc_cli "--$big_option" >"$out/.run.out" 2>"$out/.run.err"
check "cli huge unknown option exit 2" 2 "$?"
check "cli huge unknown option stderr under 2 KiB" ok "$([[ "$(wc -c <"$out/.run.err" | tr -d ' ')" -lt 2048 ]] && echo ok || echo big)"
lsgc_cli "$(hostpath "$out/cli_hello.lsg")" --target=win-x64 "--output=$(hostpath "$out/cli_hello.exe")" >"$out/.run.out" 2>"$out/.run.err"
check "cli --output= compiles" 0 "$?"
cp examples/hola.lsg "$out/ext_win.lsg"
lsgc_cli "$(hostpath "$out/ext_win.lsg")" --target win-x64 >/dev/null 2>&1; check "cli default win extension" ok "$([[ -f "$out/ext_win.exe" ]] && echo ok || echo missing)"
cp examples/hola.lsg "$out/ext_uefi.lsg"
lsgc_cli "$(hostpath "$out/ext_uefi.lsg")" --target uefi-x64 >/dev/null 2>&1; check "cli default uefi extension" ok "$([[ -f "$out/ext_uefi.efi" ]] && echo ok || echo missing)"
cp examples/hola.lsg "$out/ext_lin.lsg"
lsgc_cli "$(hostpath "$out/ext_lin.lsg")" --target linux-x64 >/dev/null 2>&1; check "cli default linux extension" ok "$([[ -f "$out/ext_lin" ]] && echo ok || echo missing)"
head -c 9000000 /dev/zero | tr '\0' ' ' >"$out/huge.lsg"
lsgc_cli "$(hostpath "$out/huge.lsg")" --target linux-x64 -o "$(hostpath "$out/huge")" >"$out/.run.out" 2>"$out/.run.err"; check "cli >8 MiB exit 1" 1 "$?"
check "cli >8 MiB message" ok "$(grep -q '8 MiB' "$out/.run.err" && echo ok || echo missing)"
cp examples/hola.lsg "$out/cli_src.lsg"
ln "$out/cli_src.lsg" "$out/cli_hardlink" 2>/dev/null
if [[ -f "$out/cli_hardlink" ]]; then
    lsgc_cli "$(hostpath "$out/cli_src.lsg")" --target linux-x64 -o "$(hostpath "$out/cli_hardlink")" >"$out/.run.out" 2>"$out/.run.err"
    check "cli hardlink rejected" 2 "$?"
    check "cli hardlink source intact" ok "$(grep -q 'task main' "$out/cli_src.lsg" && echo ok || echo changed)"
else
    check "cli hardlink rejected" "ok" "ln failed"
    check "cli hardlink source intact" "ok" "ln failed"
fi
printf 'task main()\n    say(nope)\nend\n' >"$out/bad_cli.lsg"
if [[ -f "$out/cli_hello.exe" ]]; then
    before="$(sha256sum "$out/cli_hello.exe" | cut -d' ' -f1)"
    lsgc_cli "$(hostpath "$out/bad_cli.lsg")" --target win-x64 -o "$(hostpath "$out/cli_hello.exe")" >/dev/null 2>&1
    after="$(sha256sum "$out/cli_hello.exe" | cut -d' ' -f1)"
    check "failed compile keeps existing output" "$before" "$after"
else
    check "failed compile keeps existing output" "same" "prerequisite output missing"
fi

# ---- large inputs and recursion limits (same programs as Windows) ----
echo '== large inputs and recursion limits (linux-x64) =='
if compile "$tests/security/fuzz_many_funcs.lsg" "$out/many"; then
    timeout 10s "$out/many" >"$out/.run.out" 2>"$out/.run.err"
    check "500 functions exit code" 0 "$?"
    check_file "500 functions" "$out/.run.out" '500'
else
    check "500 functions compiles" ok "error: $(head -1 "$out/many.log")"
fi
if compile "$tests/security/fuzz_big_string.lsg" "$out/bigstr"; then
    timeout 10s "$out/bigstr" >"$out/.run.out" 2>"$out/.run.err"
    check "80 KB string exit code" 0 "$?"
    check "80 KB string length" 80000 "$(tr -d '
' <"$out/.run.out" | wc -c | tr -d ' ')"
    check "80 KB string prefix" "abab" "$(head -c 4 "$out/.run.out")"
else
    check "80 KB string compiles" ok "error: $(head -1 "$out/bigstr.log")"
fi
if compile "$tests/security/fuzz_deep_call.lsg" "$out/deepcall"; then
    timeout 10s "$out/deepcall" >"$out/.run.out" 2>"$out/.run.err"
    check "deep recursion traps with 75" 75 "$?"
else
    check "deep recursion compiles" ok "error: $(head -1 "$out/deepcall.log")"
fi
printf '\146\156\040\377\376\000\173\175' >"$out/bad_utf8.lsg"
compile "$out/bad_utf8.lsg" "$out/bad_utf8.exe"
code=$?
check "rejects non-UTF-8 source exit code" 1 "$code"
check "rejects non-UTF-8 source message" ok "$(grep -q 'UTF-8' "$out/bad_utf8.exe.log" && echo ok || echo missing)"
check "rejects non-UTF-8 source no output" "absent" "$([[ -e "$out/bad_utf8.exe" ]] && echo present || echo absent)"

# pointer printing format: lowercase hex without a 0x prefix
echo '== pointer print format (linux-x64) =='
if compile "$tests/lang/ptr_format.lsg" "$out/ptr_format"; then
    timeout 10s "$out/ptr_format" >"$out/.run.out" 2>"$out/.run.err"
    check "pointer format exit code" 0 "$?"
    check "pointer prints lowercase hex without 0x" ok "$(grep -Eq '^[0-9a-f]{1,16}$' "$out/.run.out" && echo ok || echo bad)"
else
    check "pointer format compiles" ok "error: $(head -1 "$out/ptr_format.log")"
fi

# ---- ownership and unsafe (linux-x64) ----
echo '== ownership and unsafe (linux-x64) =='
mem="$out/memory"
mkdir -p "$mem"
declare -A memory_ok=(
    [move_reinit]='ok'
    [reuse_after_free]='ok'
    [unsafe_block]='false|ok'
    [valid_borrow]='7|7'
    [realloc_reassign]='ok'
    [loop_reassign_free]='false|false|false|ok'
    [loop_local_owned]='false|false|false|ok'
    [loop_free_break]='ok'
)
for name in "${!memory_ok[@]}"; do
    if compile "$tests/memory/$name.lsg" "$mem/$name"; then
        run_capture "$mem/$name"
        check "memory $name exits with 0" 0 "$run_code"
        check_file "memory $name output" "$out/.run.out" "${memory_ok[$name]}"
    else
        check "memory $name compiles" ok "compile error: $(head -1 "$mem/$name.log")"
    fi
done
declare -A memory_rejects=(
    [borrow_conflict]="cannot move 'owning' while it is borrowed by 'q'"
    [double_free]="double free of pointer 'p'"
    [move_use]="use of moved pointer 'p'"
    [use_after_free]="use of freed pointer 'p'"
    [realloc_old_invalid]="use of moved pointer 'p'"
    [realloc_ignored_invalid]="use of moved pointer 'p'"
    [param_free_twice]="cannot free borrowed parameter 'p'"
    [param_free_callee]="cannot free borrowed parameter 'p'"
    [loop_double_free]="double free of pointer 'p' on a later loop iteration"
    [loop_move_reuse]="use of moved pointer 'p' on a later loop iteration"
)
for name in "${!memory_rejects[@]}"; do
    compile "$tests/memory/$name.lsg" "$mem/$name"
    code=$?
    check "memory $name rejects" 1 "$code"
    check "memory $name diagnostic" ok "$(grep -qF "${memory_rejects[$name]}" "$mem/$name.log" && echo ok || echo missing)"
done
if compile "$tests/memory/leak.lsg" "$mem/leak"; then
    check "memory leak warns" ok "$(grep -qF "owned pointer 'p' is never freed" "$mem/leak.log" && echo ok || echo missing)"
    run_capture "$mem/leak"
    check "memory leak exits with 0" 0 "$run_code"
    check_file "memory leak output" "$out/.run.out" 'ok'
else
    check "memory leak compiles with warning" ok "compile error: $(head -1 "$mem/leak.log")"
fi

# ---- C ABI object mode (Z02) ----
echo '== object mode ELF (linux-x64) =='
obj="$out/obj"
mkdir -p "$obj"
obj_compile() { # src_rel out_path [extra flags...]
    local src="$1" dst="$2"
    shift 2
    timeout 60s "$LSGC" "$(hostpath "$tests/$src")" --target linux-x64 --emit-object -o "$(hostpath "$dst")" "$@" >"$dst.log" 2>&1
}
if command -v readelf >/dev/null 2>&1 && command -v nm >/dev/null 2>&1; then
    obj_compile interop/obj_exports.lsg "$obj/obj_exports.o"
    check "emit-object compiles an exported task (no main)" 0 "$?"
    check "emit-object produces an ELF relocatable" ok "$(readelf -h "$obj/obj_exports.o" 2>/dev/null | grep -q 'Type:.*REL' && echo ok || echo missing)"
    check "emit-object has .text .rodata .data .bss" ok "$(readelf -S "$obj/obj_exports.o" 2>/dev/null | grep -q '\.bss' && readelf -S "$obj/obj_exports.o" | grep -q '\.data' && readelf -S "$obj/obj_exports.o" | grep -q '\.rodata' && echo ok || echo missing)"
    check "emit-object exports luasing_add global" ok "$(nm "$obj/obj_exports.o" | grep -q ' T luasing_add$' && echo ok || echo missing)"
    check "emit-object exports luasing_answer global" ok "$(nm "$obj/obj_exports.o" | grep -q ' T luasing_answer$' && echo ok || echo missing)"
    check "emit-object keeps internal tasks local" ok "$(nm "$obj/obj_exports.o" | grep -q ' t __fn_0$' && echo ok || echo missing)"
    check "emit-object keeps runtime helpers local" ok "$(nm "$obj/obj_exports.o" | grep -q ' t __rt_trap$' && echo ok || echo missing)"
    check "emit-object puts globals in bss" ok "$(nm "$obj/obj_exports.o" | grep -q ' b __g_0_counter$' && echo ok || echo missing)"
    check "emit-object emits RIP-relative PC32 relocs" ok "$(readelf -r "$obj/obj_exports.o" 2>/dev/null | grep -q 'R_X86_64_PC32' && echo ok || echo missing)"
    check "emit-object emits call PLT32 relocs" ok "$(readelf -r "$obj/obj_exports.o" 2>/dev/null | grep -q 'R_X86_64_PLT32' && echo ok || echo missing)"

    obj_compile interop/obj_empty.lsg "$obj/obj_empty.o"
    check "emit-object compiles an object without exports" 0 "$?"
    check "emit-object without exports defines only luasing_init" "luasing_init" "$(nm -g --defined-only "$obj/obj_empty.o" 2>/dev/null | awk '{print $3}' | tr -d '
' | tr '
' ' ' | sed 's/ $//')"

    obj_compile interop/obj_foreign.lsg "$obj/obj_foreign.o"
    check "emit-object compiles a foreign declaration" 0 "$?"
    check "emit-object leaves foreign symbols undefined" ok "$(nm "$obj/obj_foreign.o" | grep -q ' U c_add$' && echo ok || echo missing)"

    if command -v ld >/dev/null 2>&1; then
        ld -r "$obj/obj_empty.o" -o "$obj/obj_empty_linked.o" 2>"$obj/ld.log"
        check "ld -r links the empty-exports object" 0 "$?"
        if command -v cc >/dev/null 2>&1; then
            cc -nostdlib -shared -o "$obj/obj_empty.so" "$obj/obj_empty.o" 2>"$obj/cc.log"
            check "cc links the empty-exports object" 0 "$?"
        else
            skip_checks 1 "cc link check (C compiler not installed; CI runs it)"
        fi
    else
        skip_checks 1 "ld link check (binutils linker not installed; CI runs it)"
        skip_checks 1 "cc link check (binutils linker not installed; CI runs it)"
    fi

    timeout 60s "$LSGC" "$(hostpath "$tests/interop/obj_exports.lsg")" --target win-x64 --emit-object -o "$(hostpath "$obj/obj_exports_win.obj")" >"$obj/obj_exports_win.obj.log" 2>&1
    check "emit-object accepts win-x64 target (COFF)" 0 "$?"
    timeout 60s "$LSGC" "$(hostpath "$tests/interop/obj_exports.lsg")" --target uefi-x64 --emit-object -o "$(hostpath "$obj/obj_exports_uefi.o")" >"$obj/obj_exports_uefi.o.log" 2>&1
    check "emit-object rejects uefi-x64 target" 1 "$?"
    check "emit-object uefi message names the targets" ok "$(grep -q 'linux-x64' "$obj/obj_exports_uefi.o.log" && echo ok || echo missing)"

    # AG01: luasing_init is weak and main is strong, so two library objects
    # link and initialise both, while two task main objects are rejected.
    obj_compile interop/obj_weak_a.lsg "$obj/obj_weak_a.o"
    check "AB01 weak-a object compiles" 0 "$?"
    obj_compile interop/obj_weak_b.lsg "$obj/obj_weak_b.o"
    check "AB01 weak-b object compiles" 0 "$?"
    check "AB01 luasing_init is weak" ok "$(readelf -s "$obj/obj_weak_a.o" 2>/dev/null | grep ' luasing_init$' | grep -q 'WEAK' && echo ok || echo missing)"
    check "AG01 main is strong" ok "$(nm "$obj/obj_weak_a.o" 2>/dev/null | grep -q ' T main$' && echo ok || echo missing)"
    if command -v ld >/dev/null 2>&1; then
        ld -r "$obj/obj_weak_a.o" "$obj/obj_weak_b.o" -o "$obj/obj_weak_linked.o" 2>"$obj/obj_weak_ld.log"
        ld_code=$?
        check "AG01 ld -r rejects two task main objects (duplicate main)" ok "$([[ $ld_code -ne 0 ]] && grep -qi 'multiple definition.*main' "$obj/obj_weak_ld.log" && echo ok || echo missing)"
        check "AG01 both objects keep their exports" ok "$(nm "$obj/obj_weak_a.o" 2>/dev/null | grep -q ' T weak_a$' && nm "$obj/obj_weak_b.o" | grep -q ' T weak_b$' && echo ok || echo missing)"
    else
        skip_checks 2 "AB01 two-object link check (binutils linker not installed; CI runs it)"
    fi

    # AB02: ELF objects carry an empty, executable-free .note.GNU-stack.
    ab02_note="$(readelf -SW "$obj/obj_exports.o" 2>/dev/null | grep '\.note\.GNU-stack')"
    check "AB02 ELF has .note.GNU-stack" ok "$([[ -n "$ab02_note" ]] && echo ok || echo missing)"
    check "AB02 .note.GNU-stack is empty PROGBITS without X" ok "$(echo "$ab02_note" | grep -q 'PROGBITS' && echo "$ab02_note" | grep -q ' 000000 00' && ! echo "$ab02_note" | grep -q 'X' && echo ok || echo missing)"

    # AB03: plain foreign `mut` parameters are out pointers.
    obj_compile interop/obj_foreign_mut.lsg "$obj/obj_foreign_mut.o"
    check "AB03 plain foreign mut object compiles" 0 "$?"
    if command -v cc >/dev/null 2>&1; then
        cc -o "$obj/obj_foreign_mut" "$tests/interop/obj_foreign_mut_main.c" "$obj/obj_foreign_mut.o" 2>"$obj/obj_foreign_mut_link.log"
        check "AB03 C links the foreign mut object" 0 "$?"
        timeout 15s "$obj/obj_foreign_mut" >"$obj/obj_foreign_mut.out" 2>"$obj/obj_foreign_mut.err"
        check "AB03 foreign mut program exits 0" 0 "$?"
        check_file "AB03 foreign mut output" "$obj/obj_foreign_mut.out" 'mut_integer=42|mut_real=4.0'
    else
        skip_checks 3 "AB03 foreign mut run check (C compiler not installed; CI runs it)"
    fi

    # AB01: exported tasks using the generated boundary names are rejected.
    for reserved in main luasing_init; do
        timeout 60s "$LSGC" "$(hostpath "$tests/security/sec_export_reserved_$reserved.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$obj/reserved_$reserved.o")" >"$obj/reserved_$reserved.log" 2>&1
        code=$?
        check "AB01 rejects exported task $reserved in object mode" 1 "$code"
        check "AB01 reserved $reserved names the generated symbol" ok "$(grep -qF "export task '$reserved' is reserved: the object file generates '$reserved'" "$obj/reserved_$reserved.log" && echo ok || echo missing)"
    done
else
    skip_checks 35 "object-mode checks (binutils readelf/nm not installed; CI runs them)"
fi

# ---- AG01: multi-object initialisation (linux-x64) ----
# Two library objects linked with one C main that calls luasing_init() once
# must both have their globals initialised, in either link order; two
# objects that each define task main must fail to link (duplicate main)
# instead of silently running only one; and luasing_init() stays idempotent.
echo '== AG01 multi-object init (linux-x64) =='
ag01="$out/ag01"
mkdir -p "$ag01"
for name in ag01_lib_a ag01_lib_b ag01_main_a ag01_main_b; do
    timeout 60s "$LSGC" "$(hostpath "$tests/interop/$name.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$ag01/$name.o")" >"$ag01/$name.log" 2>&1
    check "AG01 $name object compiles" 0 "$?"
done
ag01_cc=""
if command -v cc >/dev/null 2>&1; then
    ag01_cc=cc
elif command -v gcc >/dev/null 2>&1; then
    ag01_cc=gcc
fi
if [[ -n "$ag01_cc" ]]; then
    for order in ab ba; do
        if [[ "$order" = ab ]]; then
            ag01_first=ag01_lib_a
            ag01_second=ag01_lib_b
        else
            ag01_first=ag01_lib_b
            ag01_second=ag01_lib_a
        fi
        "$ag01_cc" -o "$ag01/two_$order" "$tests/interop/ag01_two_objects_main.c" "$ag01/$ag01_first.o" "$ag01/$ag01_second.o" 2>"$ag01/two_$order.link.log"
        check "AG01 C links two library objects ($order order)" 0 "$?"
        timeout 15s "$ag01/two_$order" >"$ag01/two_$order.out" 2>"$ag01/two_$order.err"
        check "AG01 two-object program exits 0 ($order order)" 0 "$?"
        check_file "AG01 one luasing_init initialises both globals ($order order)" "$ag01/two_$order.out" 'a=11 b=22'
    done
    rm -f "$ag01/dup_main"
    "$ag01_cc" -o "$ag01/dup_main" "$ag01/ag01_main_a.o" "$ag01/ag01_main_b.o" >"$ag01/dup_main.link.log" 2>&1
    ag01_dup_code=$?
    check "AG01 two task main objects fail to link (duplicate main)" ok "$([[ "$ag01_dup_code" -ne 0 ]] && grep -qiE '(multiple definition|duplicate symbol|already defined).*main' "$ag01/dup_main.link.log" && echo ok || echo "code=$ag01_dup_code: $(tr '\n' '|' <"$ag01/dup_main.link.log")")"
    "$ag01_cc" -o "$ag01/idem" "$tests/interop/ag01_idem_main.c" "$ag01/ag01_lib_a.o" 2>"$ag01/idem.link.log"
    check "AG01 C links the idempotence object" 0 "$?"
    timeout 15s "$ag01/idem" >"$ag01/idem.out" 2>"$ag01/idem.err"
    check "AG01 idempotence program exits 0" 0 "$?"
    check_file "AG01 second luasing_init keeps the mutated global" "$ag01/idem.out" 'a=11|a=99'
else
    skip_checks 10 "AG01 two-object, duplicate-main and idempotence link checks (no C compiler cc/gcc installed; CI runs them)"
fi

# ---- Linux shared-library imports (direct dynamic ELF) ----
echo '== Linux shared-library imports =='
ffi_dyn="$out/ffi_dyn"
mkdir -p "$ffi_dyn"
if compile "$tests/interop/ffi_linux_so.lsg" "$ffi_dyn/strlen"; then
    check "Linux .so import compiles" ok ok
    if command -v readelf >/dev/null 2>&1; then
        check "Linux .so import has PT_INTERP" ok "$(readelf -l "$ffi_dyn/strlen" 2>/dev/null | grep -q 'Requesting program interpreter' && echo ok || echo missing)"
        check "Linux .so import needs libc" ok "$(readelf -d "$ffi_dyn/strlen" 2>/dev/null | grep -q 'NEEDED.*libc\.so\.6' && echo ok || echo missing)"
        check "Linux .so import uses a GLOB_DAT GOT slot" ok "$(readelf -r --use-dynamic "$ffi_dyn/strlen" 2>/dev/null | grep -q 'R_X86_64_GLOB_DAT' && echo ok || echo missing)"
        check "Linux .so import has PT_GNU_RELRO" ok "$(readelf -l "$ffi_dyn/strlen" 2>/dev/null | grep -q 'GNU_RELRO' && echo ok || echo missing)"
        check "Linux .so import binds now" ok "$(readelf -d "$ffi_dyn/strlen" 2>/dev/null | grep -q '(BIND_NOW)' && echo ok || echo missing)"
        check "Linux .so import sets DF_BIND_NOW" ok "$(readelf -d "$ffi_dyn/strlen" 2>/dev/null | grep -qE '\(FLAGS\).*BIND_NOW' && echo ok || echo missing)"
    else
        skip_checks 6 "Linux .so dynamic metadata checks (readelf not installed)"
    fi
    timeout 15s "$ffi_dyn/strlen" >"$ffi_dyn/strlen.out" 2>"$ffi_dyn/strlen.err"
    check "Linux .so import program exits 0" 0 "$?"
    check_file "Linux .so import output" "$ffi_dyn/strlen.out" '5|0'
else
    check "Linux .so import compiles" ok "compile failed: $(head -1 "$ffi_dyn/strlen.log")"
fi
if compile "$tests/interop/ffi_linux_so_mut.lsg" "$ffi_dyn/strtol"; then
    timeout 15s "$ffi_dyn/strtol" >"$ffi_dyn/strtol.out" 2>"$ffi_dyn/strtol.err"
    check "Linux .so import mut program exits 0" 0 "$?"
    check_file "Linux .so import mut writes the out parameter" "$ffi_dyn/strtol.out" '42|rest'
else
    check "Linux .so import mut compiles" ok "compile failed: $(head -1 "$ffi_dyn/strtol.log")"
fi
# AG06: two libraries in one dynamic ELF; .bss (global + text arena) starts
# after the PT_GNU_RELRO page and must stay writable.
if compile "$tests/interop/ag06_two_libs.lsg" "$ffi_dyn/ag06_two"; then
    check "AG06 two-library import compiles" ok ok
    timeout 15s "$ffi_dyn/ag06_two" >"$ffi_dyn/ag06_two.out" 2>"$ffi_dyn/ag06_two.err"
    check "AG06 two-library program exits 0" 0 "$?"
    check_file "AG06 two-library output" "$ffi_dyn/ag06_two.out" '12|12|arena works'
else
    check "AG06 two-library import compiles" ok "compile failed: $(head -1 "$ffi_dyn/ag06_two.log")"
    check "AG06 two-library program exits 0" ok missing
    check "AG06 two-library output" ok missing
fi
timeout 60s "$LSGC" "$(hostpath "$tests/interop/ag06_backslash_path.lsg")" --target linux-x64 -o "$(hostpath "$ffi_dyn/ag06_bs")" >"$ffi_dyn/ag06_bs.log" 2>&1
code=$?
check "AG06 backslash library path is rejected" 1 "$code"
check "AG06 backslash rejection names the separator" ok "$(grep -q 'not a linux-x64 path separator' "$ffi_dyn/ag06_bs.log" && echo ok || echo missing)"
timeout 60s "$LSGC" "$(hostpath "$tests/interop/ffi_linux_so.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$ffi_dyn/strlen.o")" >"$ffi_dyn/strlen_obj.log" 2>&1
code=$?
check "Linux .so import is rejected in object mode" 1 "$code"
check "Linux .so object mode names plain foreign and linker flags" ok "$(grep -q 'declare a plain `foreign task`' "$ffi_dyn/strlen_obj.log" && grep -q -- '-Wl' "$ffi_dyn/strlen_obj.log" && echo ok || echo missing)"

# ---- C ABI v1 boundary: SysV calls, header and luasing_init (Z03) ----
echo '== C ABI v1 boundary (linux-x64) =='
if command -v readelf >/dev/null 2>&1 && command -v nm >/dev/null 2>&1; then
    timeout 60s "$LSGC" "$(hostpath "$tests/interop/c_boundary.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$obj/c_boundary.o")" --emit-header "$(hostpath "$obj/luasing.h")" >"$obj/c_boundary.log" 2>&1
    check "Z03 object + header compile" 0 "$?"
    check "header has include guard" ok "$(grep -q '^#ifndef LUASING_H$' "$obj/luasing.h" && echo ok || echo missing)"
    check "header has extern C guard" ok "$(grep -q 'extern \"C\"' "$obj/luasing.h" && echo ok || echo missing)"
    check "header declares luasing_init" ok "$(grep -qF 'void luasing_init(void);' "$obj/luasing.h" && echo ok || echo missing)"
    check "header declares int64_t task" ok "$(grep -qF 'int64_t luasing_add(int64_t a, int64_t b);' "$obj/luasing.h" && echo ok || echo missing)"
    check "header declares double task" ok "$(grep -qF 'double luasing_scale(double x);' "$obj/luasing.h" && echo ok || echo missing)"
    check "header declares uint8_t boolean task" ok "$(grep -qF 'uint8_t luasing_bool(uint8_t v);' "$obj/luasing.h" && echo ok || echo missing)"
    check "header declares mut out-pointer" ok "$(grep -qF 'void luasing_out(int64_t *x);' "$obj/luasing.h" && echo ok || echo missing)"
    check "object exports luasing_init" ok "$(nm "$obj/c_boundary.o" | grep -q ' W luasing_init$' && echo ok || echo missing)"
    check "object has SysV PLT32 calls to C" ok "$(readelf -r "$obj/c_boundary.o" | grep -q 'c_sum8' && echo ok || echo missing)"
    if command -v gcc >/dev/null 2>&1; then
        gcc -c "$tests/interop/helper.c" -o "$obj/helper.o" 2>"$obj/helper.log"
        check "Z03 C helper compiles" 0 "$?"
        gcc -c "$tests/interop/main_c.c" -o "$obj/main_c.o" 2>"$obj/main_c.log"
        check "Z03 C main compiles" 0 "$?"
        gcc -o "$obj/c_boundary" "$obj/c_boundary.o" "$obj/helper.o" "$obj/main_c.o" 2>"$obj/link.log"
        check "Z03 C links with the Luasing object" 0 "$?"
        timeout 15s "$obj/c_boundary" >"$obj/c_boundary.out" 2>"$obj/c_boundary.err"
        check "Z03 C/Luasing program exits 0" 0 "$?"
        check_file "Z03 C/Luasing output" "$obj/c_boundary.out" 'add=42|scale=4.5|bool=0|out=105|check=117'
        timeout 60s "$LSGC" "$(hostpath "$tests/interop/callback.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$obj/callback.o")" >"$obj/callback.log" 2>&1
        check "Z07 callback object compiles" 0 "$?"
        gcc -o "$obj/callback" "$tests/interop/callback_main.c" "$obj/callback.o" 2>"$obj/callback_link.log"
        check "Z07 callback C links with the trampoline" 0 "$?"
        timeout 15s "$obj/callback" >"$obj/callback.out" 2>"$obj/callback.err"
        check "Z07 callback program exits 0" 0 "$?"
        check_file "Z07 callback output" "$obj/callback.out" 'cb=11105'
        timeout 60s "$LSGC" "$(hostpath "$tests/modules/ops_callback_use.lsg")" "$(hostpath "$tests/modules/ops_callback.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$obj/ops_callback.o")" >"$obj/ops_callback.log" 2>&1
        check "AD03 namespaced callback object compiles" 0 "$?"
        gcc -o "$obj/ops_callback" "$tests/interop/callback_main.c" "$obj/ops_callback.o" 2>"$obj/ops_callback_link.log"
        check "AD03 namespaced callback C links with the trampoline" 0 "$?"
        timeout 15s "$obj/ops_callback" >"$obj/ops_callback.out" 2>"$obj/ops_callback.err"
        check "AD03 namespaced callback program exits 0" 0 "$?"
        check_file "AD03 namespaced callback output" "$obj/ops_callback.out" 'cb=11105'
        timeout 60s "$LSGC" "$(hostpath "$tests/interop/luasing_main.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$obj/luasing_main.o")" >"$obj/luasing_main.log" 2>&1
        check "Z03 object with Luasing main compiles" 0 "$?"
        check "Z03 object exports C main" ok "$(nm "$obj/luasing_main.o" | grep -q ' T main$' && echo ok || echo missing)"
        gcc -o "$obj/luasing_main" "$obj/luasing_main.o" 2>"$obj/luasing_main_link.log"
        check "Z03 C runtime links the exported main" 0 "$?"
        timeout 15s "$obj/luasing_main" >"$obj/luasing_main.out" 2>"$obj/luasing_main.err"
        code=$?
        check "Z03 exported main exit code 7" 7 "$code"
        check_file "Z03 exported main output" "$obj/luasing_main.out" 'from luasing main'
    else
        skip_checks 18 "Z03 C compile/link/run checks (gcc not installed; CI runs them)"
    fi
else
    skip_checks 28 "Z03 boundary checks (binutils readelf/nm not installed; CI runs them)"
fi

# ---- interop example: Luasing with C, assembly and C++ (Z04) ----
echo '== interop example (linux-x64) =='
ixe="$out/interop_examples"
mkdir -p "$ixe"
timeout 60s "$LSGC" "$root/examples/interop/luasing_interop.lsg" --target linux-x64 --emit-object -o "$(hostpath "$ixe/interop.o")" --emit-header "$(hostpath "$ixe/luasing.h")" >"$ixe/luasing.log" 2>&1
check "interop example Luasing object compiles" 0 "$?"
if command -v gcc >/dev/null 2>&1 && command -v g++ >/dev/null 2>&1; then
    gcc -c "$root/examples/interop/helper.c" -o "$ixe/helper_c.o" 2>"$ixe/helper_c.log"
    check "interop helper.c compiles" 0 "$?"
    gcc -c "$root/examples/interop/helper.s" -o "$ixe/helper_s.o" 2>"$ixe/helper_s.log"
    check "interop helper.s assembles" 0 "$?"
    g++ -c "$root/examples/interop/main.cpp" -I "$ixe" -o "$ixe/main_cpp.o" 2>"$ixe/main_cpp.log"
    check "interop main.cpp compiles against luasing.h" 0 "$?"
    g++ -o "$ixe/interop" "$ixe/interop.o" "$ixe/helper_c.o" "$ixe/helper_s.o" "$ixe/main_cpp.o" 2>"$ixe/link.log"
    check "interop C++/C/asm links with the Luasing object" 0 "$?"
    timeout 15s "$ixe/interop" >"$ixe/out.txt" 2>"$ixe/err.txt"
    check "interop example exits 0" 0 "$?"
    check_file "interop example output" "$ixe/out.txt" 'luasing_add=42|luasing_scale=4.50|luasing_popcount=8|luasing_roundtrip=15'
else
    skip_checks 6 "interop C/C++/asm compile and link checks (gcc/g++ not installed; CI runs them)"
fi

# ---- baremetal-x64 freestanding profile (AA01) ----
echo '== baremetal-x64 profile (AA01) =='
bm="$out/baremetal"
mkdir -p "$bm"
timeout 60s "$LSGC" "$(hostpath "$tests/interop/baremetal_min.lsg")" --target baremetal-x64 --emit-object -o "$(hostpath "$bm/kernel.o")" >"$bm/kernel.log" 2>&1
check "baremetal minimal kernel object compiles" 0 "$?"
if command -v readelf >/dev/null 2>&1 && command -v nm >/dev/null 2>&1; then
    check "baremetal object is an ELF relocatable" ok "$(readelf -h "$bm/kernel.o" 2>/dev/null | grep -q 'Type:.*REL' && echo ok || echo missing)"
    check "baremetal exports kernel_main" ok "$(nm "$bm/kernel.o" | grep -q ' T kernel_main$' && echo ok || echo missing)"
    check "baremetal has no hosted luasing_init" ok "$(nm "$bm/kernel.o" | grep -q ' luasing_init$' && echo missing || echo ok)"
    check "baremetal has no heap/arena symbols" "" "$(nm "$bm/kernel.o" | grep -E ' (T|t|b|B|d|D) __rt_(arena|heap)' | head -3)"
else
    skip_checks 4 "AA01 baremetal object metadata checks (readelf/nm not installed; CI runs them)"
fi
timeout 60s "$LSGC" "$(hostpath "$tests/interop/baremetal_min.lsg")" --target baremetal-x64 -o "$(hostpath "$bm/kernel.bin")" >"$bm/direct.log" 2>&1
check "baremetal direct mode is rejected" 1 "$?"
check "baremetal direct message names the command" ok "$(grep -q 'emit-object' "$bm/direct.log" && echo ok || echo missing)"
check "baremetal direct message names baremetal-x64" ok "$(grep -q 'baremetal-x64' "$bm/direct.log" && echo ok || echo missing)"
timeout 60s "$LSGC" "$(hostpath "$tests/security/baremetal_main.lsg")" --target baremetal-x64 --emit-object -o "$(hostpath "$bm/main.o")" >"$bm/main.log" 2>&1
check "baremetal rejects a process main" 1 "$?"
check "baremetal main message explains the entry" ok "$(grep -q 'no special meaning' "$bm/main.log" && echo ok || echo missing)"
declare -A bare_rejects=(
    [baremetal_say]='needs a console'
    [baremetal_read_line]='needs console input'
    [baremetal_file]='needs a filesystem'
    [baremetal_env]='needs an environment'
    [baremetal_time]='needs a clock/timer service'
    [baremetal_arg]='needs process arguments'
    [baremetal_vault]='needs an OS keystore'
    [baremetal_heap]='uses the heap, which is off by default'
    [baremetal_arena]='allocates text in the hosted arena'
    [baremetal_dll]='there is no dynamic loader'
)
for name in "${!bare_rejects[@]}"; do
    rm -f "$bm/$name.o"
    timeout 60s "$LSGC" "$(hostpath "$tests/security/$name.lsg")" --target baremetal-x64 --emit-object -o "$(hostpath "$bm/$name.o")" >"$bm/$name.log" 2>&1
    code=$?
    if [[ "$code" -eq 1 ]] && [[ ! -e "$bm/$name.o" ]] && grep -qF "${bare_rejects[$name]}" "$bm/$name.log" && grep -q '^help:' "$bm/$name.log"; then
        check "baremetal rejects $name" ok ok
    else
        check "baremetal rejects $name" "${bare_rejects[$name]} + help" "code=$code msg=$(head -1 "$bm/$name.log")"
    fi
done
# ---- hardware builtins: ports, MMIO, CPU (AA03) ----
echo '== baremetal hardware builtins (AA03) =='
if command -v objdump >/dev/null 2>&1; then
    for extra in "" "--triton"; do
        tag="plain"
        [[ -n "$extra" ]] && tag="triton"
        timeout 60s "$LSGC" "$(hostpath "$tests/interop/baremetal_mmio.lsg")" --target baremetal-x64 --emit-object -o "$(hostpath "$bm/mmio_$tag.o")" $extra >"$bm/mmio_$tag.log" 2>&1
        check "AA03 mmio object compiles ($tag)" 0 "$?"
        dis="$(objdump -d "$bm/mmio_$tag.o" 2>/dev/null)"
        check "AA03 out instruction present ($tag)" ok "$(printf '%s' "$dis" | grep -qE '\bout\b' && echo ok || echo missing)"
        check "AA03 in instruction present ($tag)" ok "$(printf '%s' "$dis" | grep -qE '\bin +\(%dx\)' && echo ok || echo missing)"
        check "AA03 mfence present ($tag)" ok "$(printf '%s' "$dis" | grep -q 'mfence' && echo ok || echo missing)"
        check "AA03 cli/sti present ($tag)" ok "$(printf '%s' "$dis" | grep -q '\bcli\b' && printf '%s' "$dis" | grep -q '\bsti\b' && echo ok || echo missing)"
        check "AA03 pause present ($tag)" ok "$(printf '%s' "$dis" | grep -q '\bpause\b' && echo ok || echo missing)"
        check "AA03 hlt present ($tag)" ok "$(printf '%s' "$dis" | grep -q '\bhlt\b' && echo ok || echo missing)"
        check "AA03 volatile stores not removed ($tag)" ok "$(printf '%s' "$dis" | grep -qE 'mov +%eax,0x0\(%rdx\)' && printf '%s' "$dis" | grep -qE 'mov +%al,0x0\(%rdx\)' && echo ok || echo missing)"
        check "AA03 volatile loads not removed ($tag)" ok "$(printf '%s' "$dis" | grep -qE 'mov +0x0\(%r..\),%rax' && echo ok || echo missing)"
    done
else
    skip_checks 18 "AA03 disassembly checks (objdump not installed; CI runs them)"
fi

# ---- baremetal runtime: heap opt-in and traps (AA04) ----
echo '== baremetal runtime (AA04) =='
if command -v readelf >/dev/null 2>&1 && command -v nm >/dev/null 2>&1; then
    timeout 60s "$LSGC" "$(hostpath "$tests/interop/baremetal_heap.lsg")" --target baremetal-x64 --emit-object -o "$(hostpath "$bm/heap.o")" >"$bm/heap.log" 2>&1
    check "AA04 heap-declared kernel compiles" 0 "$?"
    if [[ -f "$bm/heap.o" ]]; then
        check "AA04 luasing_heap is a global object of the declared size" ok "$(readelf -s "$bm/heap.o" | grep -qE '65536 OBJECT  GLOBAL .* luasing_heap$' && echo ok || echo missing)"
        check "AA04 heap kernel carries the allocator" ok "$(nm "$bm/heap.o" | grep -q ' t __rt_heap_alloc$' && echo ok || echo missing)"
    else
        check "AA04 luasing_heap is a global object of the declared size" ok missing
        check "AA04 heap kernel carries the allocator" ok missing
    fi
    timeout 60s "$LSGC" "$(hostpath "$tests/interop/baremetal_trap.lsg")" --target baremetal-x64 --emit-object -o "$(hostpath "$bm/trap.o")" >"$bm/trap.log" 2>&1
    check "AA04 trap-hook kernel compiles" 0 "$?"
    if [[ -f "$bm/trap.o" ]]; then
        check "AA04 trap hook is an undefined external symbol" ok "$(nm "$bm/trap.o" | grep -q ' U luasing_trap$' && echo ok || echo missing)"
        if command -v objdump >/dev/null 2>&1; then
            dis="$(objdump -dr "$bm/trap.o" 2>/dev/null)"
            check "AA04 trap with hook calls luasing_trap" ok "$(printf '%s' "$dis" | grep -A5 '<__rt_trap>:' | grep -q 'R_X86_64_PLT32.*luasing_trap' && echo ok || echo missing)"
            check "AA04 trap still halts after the hook" ok "$(printf '%s' "$dis" | grep -A8 '<__rt_trap>:' | grep -q '\bcli\b' && printf '%s' "$dis" | grep -A8 '<__rt_trap>:' | grep -q '\bhlt\b' && echo ok || echo missing)"
            if [[ -f "$bm/kernel.o" ]]; then
                dis2="$(objdump -d "$bm/kernel.o" 2>/dev/null)"
                check "AA04 trap without hook halts (cli; hlt)" ok "$(printf '%s' "$dis2" | grep -A6 '<__rt_trap>:' | grep -q '\bcli\b' && printf '%s' "$dis2" | grep -A6 '<__rt_trap>:' | grep -q '\bhlt\b' && echo ok || echo missing)"
                check "AA04 trap without hook never calls luasing_trap" ok "$(printf '%s' "$dis2" | grep -q 'luasing_trap' && echo missing || echo ok)"
            fi
        else
            skip_checks 4 "AA04 trap disassembly checks (objdump not installed; CI runs them)"
        fi
    fi
else
    skip_checks 9 "AA04 baremetal runtime checks (readelf/nm not installed; CI runs them)"
fi

# ---- baremetal entry, BootInfo and linker script (AA05) ----
echo '== baremetal entry + linker script (AA05) =='
bex="$out/baremetal_example"
mkdir -p "$bex"
timeout 60s "$LSGC" "$root/examples/baremetal/kernel.lsg" --target baremetal-x64 --emit-object -o "$(hostpath "$bex/kernel.o")" >"$bex/kernel.log" 2>&1
check "AA05 example kernel compiles to an object" 0 "$?"
if command -v as >/dev/null 2>&1 && command -v ld >/dev/null 2>&1 && command -v readelf >/dev/null 2>&1; then
    as --64 "$root/examples/baremetal/stub.s" -o "$bex/stub.o" 2>"$bex/as.log"
    check "AA05 boot stub assembles" 0 "$?"
    ld -T "$root/examples/baremetal/linker.ld" -z noexecstack -o "$bex/kernel.elf" "$bex/stub.o" "$bex/kernel.o" 2>"$bex/ld.log"
    check "AA05 kernel links with the script and stub" 0 "$?"
    if [[ -f "$bex/kernel.elf" ]]; then
        check "AA05 linked image is an executable" ok "$(readelf -h "$bex/kernel.elf" | grep -q 'Type:.*EXEC' && echo ok || echo missing)"
        check "AA05 entry point is the _start symbol" "$(nm "$bex/kernel.elf" | awk '$3=="_start"{print $1}' | sed 's/^0*//')" "$(readelf -h "$bex/kernel.elf" | awk '/Entry point address/{print $4}' | sed 's/^0x0*//')"
        for s in .text .rodata .data .bss; do
            check "AA05 linked image has $s" ok "$(readelf -S "$bex/kernel.elf" | grep -q " $s " && echo ok || echo missing)"
        done
        check "AA05 image is loaded at 0x100000" ok "$(nm "$bex/kernel.elf" | grep -qE '^0000000000100000 T __text_start$' && echo ok || echo missing)"
        check "AA05 kernel_main symbol is defined" ok "$(nm "$bex/kernel.elf" | grep -qE ' T kernel_main$' && echo ok || echo missing)"
        for sym in __text_start __text_end __rodata_start __rodata_end __data_start __data_end __bss_start __bss_end; do
            check "AA05 linker script exports $sym" ok "$(nm "$bex/kernel.elf" | grep -qE " $sym\$" && echo ok || echo missing)"
        done
        check "AA05 linked image has no undefined symbols" "" "$(nm -u "$bex/kernel.elf" 2>/dev/null | head -3)"
        check "AA05 stub halts after kernel_main returns" ok "$(objdump -d "$bex/kernel.elf" 2>/dev/null | grep -A3 '<_start>:' | grep -q 'cli' && echo ok || (command -v objdump >/dev/null 2>&1 && echo missing || echo ok))"
    fi
    if [[ -f "$bm/kernel.o" ]]; then
        ld -T "$root/examples/baremetal/linker.ld" -z noexecstack -o "$bex/min.elf" "$bex/stub.o" "$bm/kernel.o" 2>"$bex/ld_min.log"
        check "AA05 minimal kernel object also links" 0 "$?"
    fi
else
    skip_checks 21 "AA05 assemble/link checks (as, ld or readelf not installed; CI runs them)"
fi

# ---- baremetal kernel booting in QEMU (AA06/AA07/AA08) ----
echo '== baremetal kernel in QEMU (AA06/AA07/AA08) =='
if command -v qemu-system-x86_64 >/dev/null 2>&1 && command -v objcopy >/dev/null 2>&1 && [[ -f "$bex/kernel.elf" ]]; then
    objcopy -O binary "$bex/kernel.elf" "$bex/kernel.bin" 2>"$bex/objcopy.log"
    check "AA06 flat image produced from the ELF" 0 "$?"
    rm -f "$bex/serial.txt"
    timeout 5s qemu-system-x86_64 -kernel "$bex/kernel.bin" -display none -serial "file:$bex/serial.txt" -monitor none -no-reboot >/dev/null 2>"$bex/qemu.err"
    check "AA06 QEMU boot prints the kernel line on COM1" ok "$(grep -qx 'Luasing baremetal OK' "$bex/serial.txt" 2>/dev/null && echo ok || echo missing)"
    check "AA07 timer interrupt line printed from the handler path" ok "$(grep -qx 'Luasing interrupts OK' "$bex/serial.txt" 2>/dev/null && echo ok || echo missing)"
    check "AA08 reports a non-empty Multiboot map" ok "$(awk -F': ' '/^memory map entries:/{print ($2+0>0)?"ok":"bad"}' "$bex/serial.txt" 2>/dev/null | head -1)"
    check "AA08 reports usable free pages" ok "$(awk -F': ' '/^free pages:/{print ($2+0>0)?"ok":"bad"}' "$bex/serial.txt" 2>/dev/null | head -1)"
    check "AA08 refuses to free a reserved kernel page" ok "$(grep -qx 'free kernel page: no' "$bex/serial.txt" 2>/dev/null && echo ok || echo missing)"
    check "AA08 allocations avoid reserved ranges" ok "$(grep -qx 'alloc a reserved range: no' "$bex/serial.txt" 2>/dev/null && grep -qx 'alloc b reserved range: no' "$bex/serial.txt" 2>/dev/null && echo ok || echo missing)"
    check "AA08 free and reuse succeeds" ok "$(grep -qx 'free a: yes' "$bex/serial.txt" 2>/dev/null && grep -qx 'reused a: yes' "$bex/serial.txt" 2>/dev/null && echo ok || echo missing)"
    a_page="$(sed -n 's/^alloc a: //p' "$bex/serial.txt" 2>/dev/null)"
    a2_page="$(sed -n 's/^realloc a: //p' "$bex/serial.txt" 2>/dev/null)"
    check "AA08 reallocation returns the same page" "$a_page" "$a2_page"
    check "AA08 exhaustion matches the map's usable pages" ok "$(grep -qx 'pages match usable: yes' "$bex/serial.txt" 2>/dev/null && grep -qx 'out of pages again: yes' "$bex/serial.txt" 2>/dev/null && echo ok || echo missing)"
    check "AA08 serial output has the full 15-line report" 15 "$(wc -l <"$bex/serial.txt" 2>/dev/null | tr -d ' ')"
    if command -v objdump >/dev/null 2>&1; then
        disq="$(objdump -d "$bex/kernel.elf" 2>/dev/null)"
        check "AA07 interrupt wrapper returns with iretq" ok "$(printf '%s' "$disq" | grep -q 'iretq' && echo ok || echo missing)"
        check "AA07 IDT is loaded with lidt" ok "$(printf '%s' "$disq" | grep -qE 'lidt' && echo ok || echo missing)"
        check "AA07 ISR wrapper saves general registers" ok "$(printf '%s' "$disq" | grep -A20 '<isr_common>:' | grep -q 'push' && echo ok || echo missing)"
        check "AA07 ISR wrapper aligns the stack for the SysV handler" ok "$(printf '%s' "$disq" | grep -A30 '<isr_common>:' | grep -q 'and.*rsp' && echo ok || echo missing)"
    else
        skip_checks 4 "AA07 ISR disassembly checks (objdump not installed; CI runs them)"
    fi
else
    skip_checks 15 "AA06/AA07/AA08 QEMU boot check (qemu-system-x86_64, objcopy or the linked kernel is missing; CI runs it)"
fi

# ---- C-style .lsgh headers ----
echo '== C-style headers (.lsgh) =='
inc="$out/include"
mkdir -p "$inc"
if compile "$tests/include/main.lsg" "$inc/main.exe"; then
    check "include compiles a .lsgh header diamond" ok ok
    run_capture "$inc/main.exe"
    check "include program exit code" 0 "$run_code"
    check_file "include program output" "$out/.run.out" '42|3'
else
    check "include compiles a .lsgh header diamond" ok "error: $(head -1 "$inc/main.exe.log")"
fi
timeout 60s "$LSGC" "$(hostpath "$tests/include/bad_main.lsg")" --target linux-x64 -o "$(hostpath "$inc/bad.exe")" >"$inc/bad.log" 2>&1
bad_code=$?
check "include error exit code" 1 "$bad_code"
check "include error points into the header" ok "$(grep -q 'bad.lsgh: line 2, column 10' "$inc/bad.log" && echo ok || echo missing)"
check "include error creates no output" absent "$([[ -e "$inc/bad.exe" ]] && echo present || echo absent)"

# ---- AD04 --include-path ----
search="$tests/include/search"
searchinc="$search/inc2"
searchout="$inc/search"
mkdir -p "$searchout"
timeout 60s "$LSGC" "$(hostpath "$search/main42.lsg")" "$(hostpath "$searchinc/answer.lsg")" \
    --target linux-x64 --include-path "$(hostpath "$tests/include")" \
    --include-path "$(hostpath "$searchinc")" \
    -o "$(hostpath "$searchout/main42.exe")" >"$searchout/main42.log" 2>&1
code=$?
check "include path searches the second directory" 0 "$code"
if [[ "$code" = 0 ]]; then
    run_capture "$searchout/main42.exe"
    check_file "include path search output" "$out/.run.out" '42'
else
    check_file "include path search output" "$out/.run.out" '42'
fi
# Resolution must not depend on the compiler's current working directory.
(
    cd "$tests/include" || exit 1
    timeout 60s "$LSGC" "$(hostpath "$search/main42.lsg")" "$(hostpath "$searchinc/answer.lsg")" \
        --target linux-x64 --include-path "$(hostpath "$tests/include")" \
        --include-path "$(hostpath "$searchinc")" \
        -o "$(hostpath "$searchout/cwd.exe")" >"$searchout/cwd.log" 2>&1
) >/dev/null 2>&1
code=$?
check "include path works from another cwd" 0 "$code"
if [[ "$code" = 0 ]]; then
    run_capture "$searchout/cwd.exe"
    check_file "include path other cwd output" "$out/.run.out" '42'
else
    check_file "include path other cwd output" "$out/.run.out" '42'
fi
timeout 60s "$LSGC" "$(hostpath "$search/dedupe.lsg")" "$(hostpath "$searchinc/answer.lsg")" \
    --target linux-x64 --include-path="$(hostpath "$searchinc")" \
    -o "$(hostpath "$searchout/dedupe.exe")" >"$searchout/dedupe.log" 2>&1
code=$?
check "include path reaches the same header by two routes" 0 "$code"
if [[ "$code" = 0 ]]; then
    run_capture "$searchout/dedupe.exe"
    check_file "include path canonical header output" "$out/.run.out" '42'
else
    check_file "include path canonical header output" "$out/.run.out" '42'
fi
timeout 60s "$LSGC" "$(hostpath "$search/missing.lsg")" --target linux-x64 \
    --include-path "$(hostpath "$searchinc")" \
    -o "$(hostpath "$searchout/missing.exe")" >"$searchout/missing.log" 2>&1
code=$?
check "include path missing header exit code" 1 "$code"
check "include path missing header lists tried paths" ok \
    "$(grep -Fq 'tried:' "$searchout/missing.log" && \
       grep -Fq "$search/nothere.lsgh" "$searchout/missing.log" && \
       grep -Fq "$searchinc/nothere.lsgh" "$searchout/missing.log" && echo ok || echo missing)"
check "include path missing header creates no output" absent \
    "$([[ -e "$searchout/missing.exe" ]] && echo present || echo absent)"
"$LSGC" --help >"$searchout/help.log" 2>&1
check "include path is documented in --help" ok \
    "$(grep -q -- '--include-path' "$searchout/help.log" && echo ok || echo missing)"

# ---- AC01 namespaced modules and multiple inputs ----
echo '== AC01 namespaced modules =='
mod="$tests/modules"
modout="$out/modules"
mkdir -p "$modout"
timeout 60s "$LSGC" "$(hostpath "$mod/main.lsg")" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$modout/main.exe")" >"$modout/main.log" 2>&1
modcode=$?
check "modules compile a namespaced library and consumer" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/main.exe"
    check "modules program exit code" 0 "$run_code"
    check_file "modules program output" "$out/.run.out" '7|15|3|3'
else
    check_file "modules program output" "$out/.run.out" '7|15|3|3'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/double.lsg")" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$modout/double.exe")" >"$modout/double.log" 2>&1
modcode=$?
check "modules double include compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/double.exe"
    check_file "modules double include output" "$out/.run.out" '14'
else
    check_file "modules double include output" "$out/.run.out" '14'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/unique.lsg")" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$modout/unique.exe")" >"$modout/unique.log" 2>&1
modcode=$?
check "modules unique unqualified call compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/unique.exe"
    check_file "modules unique unqualified call output" "$out/.run.out" '12'
else
    check_file "modules unique unqualified call output" "$out/.run.out" '12'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/alias.lsg")" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$modout/alias.exe")" >"$modout/alias.log" 2>&1
modcode=$?
check "modules include alias compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/alias.exe"
    check_file "modules include alias output" "$out/.run.out" '15|18'
else
    check_file "modules include alias output" "$out/.run.out" '15|18'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/local_override.lsg")" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$modout/local_override.exe")" >"$modout/local_override.log" 2>&1
modcode=$?
check "modules local definition compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/local_override.exe"
    check_file "modules local definition output" "$out/.run.out" '50|15'
else
    check_file "modules local definition output" "$out/.run.out" '50|15'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/vec_main.lsg")" "$(hostpath "$mod/vecalpha.lsg")" "$(hostpath "$mod/vecbeta.lsg")" --target linux-x64 -o "$(hostpath "$modout/vec_main.exe")" >"$modout/vec_main.log" 2>&1
modcode=$?
check "modules homonymous namespaced types compile" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/vec_main.exe"
    check_file "modules homonymous namespaced types output" "$out/.run.out" '5|20|7|9|0|1'
else
    check_file "modules homonymous namespaced types output" "$out/.run.out" '5|20|7|9|0|1'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/vec_typealias.lsg")" "$(hostpath "$mod/vecalpha.lsg")" "$(hostpath "$mod/vecbeta.lsg")" --target linux-x64 -o "$(hostpath "$modout/vec_typealias.exe")" >"$modout/vec_typealias.log" 2>&1
modcode=$?
check "modules homonymous namespaced aliases compile" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/vec_typealias.exe"
    check_file "modules homonymous namespaced aliases output" "$out/.run.out" '5|20'
else
    check_file "modules homonymous namespaced aliases output" "$out/.run.out" '5|20'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/vec_unique.lsg")" "$(hostpath "$mod/vecalpha.lsg")" --target linux-x64 -o "$(hostpath "$modout/vec_unique.exe")" >"$modout/vec_unique.log" 2>&1
modcode=$?
check "modules unique unqualified type compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/vec_unique.exe"
    check_file "modules unique unqualified type output" "$out/.run.out" '7|0'
else
    check_file "modules unique unqualified type output" "$out/.run.out" '7|0'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/vec_alias.lsg")" "$(hostpath "$mod/vecalpha.lsg")" --target linux-x64 -o "$(hostpath "$modout/vec_alias.exe")" >"$modout/vec_alias.log" 2>&1
modcode=$?
check "modules include alias type compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/vec_alias.exe"
    check_file "modules include alias type output" "$out/.run.out" '7|7'
else
    check_file "modules include alias type output" "$out/.run.out" '7|7'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/vec_global_main.lsg")" "$(hostpath "$mod/vecalpha.lsg")" --target linux-x64 -o "$(hostpath "$modout/vec_global_main.exe")" >"$modout/vec_global_main.log" 2>&1
modcode=$?
check "modules global and namespaced homonymous types compile" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/vec_global_main.exe"
    check_file "modules global and namespaced homonymous types output" "$out/.run.out" '5|100|7'
else
    check_file "modules global and namespaced homonymous types output" "$out/.run.out" '5|100|7'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/paint_use.lsg")" --target linux-x64 -o "$(hostpath "$modout/paint_use.exe")" >"$modout/paint_use.log" 2>&1
modcode=$?
check "modules qualified namespaced enum member compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/paint_use.exe"
    check_file "modules qualified namespaced enum member output" "$out/.run.out" '1|10|10'
else
    check_file "modules qualified namespaced enum member output" "$out/.run.out" '1|10|10'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/ops_use.lsg")" "$(hostpath "$mod/ops.lsg")" --target linux-x64 -o "$(hostpath "$modout/ops_use.exe")" >"$modout/ops_use.log" 2>&1
modcode=$?
check "modules namespaced task as value compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/ops_use.exe"
    check_file "modules namespaced task as value output" "$out/.run.out" '42|42|4|true'
else
    check_file "modules namespaced task as value output" "$out/.run.out" '42|42|4|true'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/includes_forward.lsg")" "$(hostpath "$mod/alpha.lsg")" "$(hostpath "$mod/beta.lsg")" --target linux-x64 -o "$(hostpath "$modout/includes_forward.exe")" >"$modout/includes_forward.log" 2>&1
inc1=$?
timeout 60s "$LSGC" "$(hostpath "$mod/includes_reverse.lsg")" "$(hostpath "$mod/alpha.lsg")" "$(hostpath "$mod/beta.lsg")" --target linux-x64 -o "$(hostpath "$modout/includes_reverse.exe")" >"$modout/includes_reverse.log" 2>&1
inc2=$?
if [[ "$inc1" -eq 0 ]] && [[ "$inc2" -eq 0 ]]; then
    check "modules include order compiles" 0 0
else
    check "modules include order compiles" 0 "$inc1 $inc2"
fi
if [[ "$inc1" -eq 0 ]] && [[ "$inc2" -eq 0 ]]; then
    run_capture "$modout/includes_forward.exe"; o1="$run_out"
    run_capture "$modout/includes_reverse.exe"; o2="$run_out"
    check "modules include order output" '2|3|2|3' "$o1|$o2"
else
    check "modules include order output" '2|3|2|3' ''
fi
timeout 60s "$LSGC" "$(hostpath "$mod/counter_main.lsg")" "$(hostpath "$mod/counter.lsg")" --target linux-x64 -o "$(hostpath "$modout/counter.exe")" >"$modout/counter.log" 2>&1
modcode=$?
check "modules shared named global compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/counter.exe"
    check_file "modules shared named global output" "$out/.run.out" '1|1|1'
else
    check_file "modules shared named global output" "$out/.run.out" '1|1|1'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/plain_main.lsg")" "$(hostpath "$mod/plain.lsg")" --target linux-x64 -o "$(hostpath "$modout/plain.exe")" >"$modout/plain.log" 2>&1
modcode=$?
check "modules no-namespace header compiles" 0 "$modcode"
if [[ "$modcode" -eq 0 ]]; then
    run_capture "$modout/plain.exe"
    check_file "modules no-namespace header output" "$out/.run.out" '49'
else
    check_file "modules no-namespace header output" "$out/.run.out" '49'
fi
timeout 60s "$LSGC" "$(hostpath "$mod/two_main.lsg")" "$(hostpath "$mod/alpha.lsg")" "$(hostpath "$mod/beta.lsg")" --target linux-x64 -o "$(hostpath "$modout/order1.exe")" >"$modout/order1.log" 2>&1
order1=$?
timeout 60s "$LSGC" "$(hostpath "$mod/two_main.lsg")" "$(hostpath "$mod/beta.lsg")" "$(hostpath "$mod/alpha.lsg")" --target linux-x64 -o "$(hostpath "$modout/order2.exe")" >"$modout/order2.log" 2>&1
order2=$?
if [[ "$order1" -eq 0 ]] && [[ "$order2" -eq 0 ]]; then
    check "modules order-independent compilation" 0 0
else
    check "modules order-independent compilation" 0 "$order1 $order2"
fi
if [[ "$order1" -eq 0 ]] && [[ "$order2" -eq 0 ]]; then
    run_capture "$modout/order1.exe"; o1="$run_out"
    run_capture "$modout/order2.exe"; o2="$run_out"
    check "modules order-independent output" '11|12|11|12' "$o1|$o2"
else
    check "modules order-independent output" '11|12|11|12' ''
fi
timeout 60s "$LSGC" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 --emit-object -o "$(hostpath "$modout/math3d.o")" >"$modout/object.log" 2>&1
modcode=$?
check "modules emit an object file" 0 "$modcode"
modfail() { # name message files...
    local name="$1" message="$2"
    shift 2
    local dst="$modout/neg_$name"
    rm -f "$dst"
    local args=()
    for f in "$@"; do args+=("$(hostpath "$mod/$f")"); done
    timeout 60s "$LSGC" "${args[@]}" --target linux-x64 -o "$(hostpath "$dst")" >"$dst.log" 2>&1
    local code=$?
    local flat
    flat="$(tr '\n' ' ' <"$dst.log")"
    if [[ "$code" -ne 0 ]] && printf '%s' "$flat" | grep -qF "$message" && ! printf '%s' "$flat" | grep -qF '#line' && [[ ! -e "$dst" ]]; then
        check "modules reject $name" ok ok
    else
        check "modules reject $name" ok "code=$code $flat"
    fi
}
modfail "missing definition" "has no implementation" neg_missing.lsg
modfail "signature mismatch" "does not match its header declaration" neg_sig.lsg
modfail "duplicate definition" "is defined more than once" neg_dup_a.lsg neg_dup_b.lsg
modfail "private task access" "is not declared in namespace" neg_private_main.lsg neg_private.lsg
modfail "include cycle" "include cycle detected" neg_cycle.lsg
modfail "body in namespaced header" "cannot contain a task body" neg_body.lsg
modfail "namespace in implementation" "may only be declared in a .lsgh header" neg_ns_impl.lsg
modfail "missing main" "missing 'task main'" neg_zero.lsg math3d.lsg
modfail "two main tasks" "more than one 'main'" neg_two_a.lsg neg_two_b.lsg math3d.lsg
modfail "ambiguous unqualified call" "is ambiguous; qualify it with one of" neg_ambiguous.lsg alpha.lsg beta.lsg
modfail "ambiguous implementation" "is ambiguous because included headers declare it in" neg_impl_ambiguous.lsg alpha.lsg beta.lsg
modfail "ambiguous type" "type 'Vec' is ambiguous because included headers declare it in" vec_ambig_type.lsg vecalpha.lsg vecbeta.lsg
modfail "cross-namespace type" "expected vecalpha.Vec but got vecbeta.Vec" vec_cross.lsg vecalpha.lsg vecbeta.lsg
modfail "unknown qualified enum member" "unknown enum value paint.Color.rojo" paint_bad.lsg
modfail "task value signature mismatch" "expected task(text) -> integer but got task(integer) -> integer" ops_bad_sig.lsg ops.lsg
modfail "private task as value" "task 'secret' is private to namespace 'ops'" ops_private.lsg ops.lsg
modfail "duplicate input file" "passed more than once" main.lsg main.lsg math3d.lsg

# ---- AD05: real locations and UTF-8 BOM handling ----
echo '== AD05 diagnostics and BOM (linux-x64) =='
ad05="$out/ad05"
mkdir -p "$ad05"
timeout 60s "$LSGC" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$ad05/zero.exe")" >"$ad05/zero.log" 2>&1
zero_code=$?
if [[ "$zero_code" -eq 1 ]] && grep -qF "missing 'task main'" "$ad05/zero.log" && ! grep -qF '#line' "$ad05/zero.log" && ! grep -qF -- '-->' "$ad05/zero.log"; then
    check "AD05 missing main has no fake location or #line" ok ok
else
    check "AD05 missing main has no fake location or #line" ok "code=$zero_code $(tr '\n' ' ' <"$ad05/zero.log")"
fi
timeout 60s "$LSGC" "$(hostpath "$mod/neg_two_a.lsg")" "$(hostpath "$mod/neg_two_b.lsg")" "$(hostpath "$mod/math3d.lsg")" --target linux-x64 -o "$(hostpath "$ad05/two.exe")" >"$ad05/two.log" 2>&1
two_code=$?
if [[ "$two_code" -eq 1 ]] && grep -qF 'neg_two_a.lsg: line 3' "$ad05/two.log" && grep -qF 'neg_two_b.lsg: line 3' "$ad05/two.log" && ! grep -qF '#line' "$ad05/two.log"; then
    check "AD05 two main tasks report both real locations" ok ok
else
    check "AD05 two main tasks report both real locations" ok "code=$two_code $(tr '\n' ' ' <"$ad05/two.log")"
fi
printf '\357\273\277namespace bomlib\n\nconst BOM_VALUE: integer = 7\n' >"$ad05/header.lsgh"
printf '\357\273\277include "header.lsgh"\n\ntask main()\n    say(bomlib.BOM_VALUE)\nend\n' >"$ad05/main.lsg"
timeout 60s "$LSGC" "$(hostpath "$ad05/main.lsg")" --target linux-x64 -o "$(hostpath "$ad05/main.exe")" >"$ad05/main.log" 2>&1
bom_code=$?
check "AD05 BOM .lsg and .lsgh compile" 0 "$bom_code"
if [[ "$bom_code" -eq 0 ]]; then
    run_capture "$ad05/main.exe"
    check "AD05 BOM program output" 7 "$run_out"
else
    check "AD05 BOM program output" 7 "$(tr '\n' ' ' <"$ad05/main.log")"
fi
printf '\357\273\277task main()\n    say(nope)\nend\n' >"$ad05/bad.lsg"
timeout 60s "$LSGC" "$(hostpath "$ad05/bad.lsg")" --target linux-x64 -o "$(hostpath "$ad05/bad.exe")" >"$ad05/bad.log" 2>&1
bad_code=$?
if [[ "$bad_code" -eq 1 ]] && grep -qF 'line 2, column 9' "$ad05/bad.log"; then
    check "AD05 BOM keeps diagnostic columns unshifted" ok ok
else
    check "AD05 BOM keeps diagnostic columns unshifted" ok "code=$bad_code $(tr '\n' ' ' <"$ad05/bad.log")"
fi
printf 'task main()\n    say(1)\n\357\273\277\n    say(2)\nend\n' >"$ad05/mid.lsg"
timeout 60s "$LSGC" "$(hostpath "$ad05/mid.lsg")" --target linux-x64 -o "$(hostpath "$ad05/mid.exe")" >"$ad05/mid.log" 2>&1
mid_code=$?
if [[ "$mid_code" -eq 1 ]] && grep -qF 'unexpected character' "$ad05/mid.log" && ! grep -qF '#line' "$ad05/mid.log"; then
    check "AD05 rejects a BOM away from the start" ok ok
else
    check "AD05 rejects a BOM away from the start" ok "code=$mid_code $(tr '\n' ' ' <"$ad05/mid.log")"
fi

# ---- repository examples ----
echo '== repository examples (linux-x64) =='
if compile "$root/examples/hola.lsg" "$out/hola"; then
    timeout 10s "$out/hola" >"$out/.run.out" 2>"$out/.run.err"
    check "hello example exit code" 0 "$?"
    check_file "hello example output" "$out/.run.out" 'hello, world|2 + 3 = 5'
else
    check "hello example compiles" ok "error: $(head -1 "$out/hola.log")"
fi
timeout 60s "$LSGC" "$(hostpath "$root/examples/library/main.lsg")" "$(hostpath "$root/examples/library/geometry.lsg")" --target linux-x64 -o "$(hostpath "$out/geometry_demo")" >"$out/geometry_demo.log" 2>&1
check "library example (.lsgh) compiles" 0 "$?"
chmod +x "$out/geometry_demo" 2>/dev/null
if [[ -x "$out/geometry_demo" ]]; then
    run_capture "$out/geometry_demo"
else
    run_code=missing
    : >"$out/.run.out"
fi
check "library example exit code" 0 "$run_code"
check_file "library example output" "$out/.run.out" '25|6|8|0'
lsgc_cli "$(hostpath "$root/examples/arranque.lsg")" --target uefi-x64 -o "$(hostpath "$out/arranque.efi")" >"$out/arranque.log" 2>&1
check "arranque compiles for uefi-x64" 0 "$?"
lsgc_cli "$(hostpath "$tests/uefi/uefi_input.lsg")" --target uefi-x64 -o "$(hostpath "$out/uefi_input.efi")" >"$out/uefi_input.log" 2>&1
check "uefi_input compiles for uefi-x64" 0 "$?"
lsgc_cli "$(hostpath "$tests/uefi/uefi_pointers.lsg")" --target uefi-x64 -o "$(hostpath "$out/uefi_pointers.efi")" >"$out/uefi_pointers.log" 2>&1
check "uefi_pointers compiles for uefi-x64" 0 "$?"
# FFI on uefi-x64 is rejected like every other compile error: exit 1, the
# message names the target that supports it, and no output file appears.
rm -f "$out/ffi_uefi.efi"
lsgc_cli "$(hostpath "$tests/security/sec_ffi_linux.lsg")" --target uefi-x64 -o "$(hostpath "$out/ffi_uefi.efi")" >"$out/ffi_uefi.log" 2>&1
code=$?
check "uefi-x64 rejects foreign tasks exit code" 1 "$code"
check "uefi-x64 rejects foreign tasks message" ok "$(grep -q 'win-x64' "$out/ffi_uefi.log" && echo ok || echo missing)"
check "uefi-x64 rejects foreign tasks no output" absent "$([[ -e "$out/ffi_uefi.efi" ]] && echo present || echo absent)"

echo
# ---- orphan test guard ----
# Every .lsg file under tests/ (tests/out excluded) must be run by this
# runner: as a key of one of the tables, through an explicit path listed in
# direct_linux, or listed in excluded_linux with the reason it cannot run
# here. Files are matched by their full path relative to tests/ (never by
# basename), so security/flow.lsg cannot hide behind lang/flow. The search is
# case-insensitive (-iname): the compiler accepts zz_upper.LSG too, so an
# upload in upper case must fail the guard instead of slipping past it.
declare -A excluded_linux=(
    [lang/ffi]='foreign tasks are win-x64 only'
    [lang/ffi_args]='foreign tasks are win-x64 only'
    [lang/ffi_createfile]='foreign tasks are win-x64 only (7-parameter CreateFileW, run by the Windows suite)'
    [lang/readpwd]='reads stdin; covered by the read_password pipe check'
    [lang/sleep_clamp]='Windows Sleep DWORD clamp test (Linux sleeps in real time)'
    [vault/vault_ok]='vault builtins are win-x64 only; run by the Windows suite'
    [vault/vault_capacity]='vault builtins are win-x64 only; run by the Windows suite'
    [vault/vault_tamper]='vault builtins are win-x64 only; run by the Windows suite'
    [attack/attack]='vault audit; vault builtins are win-x64 only; run by the Windows suite'
    [bench/bench_fib]='benchmark input, not a correctness test (see eval/)'
    [bench/bench_intarray]='benchmark input, not a correctness test (see eval/)'
    [bench/bench_loop]='benchmark input, not a correctness test (see eval/)'
    [interop/win_obj]='COFF object mode is win-x64 only; run by the Windows suite'
)
# Tests that are compiled by an explicit path instead of a table key.
direct_linux=(
    lang/constfold lang/fsenv lang/global_read_line lang/ptr_format lang/read_line
    lang/read_line_full lang/triton_div lang/triton_opt security/fuzz_big_string
    security/fuzz_deep_call security/fuzz_many_funcs
    syntax/a4_text_index_trap uefi/uefi_input uefi/uefi_pointers
    memory/borrow_conflict memory/double_free memory/leak memory/move_reinit
    memory/move_use memory/reuse_after_free memory/unsafe_block
    memory/use_after_free memory/valid_borrow
    memory/realloc_old_invalid memory/realloc_ignored_invalid
    memory/param_free_twice memory/param_free_callee memory/realloc_reassign
    memory/loop_double_free memory/loop_move_reuse memory/loop_reassign_free
    memory/loop_local_owned memory/loop_free_break
    interop/obj_exports interop/obj_empty interop/obj_foreign
    interop/ffi_linux_so interop/ffi_linux_so_mut
    interop/ag06_two_libs interop/ag06_backslash_path
    interop/obj_weak_a interop/obj_weak_b interop/obj_foreign_mut
    interop/ag01_lib_a interop/ag01_lib_b interop/ag01_main_a interop/ag01_main_b
    security/sec_export_reserved_main security/sec_export_reserved_luasing_init
    interop/c_boundary interop/luasing_main interop/callback
    interop/baremetal_mmio interop/baremetal_heap interop/baremetal_trap
    interop/baremetal_min security/baremetal_main security/baremetal_say
    security/baremetal_read_line security/baremetal_file security/baremetal_env
    security/baremetal_time security/baremetal_arg security/baremetal_vault
    security/baremetal_heap security/baremetal_arena security/baremetal_dll
    include/main include/bad_main
    include/search/main42 include/search/dedupe include/search/missing
    include/search/inc2/answer
    modules/alias modules/alpha modules/beta modules/counter modules/counter_main
    modules/double modules/includes_forward modules/includes_reverse
    modules/local_override modules/main modules/math3d modules/plain modules/plain_main
    modules/unique modules/two_main modules/neg_ambiguous modules/neg_body modules/neg_ns_impl
    modules/neg_impl_ambiguous
    modules/neg_cycle modules/neg_dup_a modules/neg_dup_b modules/neg_missing
    modules/neg_private modules/neg_private_main modules/neg_sig
    modules/neg_two_a modules/neg_two_b modules/neg_zero
    modules/vec_alias modules/vec_ambig_type modules/vec_cross modules/vec_global_main
    modules/vec_main modules/vec_typealias modules/vec_unique
    modules/vecalpha modules/vecbeta
    modules/paint_use modules/paint_bad
    modules/ops modules/ops_use modules/ops_bad_sig modules/ops_private
    modules/ops_callback modules/ops_callback_use
)
declare -A referenced_linux=()
for k in "${!expected[@]}"; do referenced_linux["lang/$k"]=1; done
for k in "${!traps[@]}"; do referenced_linux["security/$k"]=1; done
for k in "${!rejects[@]}"; do referenced_linux["security/$k"]=1; done
for k in "${!syn[@]}"; do referenced_linux["syntax/$k"]=1; done
for d in "${direct_linux[@]}"; do referenced_linux["$d"]=1; done
orphans=0
while IFS= read -r f; do
    rel="${f#"$tests"/}"
    name="${rel%.lsg}"
    if [[ -n "${referenced_linux[$name]:-}" ]] || [[ -n "${excluded_linux[$name]:-}" ]]; then
        continue
    fi
    echo "  ORPHAN $rel is not run by this runner and has no exclusion reason"
    orphans=$((orphans + 1))
done < <(find "$tests" -iname '*.lsg' -not -path "$tests/out/*" | sort)
check "no orphan tests" 0 "$orphans"

echo "result: $pass passed, $fail failed, $skipped skipped"
if [[ "$fail" -gt 0 ]]; then
    for n in "${failed[@]}"; do echo "  failure: $n"; done
    exit 1
fi
