//! Standard-library helpers written in Luasing and injected before user code.

/// Standard-library helpers written in Luasing itself. Their names are
/// reserved like the other builtins (`RESERVED_BUILTINS`), so a user task
/// cannot define or shadow them; an unused helper adds no code because only
/// reachable prelude functions are compiled.
pub fn prelude() -> Option<&'static str> {
    Some(PRELUDE)
}

const PRELUDE: &str = r#"
task trim(s: text) -> text
    give trim_end(trim_start(s))
end

task trim_start(s: text) -> text
make n: integer = len(s)
make i: integer = 0
    repeat
        when i >= n
            break
        end
make c: integer = s[i]
        when c == 32 || c == 9 || c == 10 || c == 13
            i = i + 1
        otherwise
            break
        end
    end
    give substr(s, i, n - i)
end

task trim_end(s: text) -> text
make n: integer = len(s)
    repeat
        when n <= 0
            break
        end
make c: integer = s[n - 1]
        when c == 32 || c == 9 || c == 10 || c == 13
            n = n - 1
        otherwise
            break
        end
    end
    give substr(s, 0, n)
end

task chomp(s: text) -> text
make n: integer = len(s)
    when n > 0 && s[n - 1] == 10
        n = n - 1
    end
    when n > 0 && s[n - 1] == 13
        n = n - 1
    end
    give substr(s, 0, n)
end

task replace(s: text, old: text, new: text) -> text
make out: text = ""
make n: integer = len(s)
make m: integer = len(old)
make i: integer = 0
    when m == 0
        give s
    end
    while i < n
        when i + m <= n && substr(s, i, m) == old
            out = out + new
            i = i + m
        otherwise
            out = out + substr(s, i, 1)
            i = i + 1
        end
    end
    give out
end

task upper(s: text) -> text
make out: text = ""
make n: integer = len(s)
make i: integer = 0
    while i < n
make c: integer = s[i]
        when c >= 97 && c <= 122
            c = c - 32
        end
        out = out + to_char(c)
        i = i + 1
    end
    give out
end

task lower(s: text) -> text
make out: text = ""
make n: integer = len(s)
make i: integer = 0
    while i < n
make c: integer = s[i]
        when c >= 65 && c <= 90
            c = c + 32
        end
        out = out + to_char(c)
        i = i + 1
    end
    give out
end

task to_char(c: integer) -> text
    when c <= 0
        give ""
    end
    when c >= 55296 && c <= 57343
        give ""
    end
    when c > 1114111
        give ""
    end
make b: bytes[8] = zero
make n: integer = 0
make v: integer = c
    when v < 128
        b[0] = v
        n = 1
    otherwise
        when v < 2048
            b[0] = 192 + (v >> 6)
            b[1] = 128 + (v & 63)
            n = 2
        otherwise
            when v < 65536
                b[0] = 224 + (v >> 12)
                b[1] = 128 + ((v >> 6) & 63)
                b[2] = 128 + (v & 63)
                n = 3
            otherwise
                b[0] = 240 + ((v >> 18) & 7)
                b[1] = 128 + ((v >> 12) & 63)
                b[2] = 128 + ((v >> 6) & 63)
                b[3] = 128 + (v & 63)
                n = 4
            end
        end
    end
    b[n] = 0
    give to_text(b)
end
"#;
