#!/bin/bash
# Smoke test a Linux lsgc release asset:
#   scripts/smoke_linux.sh <asset> <x86_64|arm64> <expected-version>
# Runs `--version` and compiles + runs a small hello program with the asset.
# The arm64 asset runs under qemu-aarch64; if no qemu-aarch64 binary is on
# the machine the script FAILS instead of skipping, so an arm64 release can
# never be published as executed when it was only inspected.
set -u
asset="$1"
arch="$2"
version="$3"
# A bare file name (lsgc-0.3.2-linux-x86_64) is not on PATH: make it a path in
# the current directory so the shell executes the file instead of searching
# PATH for it.
case "$asset" in
    */*) ;;
    *) asset="./$asset" ;;
esac
tmp="$(mktemp -d)"
# Keep the script's own exit status: POSIX shells (bash 5.3 here) return the
# status of the last command run in the EXIT trap unless the trap exits with
# the saved status itself.
trap 'rc=$?; rm -rf "$tmp"; exit $rc' EXIT

qemu=""
if [[ "$arch" = "arm64" ]]; then
    for c in qemu-aarch64-static qemu-aarch64; do
        if command -v "$c" >/dev/null 2>&1; then qemu="$c"; break; fi
    done
    if [[ -z "$qemu" ]]; then
        echo "smoke: FAIL arm64 execution (no qemu-aarch64-static or qemu-aarch64 on this machine)" >&2
        exit 1
    fi
fi

# Every execution of the asset is bounded: a hung asset must fail the smoke
# in seconds, not at the job timeout (30 s for --version and the compile,
# 10 s for the generated program).
run_asset() {
    if [[ -n "$qemu" ]]; then
        timeout 30s "$qemu" "$asset" "$@"
    else
        timeout 30s "$asset" "$@"
    fi
}
timed_out() { # what exit-code
    if [[ "$2" -eq 124 ]]; then
        echo "smoke: $1 timed out after 30s"
        exit 1
    fi
}

if [[ ! -x "$asset" ]] && [[ -z "$qemu" ]]; then
    echo "smoke: $asset is not an executable file"
    exit 1
fi
got="$(run_asset --version 2>&1)"
code=$?
timed_out "--version" "$code"
if [[ "$code" -ne 0 ]]; then
    echo "smoke: --version failed (exit $code): $got"
    exit 1
fi
echo "smoke: --version -> $got"
if [[ "$got" != "lsgc $version" ]]; then
    echo "smoke: expected [lsgc $version], got [$got]"
    exit 1
fi

cat >"$tmp/hello.lsg" <<'LSG'
task main()
    say("hola")
    say(2 + 3)
end
LSG

run_asset "$tmp/hello.lsg" --target linux-x64 -o "$tmp/hello" >"$tmp/compile.log" 2>&1
code=$?
timed_out "compiling hello" "$code"
if [[ "$code" -ne 0 ]]; then
    echo "smoke: compiling hello failed (exit $code):"
    cat "$tmp/compile.log"
    exit 1
fi
chmod +x "$tmp/hello"
out="$(timeout 10s "$tmp/hello" 2>&1)"
code=$?
if [[ "$code" -eq 124 ]]; then
    echo "smoke: hello timed out after 10s"
    exit 1
fi
if [[ "$code" -ne 0 ]]; then
    echo "smoke: hello failed (exit $code): $out"
    exit 1
fi
if [[ "$out" != "$(printf 'hola\n5')" ]]; then
    echo "smoke: hello printed [$out], expected [hola / 5]"
    exit 1
fi
echo "smoke: OK $arch ($([[ -n "$qemu" ]] && echo "under $qemu" || echo native))"
