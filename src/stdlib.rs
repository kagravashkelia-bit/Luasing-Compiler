//! Standard-library helpers written in Luasing and injected before user code.

/// Standard-library helpers written in Luasing itself. A helper is only
/// added when the program does not define a function with its name, so an
/// existing program that never calls them compiles to the same code as
/// before.
pub fn prelude() -> Option<&'static str> {
    Some(PRELUDE)
}

const PRELUDE: &str = r#"
fn trim(s: text) -> text
    return trim_end(trim_start(s))
end

fn trim_start(s: text) -> text
integer n = len(s)
integer i = 0
    loop
        if i >= n
            break
        end
integer c = s[i]
        if c == 32 || c == 9 || c == 10 || c == 13
            i = i + 1
        else
            break
        end
    end
    return substr(s, i, n - i)
end

fn trim_end(s: text) -> text
integer n = len(s)
    loop
        if n <= 0
            break
        end
integer c = s[n - 1]
        if c == 32 || c == 9 || c == 10 || c == 13
            n = n - 1
        else
            break
        end
    end
    return substr(s, 0, n)
end

fn chomp(s: text) -> text
integer n = len(s)
    if n > 0 && s[n - 1] == 10
        n = n - 1
        if n > 0 && s[n - 1] == 13
            n = n - 1
        end
    end
    return substr(s, 0, n)
end

fn replace(s: text, old: text, new: text) -> text
text out = ""
integer n = len(s)
integer m = len(old)
integer i = 0
    if m == 0
        return s
    end
    while i < n
        if i + m <= n && substr(s, i, m) == old
            out = out + new
            i = i + m
        else
            out = out + substr(s, i, 1)
            i = i + 1
        end
    end
    return out
end

fn upper(s: text) -> text
text out = ""
integer n = len(s)
integer i = 0
    while i < n
integer c = s[i]
        if c >= 97 && c <= 122
            c = c - 32
        end
        out = out + to_char(c)
        i = i + 1
    end
    return out
end

fn lower(s: text) -> text
text out = ""
integer n = len(s)
integer i = 0
    while i < n
integer c = s[i]
        if c >= 65 && c <= 90
            c = c + 32
        end
        out = out + to_char(c)
        i = i + 1
    end
    return out
end

fn to_char(c: integer) -> text
bytes[8] b = zero
integer n = 0
integer v = c
    if v < 0
        v = 0
    end
    if v < 128
        b[0] = v
        n = 1
    else
        if v < 2048
            b[0] = 192 + (v >> 6)
            b[1] = 128 + (v & 63)
            n = 2
        else
            if v < 65536
                b[0] = 224 + (v >> 12)
                b[1] = 128 + ((v >> 6) & 63)
                b[2] = 128 + (v & 63)
                n = 3
            else
                b[0] = 240 + ((v >> 18) & 7)
                b[1] = 128 + ((v >> 12) & 63)
                b[2] = 128 + ((v >> 6) & 63)
                b[3] = 128 + (v & 63)
                n = 4
            end
        end
    end
    b[n] = 0
    return to_text(b)
end
"#;
