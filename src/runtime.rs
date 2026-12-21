use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::asm::{Asm, Cond, Mem, Reg};
use crate::ast::Type;
use crate::pe::{iat_label, DataSection};
use crate::Target;

pub type Imports = BTreeMap<String, BTreeSet<String>>;

/// Size of the bump-allocated text arena used by concatenation and
/// integer-to-text conversion. It lives in `.bss` (virtual, demand-zero),
/// so it does not add bytes to the executable file on disk.
const TEXT_ARENA_SIZE: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Builtin {
    Print,
    Println,
    PrintInt,
    PrintlnInt,
    PrintReal,
    PrintlnReal,
    Eprint,
    Eprintln,
    EprintInt,
    EprintlnInt,
    EprintReal,
    EprintlnReal,
    StrLen,
    StrEq,
    BytesToStr,
    Argc,
    Arg,
    Exit,
    ReadLine,
    ReadPassword,
    ReadFile,
    WriteFile,
    FileExists,
    VaultCreate,
    VaultLogin,
    SleepMs,
    Abs,
    Min,
    Max,
    Concat,
    ToString,
    StartsWith,
    EndsWith,
    Contains,
    IndexOf,
    System,
    WriteText,
    Substr,
    Slice,
    ReadText,
    WriteTextFile,
    AppendText,
    ParseInt,
    SplitInto,
    LenBytes,
    StrCmp,
    ToHex,
    ToBin,
    ListDir,
    Mkdir,
    Remove,
    GetEnv,
    RandomInt,
    TimeMs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamTy {
    Int,
    Bool,
    Str,
    Bytes,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub params: &'static [ParamTy],
    pub ret: Type,
}

impl Builtin {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "print" => Builtin::Print,
            "println" => Builtin::Println,
            "eprint" => Builtin::Eprint,
            "eprintln" => Builtin::Eprintln,
            "len" => Builtin::StrLen,
            "str_eq" => Builtin::StrEq,
            "to_text" => Builtin::BytesToStr,
            "argc" => Builtin::Argc,
            "arg" => Builtin::Arg,
            "exit" => Builtin::Exit,
            "read_line" => Builtin::ReadLine,
            "read_password" => Builtin::ReadPassword,
            "read_file" => Builtin::ReadFile,
            "write_file" => Builtin::WriteFile,
            "file_exists" => Builtin::FileExists,
            "create_vault" => Builtin::VaultCreate,
            "enter_vault" => Builtin::VaultLogin,
            "sleep" => Builtin::SleepMs,
            "abs" => Builtin::Abs,
            "min" => Builtin::Min,
            "max" => Builtin::Max,
            "concat" => Builtin::Concat,
            "to_string" => Builtin::ToString,
            "starts_with" => Builtin::StartsWith,
            "ends_with" => Builtin::EndsWith,
            "contains" => Builtin::Contains,
            "index_of" => Builtin::IndexOf,
            "system" => Builtin::System,
            "write_text" => Builtin::WriteText,
            "substr" => Builtin::Substr,
            "slice" => Builtin::Slice,
            "read_text" => Builtin::ReadText,
            "write_text_file" => Builtin::WriteTextFile,
            "append_text" => Builtin::AppendText,
            "parse_int" => Builtin::ParseInt,
            "split_into" => Builtin::SplitInto,
            "len_bytes" => Builtin::LenBytes,
            "str_cmp" => Builtin::StrCmp,
            "to_hex" => Builtin::ToHex,
            "to_bin" => Builtin::ToBin,
            "list_dir" => Builtin::ListDir,
            "mkdir" => Builtin::Mkdir,
            "remove" => Builtin::Remove,
            "getenv" => Builtin::GetEnv,
            "random_integer" => Builtin::RandomInt,
            "time_ms" => Builtin::TimeMs,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Builtin::Print => "print",
            Builtin::Println => "println",
            Builtin::Eprint => "eprint",
            Builtin::Eprintln => "eprintln",
            Builtin::PrintInt => "print_int",
            Builtin::PrintlnInt => "println_int",
            Builtin::PrintReal => "print_real",
            Builtin::PrintlnReal => "println_real",
            Builtin::EprintInt => "eprint_int",
            Builtin::EprintlnInt => "eprintln_int",
            Builtin::EprintReal => "eprint_real",
            Builtin::EprintlnReal => "eprintln_real",
            Builtin::StrLen => "length",
            Builtin::StrEq => "texts_equal",
            Builtin::BytesToStr => "bytes_to_text",
            Builtin::Argc => "argument_count",
            Builtin::Arg => "argument",
            Builtin::Exit => "exit",
            Builtin::ReadLine => "read_line",
            Builtin::ReadPassword => "read_password",
            Builtin::ReadFile => "read_file",
            Builtin::WriteFile => "write_file",
            Builtin::FileExists => "file_exists",
            Builtin::VaultCreate => "create_vault",
            Builtin::VaultLogin => "enter_vault",
            Builtin::SleepMs => "sleep",
            Builtin::Abs => "absolute",
            Builtin::Min => "minimum",
            Builtin::Max => "maximum",
            Builtin::Concat => "concat",
            Builtin::ToString => "to_string",
            Builtin::StartsWith => "starts_with",
            Builtin::EndsWith => "ends_with",
            Builtin::Contains => "contains",
            Builtin::IndexOf => "index_of",
            Builtin::System => "system",
            Builtin::WriteText => "write_text",
            Builtin::Substr => "substr",
            Builtin::Slice => "slice",
            Builtin::ReadText => "read_text",
            Builtin::WriteTextFile => "write_text_file",
            Builtin::AppendText => "append_text",
            Builtin::ParseInt => "parse_int",
            Builtin::SplitInto => "split_into",
            Builtin::LenBytes => "len_bytes",
            Builtin::StrCmp => "str_cmp",
            Builtin::ToHex => "to_hex",
            Builtin::ToBin => "to_bin",
            Builtin::ListDir => "list_dir",
            Builtin::Mkdir => "mkdir",
            Builtin::Remove => "remove",
            Builtin::GetEnv => "getenv",
            Builtin::RandomInt => "random_integer",
            Builtin::TimeMs => "time_ms",
        }
    }

    pub fn label(self) -> String {
        format!("__bi_{}", self.name())
    }

    pub fn spec(self) -> Spec {
        match self {
            Builtin::Print | Builtin::Println | Builtin::Eprint | Builtin::Eprintln => Spec {
                params: &[ParamTy::Str],
                ret: Type::Void,
            },
            Builtin::PrintInt
            | Builtin::PrintlnInt
            | Builtin::EprintInt
            | Builtin::EprintlnInt
            | Builtin::PrintReal
            | Builtin::PrintlnReal
            | Builtin::EprintReal
            | Builtin::EprintlnReal => Spec {
                params: &[ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::StrLen => Spec {
                params: &[ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::StrEq => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Bool,
            },
            Builtin::BytesToStr => Spec {
                params: &[ParamTy::Bytes],
                ret: Type::Str,
            },
            Builtin::Argc => Spec {
                params: &[],
                ret: Type::Int,
            },
            Builtin::Arg => Spec {
                params: &[ParamTy::Int],
                ret: Type::Str,
            },
            Builtin::Exit => Spec {
                params: &[ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::ReadLine | Builtin::ReadPassword => Spec {
                params: &[ParamTy::Bytes],
                ret: Type::Int,
            },
            Builtin::ReadFile => Spec {
                params: &[ParamTy::Str, ParamTy::Bytes],
                ret: Type::Int,
            },
            Builtin::WriteFile => Spec {
                params: &[ParamTy::Str, ParamTy::Bytes, ParamTy::Int],
                ret: Type::Int,
            },
            Builtin::FileExists => Spec {
                params: &[ParamTy::Str],
                ret: Type::Bool,
            },
            Builtin::VaultCreate | Builtin::VaultLogin => Spec {
                params: &[ParamTy::Str, ParamTy::Bytes, ParamTy::Int],
                ret: Type::Int,
            },
            Builtin::SleepMs => Spec {
                params: &[ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::Abs => Spec {
                params: &[ParamTy::Int],
                ret: Type::Int,
            },
            Builtin::Min => Spec {
                params: &[ParamTy::Int; 2],
                ret: Type::Int,
            },
            Builtin::Max => Spec {
                params: &[ParamTy::Int; 2],
                ret: Type::Int,
            },
            Builtin::Concat => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Str,
            },
            Builtin::ToString => Spec {
                params: &[ParamTy::Int],
                ret: Type::Str,
            },
            Builtin::StartsWith | Builtin::EndsWith | Builtin::Contains => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Bool,
            },
            Builtin::IndexOf => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::System => Spec {
                params: &[ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::WriteText => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::Substr => Spec {
                params: &[ParamTy::Str, ParamTy::Int, ParamTy::Int],
                ret: Type::Str,
            },
            Builtin::Slice => Spec {
                params: &[ParamTy::Str, ParamTy::Int, ParamTy::Int],
                ret: Type::Str,
            },
            Builtin::ReadText => Spec {
                params: &[ParamTy::Str],
                ret: Type::Str,
            },
            Builtin::WriteTextFile => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Bool,
            },
            Builtin::AppendText => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Bool,
            },
            Builtin::ParseInt => Spec {
                params: &[ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::SplitInto => Spec {
                params: &[ParamTy::Str, ParamTy::Str, ParamTy::Bytes],
                ret: Type::Int,
            },
            Builtin::LenBytes => Spec {
                params: &[ParamTy::Bytes],
                ret: Type::Int,
            },
            Builtin::StrCmp => Spec {
                params: &[ParamTy::Str, ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::ToHex | Builtin::ToBin => Spec {
                params: &[ParamTy::Int],
                ret: Type::Str,
            },
            Builtin::ListDir => Spec {
                params: &[ParamTy::Str],
                ret: Type::Str,
            },
            Builtin::Mkdir | Builtin::Remove => Spec {
                params: &[ParamTy::Str],
                ret: Type::Int,
            },
            Builtin::GetEnv => Spec {
                params: &[ParamTy::Str],
                ret: Type::Str,
            },
            Builtin::RandomInt => Spec {
                params: &[ParamTy::Int, ParamTy::Int],
                ret: Type::Int,
            },
            Builtin::TimeMs => Spec {
                params: &[],
                ret: Type::Int,
            },
        }
    }

    pub fn available(self, target: Target) -> bool {
        match target {
            Target::WinX64 => true,
            Target::LinuxX64 => matches!(
                self,
                Builtin::Print
                    | Builtin::Println
                    | Builtin::Eprint
                    | Builtin::Eprintln
                    | Builtin::PrintInt
                    | Builtin::PrintlnInt
                    | Builtin::PrintReal
                    | Builtin::PrintlnReal
                    | Builtin::EprintInt
                    | Builtin::EprintlnInt
                    | Builtin::EprintReal
                    | Builtin::EprintlnReal
                    | Builtin::StrLen
                    | Builtin::StrEq
                    | Builtin::BytesToStr
                    | Builtin::ReadLine
                    | Builtin::ReadPassword
                    | Builtin::ReadFile
                    | Builtin::WriteFile
                    | Builtin::FileExists
                    | Builtin::Argc
                    | Builtin::Arg
                    | Builtin::Exit
                    | Builtin::SleepMs
                    | Builtin::Abs
                    | Builtin::Min
                    | Builtin::Max
                    | Builtin::Concat
                    | Builtin::ToString
                    | Builtin::StartsWith
                    | Builtin::EndsWith
                    | Builtin::Contains
                    | Builtin::IndexOf
                    | Builtin::System
                    | Builtin::WriteText
                    | Builtin::Substr
                    | Builtin::Slice
                    | Builtin::ReadText
                    | Builtin::WriteTextFile
                    | Builtin::AppendText
                    | Builtin::ParseInt
                    | Builtin::SplitInto
                    | Builtin::LenBytes
                    | Builtin::StrCmp
                    | Builtin::ToHex
                    | Builtin::ToBin
                    | Builtin::ListDir
                    | Builtin::Mkdir
                    | Builtin::Remove
                    | Builtin::GetEnv
                    | Builtin::RandomInt
                    | Builtin::TimeMs
            ),
            Target::UefiX64 => matches!(
                self,
                Builtin::Print
                    | Builtin::Println
                    | Builtin::Eprint
                    | Builtin::Eprintln
                    | Builtin::PrintInt
                    | Builtin::PrintlnInt
                    | Builtin::PrintReal
                    | Builtin::PrintlnReal
                    | Builtin::EprintInt
                    | Builtin::EprintlnInt
                    | Builtin::EprintReal
                    | Builtin::EprintlnReal
                    | Builtin::StrLen
                    | Builtin::StrEq
                    | Builtin::BytesToStr
                    | Builtin::ReadLine
                    | Builtin::ReadPassword
                    | Builtin::Concat
                    | Builtin::ToString
                    | Builtin::StartsWith
                    | Builtin::EndsWith
                    | Builtin::Contains
                    | Builtin::IndexOf
                    | Builtin::Substr
                    | Builtin::Slice
                    | Builtin::ParseInt
                    | Builtin::SplitInto
                    | Builtin::LenBytes
                    | Builtin::StrCmp
                    | Builtin::ToHex
                    | Builtin::ToBin
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrapKind {
    Bounds,
    Division,
    Shift,
    Arena,
    Overflow,
    Stack,
}

pub fn trap_message(kind: TrapKind) -> &'static str {
    match kind {
        TrapKind::Bounds => "__rt_msg_bounds",
        TrapKind::Division => "__rt_msg_division",
        TrapKind::Shift => "__rt_msg_shift",
        TrapKind::Arena => "__rt_msg_arena",
        TrapKind::Overflow => "__rt_msg_overflow",
        TrapKind::Stack => "__rt_msg_stack",
    }
}

pub fn trap_code(kind: TrapKind) -> i64 {
    match kind {
        TrapKind::Bounds => 70,
        TrapKind::Division => 71,
        TrapKind::Shift => 72,
        TrapKind::Arena => 73,
        TrapKind::Overflow => 74,
        TrapKind::Stack => 75,
    }
}

pub struct EmitRequest {
    pub target: Target,
    pub used: BTreeSet<Builtin>,
    pub traps: BTreeSet<TrapKind>,
    pub main_label: String,
    pub main_void: bool,
}

pub fn emit(
    asm: &mut Asm,
    data: &mut DataSection,
    req: &EmitRequest,
    saved_temps: &[Reg],
) -> Result<Imports, String> {
    let mut g = RuntimeGen {
        asm,
        data,
        imports: Imports::new(),
        target: req.target,
        emitted: HashSet::new(),
        saved_temps,
    };
    g.add_data("__rt_newline", &[0x0A, 0], 1)?;
    g.add_data("__rt_empty", &[0], 1)?;
    if !req.traps.contains(&TrapKind::Arena) {
        g.add_data("__rt_msg_arena", b"error: text memory exhausted\n\0", 1)?;
    }
    for kind in &req.traps {
        let bytes: &[u8] = match kind {
            TrapKind::Bounds => b"error: index out of range\n\0",
            TrapKind::Division => b"error: invalid division\n\0",
            TrapKind::Shift => b"error: invalid shift\n\0",
            TrapKind::Arena => b"error: text memory exhausted\n\0",
            TrapKind::Overflow => b"error: integer overflow\n\0",
            TrapKind::Stack => b"error: call stack exhausted\n\0",
        };
        g.add_data(trap_message(*kind), bytes, 1)?;
    }
    if !req.traps.is_empty() {
        g.ensure("__rt_trap")?;
    }
    for b in &req.used {
        g.emit_builtin(*b)?;
    }
    g.emit_entry(&req.main_label, req.main_void)?;
    Ok(g.imports)
}

struct RuntimeGen<'a> {
    asm: &'a mut Asm,
    data: &'a mut DataSection,
    imports: Imports,
    target: Target,
    emitted: HashSet<String>,
    /// Callee-saved registers the program's functions borrow for expression
    /// temporaries; the entry point saves and restores them around `main`.
    saved_temps: &'a [Reg],
}

impl<'a> RuntimeGen<'a> {
    fn add_data(&mut self, label: &str, bytes: &[u8], align: usize) -> Result<(), String> {
        self.data.add_rdata(label, bytes, align)
    }

    fn add_bss(&mut self, label: &str, size: usize, align: usize) -> Result<(), String> {
        self.data.add_bss(label, size, align)?;
        Ok(())
    }

    fn add_utf16(&mut self, label: &str, text: &str) -> Result<(), String> {
        let mut bytes = Vec::new();
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes.extend_from_slice(&[0, 0]);
        self.add_data(label, &bytes, 2)
    }

    fn import(&mut self, dll: &str, func: &str) {
        self.imports
            .entry(dll.to_string())
            .or_default()
            .insert(func.to_string());
    }

    fn call_import(&mut self, dll: &str, func: &str) {
        self.import(dll, func);
        self.asm.call_import(&iat_label(dll, func));
    }

    fn pad16(&mut self) {
        while self.asm.pos() % 16 != 0 {
            self.asm.raw(&[0x90]);
        }
    }

    /// `syscall` with the number in RAX (Linux x86-64: args in RDI, RSI,
    /// RDX, R10, R8, R9; result in RAX).
    fn syscall(&mut self, number: i64) {
        self.asm.mov_ri(Reg::Rax, number);
        self.asm.raw(&[0x0F, 0x05]);
    }

    fn prologue(&mut self, frame: i32) {
        self.asm.push_r(Reg::Rbp);
        self.asm.mov_rr(Reg::Rbp, Reg::Rsp);
        self.asm.sub_rsp(frame);
    }

    fn epilogue(&mut self) {
        self.asm.leave();
        self.asm.ret();
    }

    fn ensure(&mut self, name: &str) -> Result<(), String> {
        if self.emitted.contains(name) {
            return Ok(());
        }
        self.emitted.insert(name.to_string());
        match name {
            "__rt_strlen" => self.emit_strlen(),
            "__rt_streq" => self.emit_streq(),
            "__rt_alloc" => self.emit_alloc(),
            "__rt_index_of" => self.emit_index_of_helper(),
            "__rt_memzero" => self.emit_memzero(),
            "__rt_memcpy" => self.emit_memcpy(),
            "__rt_i64_to_str" => self.emit_i64_to_str(),
            "__rt_f64_to_str" => self.emit_f64_to_str(),
            "__rt_to_base" => self.emit_to_base_helper(),
            "__rt_trap" => self.emit_trap(),
            "__rt_write_all" => {
                if self.target == Target::LinuxX64 {
                    self.emit_linux_write_all()
                } else {
                    self.emit_write_all()
                }
            }
            "__rt_write_stdout" => self.emit_write_stdout(),
            "__rt_write_stderr" => self.emit_write_stderr(),
            "__rt_args_init" => self.emit_args_init(),
            "__rt_read_entire_file" => self.emit_read_entire_file(),
            "__rt_write_entire_file" => self.emit_write_entire_file(),
            "__rt_console_read" => {
                if self.target == Target::LinuxX64 {
                    self.emit_linux_console_read()
                } else {
                    self.emit_console_read()
                }
            }
            "__rt_memeq" => self.emit_memeq(),
            "__rt_ct_eq" => self.emit_ct_eq(),
            "__rt_gcm" => self.emit_gcm(),
            "__rt_uefi_putc" => self.emit_uefi_putc(),
            "__rt_uefi_console_read" => self.emit_uefi_console_read(),
            "__rt_vault_common" | "__rt_derive_key" => self.emit_vault_common(),
            "__rt_vault_create" => self.emit_vault_create_impl(),
            "__rt_vault_login" => self.emit_vault_login_impl(),
            "__rt_uefi_write" => self.emit_uefi_write(),
            other => Err(format!("runtime: unknown internal helper {other}")),
        }
    }

    fn emit_builtin(&mut self, b: Builtin) -> Result<(), String> {
        let label = b.label();
        if !self.emitted.insert(label.clone()) {
            return Ok(());
        }
        match b {
            Builtin::Print => self.emit_print(&label, false, false),
            Builtin::Println => self.emit_print(&label, true, false),
            Builtin::Eprint => self.emit_print(&label, false, true),
            Builtin::Eprintln => self.emit_print(&label, true, true),
            Builtin::PrintInt => self.emit_print_int(&label, false, false),
            Builtin::PrintlnInt => self.emit_print_int(&label, true, false),
            Builtin::PrintReal => self.emit_print_real(&label, false, false),
            Builtin::PrintlnReal => self.emit_print_real(&label, true, false),
            Builtin::EprintInt => self.emit_print_int(&label, false, true),
            Builtin::EprintlnInt => self.emit_print_int(&label, true, true),
            Builtin::EprintReal => self.emit_print_real(&label, false, true),
            Builtin::EprintlnReal => self.emit_print_real(&label, true, true),
            Builtin::StrLen => self.emit_alias(&label, "__rt_strlen"),
            Builtin::StrEq => self.emit_alias(&label, "__rt_streq"),
            Builtin::BytesToStr => self.emit_bytes_to_str(&label),
            Builtin::Argc => self.emit_argc(&label),
            Builtin::Arg => self.emit_arg(&label),
            Builtin::Exit => self.emit_exit(&label),
            Builtin::SleepMs => self.emit_sleep(&label),
            Builtin::FileExists => self.emit_file_exists(&label),
            Builtin::ReadLine => self.emit_console_builtin(&label, false),
            Builtin::ReadPassword => self.emit_console_builtin(&label, true),
            Builtin::ReadFile => self.emit_read_file(&label),
            Builtin::WriteFile => self.emit_write_file(&label),
            Builtin::Abs => self.emit_abs(&label),
            Builtin::Min => self.emit_minmax(&label, true),
            Builtin::Max => self.emit_minmax(&label, false),
            Builtin::VaultCreate => self.emit_vault_wrapper(&label, true),
            Builtin::VaultLogin => self.emit_vault_wrapper(&label, false),
            Builtin::Concat => self.emit_concat(&label),
            Builtin::ToString => self.emit_to_string(&label),
            Builtin::StartsWith => self.emit_starts_with(&label),
            Builtin::EndsWith => self.emit_ends_with(&label),
            Builtin::Contains => self.emit_contains(&label),
            Builtin::IndexOf => self.emit_index_of(&label),
            Builtin::System => self.emit_system(&label),
            Builtin::WriteText => self.emit_write_text(&label),
            Builtin::Substr => self.emit_substr(&label),
            Builtin::Slice => self.emit_slice(&label),
            Builtin::ReadText => self.emit_read_text(&label),
            Builtin::WriteTextFile => self.emit_write_text_file(&label),
            Builtin::AppendText => self.emit_append_text(&label),
            Builtin::ParseInt => self.emit_parse_int(&label),
            Builtin::SplitInto => self.emit_split_into(&label),
            Builtin::LenBytes => self.emit_len_bytes(&label),
            Builtin::StrCmp => self.emit_str_cmp(&label),
            Builtin::ToHex => self.emit_to_base(&label, 15, 4),
            Builtin::ToBin => self.emit_to_base(&label, 1, 1),
            Builtin::ListDir => self.emit_list_dir(&label),
            Builtin::Mkdir => self.emit_mkdir(&label),
            Builtin::Remove => self.emit_remove(&label),
            Builtin::GetEnv => self.emit_getenv(&label),
            Builtin::RandomInt => self.emit_random_int(&label),
            Builtin::TimeMs => self.emit_time_ms(&label),
        }
    }

    fn emit_entry(&mut self, main: &str, main_void: bool) -> Result<(), String> {
        self.pad16();
        self.asm.label("__entry");
        if self.target == Target::LinuxX64 {
            // The kernel enters with RSP pointing at argc, then argv. Save it
            // before the prologue moves the stack.
            self.add_bss("__rt_initial_sp", 8, 8)?;
            self.asm.mov_mr(Mem::rip("__rt_initial_sp"), Reg::Rsp);
        }
        self.asm.push_r(Reg::Rbp);
        self.asm.mov_rr(Reg::Rbp, Reg::Rsp);
        self.asm.sub_rsp(32);
        for r in self.saved_temps {
            self.asm.push_r(*r);
        }
        match self.target {
            Target::WinX64 => {
                self.asm.call_label(main);
                if main_void {
                    self.asm.xor_eax_eax();
                }
                self.asm.mov_rr(Reg::Rcx, Reg::Rax);
                self.call_import("kernel32.dll", "ExitProcess");
                self.asm.int3();
            }
            Target::LinuxX64 => {
                // Align the stack for the System V ABI before calling main.
                self.asm.and_ri(Reg::Rsp, -16);
                self.asm.call_label(main);
                if main_void {
                    self.asm.xor_eax_eax();
                }
                self.asm.mov_rr(Reg::Rdi, Reg::Rax);
                self.syscall(60);
                self.asm.int3();
            }
            Target::UefiX64 => {
                self.add_bss("__rt_system_table", 8, 8)?;
                self.asm.mov_mr(Mem::rip("__rt_system_table"), Reg::Rdx);
                self.asm.call_label(main);
                self.asm.xor_eax_eax();
                for r in self.saved_temps.iter().rev() {
                    self.asm.pop_r(*r);
                }
                self.asm.leave();
                self.asm.ret();
            }
        }
        Ok(())
    }

    fn emit_abs(&mut self, label: &str) -> Result<(), String> {
        let done = format!("{label}_done");
        self.asm.label(label);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ge, &done);
        self.asm.neg_r(Reg::Rax);
        self.asm.label(&done);
        self.asm.ret();
        Ok(())
    }

    /// `min(a, b)` (`want_min`) or `max(a, b)`; both arguments are ints.
    fn emit_minmax(&mut self, label: &str, want_min: bool) -> Result<(), String> {
        let take_rcx = format!("{label}_rcx");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.asm.cmp_rr(Reg::Rcx, Reg::Rdx);
        self.asm
            .jcc(if want_min { Cond::Le } else { Cond::Ge }, &take_rcx);
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.jmp_label(&done);
        self.asm.label(&take_rcx);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.label(&done);
        self.asm.ret();
        Ok(())
    }

    fn emit_alias(&mut self, label: &str, target: &str) -> Result<(), String> {
        self.ensure(target)?;
        self.asm.label(label);
        self.asm.jmp_label(target);
        Ok(())
    }

    fn emit_bytes_to_str(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.inc_r(Reg::Rax);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label("__bi_bytes_to_str_scan");
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_rr(Reg::R8, Reg::Rdx);
        self.asm.jcc(Cond::Ae, "__bi_bytes_to_str_done");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, "__bi_bytes_to_str_done");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mr_byte(Mem::index(Reg::R10, Reg::R8, 1, 0), Reg::R9);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__bi_bytes_to_str_scan");
        self.asm.label("__bi_bytes_to_str_done");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R10, Reg::R8, 1, 0), 0);
        self.asm.mov_rr(Reg::Rax, Reg::R10);
        self.epilogue();
        Ok(())
    }

    // ---- cadenas y memoria ----
    fn emit_strlen(&mut self) -> Result<(), String> {
        self.asm.label("__rt_strlen");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_strlen_loop");
        self.asm
            .movzx_rm8(Reg::Rdx, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::E, "__rt_strlen_done");
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_strlen_loop");
        self.asm.label("__rt_strlen_done");
        self.asm.ret();
        Ok(())
    }

    /// Bump allocator for immutable runtime texts. Input: RAX = bytes.
    /// Output: RAX = pointer. Traps with exit code 73 when the arena is full.
    /// Leaf routine: preserves every register except RAX/RCX/RDX.
    fn emit_alloc(&mut self) -> Result<(), String> {
        self.add_bss("__rt_arena", TEXT_ARENA_SIZE, 16)?;
        self.add_bss("__rt_arena_off", 8, 8)?;
        self.ensure("__rt_trap")?;
        let ok = "__rt_alloc_ok";
        self.asm.label("__rt_alloc");
        self.asm.add_ri(Reg::Rax, 7);
        self.asm.and_ri(Reg::Rax, -8);
        self.asm.mov_rm(Reg::Rcx, Mem::rip("__rt_arena_off"));
        self.asm.mov_rr(Reg::Rdx, Reg::Rcx);
        self.asm.add_rr(Reg::Rdx, Reg::Rax);
        self.asm.cmp_ri(Reg::Rdx, TEXT_ARENA_SIZE as i64);
        self.asm.jcc(Cond::Be, ok);
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::Arena));
        self.asm
            .lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::Arena)));
        // Keep RSP 16-byte aligned at the call even though this leaf was
        // entered with an 8-mod-16 stack (return address pushed).
        self.asm.sub_rsp(8);
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
        self.asm.label(ok);
        self.asm.mov_mr(Mem::rip("__rt_arena_off"), Reg::Rdx);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_arena"));
        self.asm.add_rr(Reg::Rax, Reg::Rcx);
        self.asm.ret();
        Ok(())
    }

    /// `concat(left: text, right: text) -> text` (also used by `left + right`).
    fn emit_concat(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let l_len1 = format!("{label}_len1");
        let l_len1_done = format!("{label}_len1_done");
        let l_len2 = format!("{label}_len2");
        let l_len2_done = format!("{label}_len2_done");
        let l_copy1 = format!("{label}_copy1");
        let l_copy1_done = format!("{label}_copy1_done");
        let l_copy2 = format!("{label}_copy2");
        let l_copy2_done = format!("{label}_copy2_done");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // left
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // right
                                                             // length of left
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_len1);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &l_len1_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_len1);
        self.asm.label(&l_len1_done);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        // length of right
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_len2);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &l_len2_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_len2);
        self.asm.label(&l_len2_done);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        // allocate len1 + len2 + 1
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // dst
                                                             // copy left
        self.asm.mov_rr(Reg::R8, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -24));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_copy1);
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::Ae, &l_copy1_done);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::Rax, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_copy1);
        self.asm.label(&l_copy1_done);
        // copy right starting at dst + len1
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.add_rr(Reg::R8, Reg::R10);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l_copy2);
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::Ae, &l_copy2_done);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::Rax, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l_copy2);
        self.asm.label(&l_copy2_done);
        // NUL terminator at dst[len1 + len2]
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::R10, Reg::R11);
        self.asm
            .mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        Ok(())
    }

    /// `to_string(value: integer) -> text`.
    fn emit_to_string(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.ensure("__rt_i64_to_str")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_ri(Reg::Rax, 24);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_i64_to_str");
        self.epilogue();
        Ok(())
    }

    fn emit_starts_with(&mut self, label: &str) -> Result<(), String> {
        let loop_l = format!("{label}_loop");
        let yes = format!("{label}_yes");
        let no = format!("{label}_no");
        self.asm.label(label);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rdx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &yes);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::Ne, &no);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&yes);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        self.asm.label(&no);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    fn emit_ends_with(&mut self, label: &str) -> Result<(), String> {
        let l1 = format!("{label}_l1");
        let l1_done = format!("{label}_l1_done");
        let l2 = format!("{label}_l2");
        let l2_done = format!("{label}_l2_done");
        let cmp_l = format!("{label}_cmp");
        let yes = format!("{label}_yes");
        let no = format!("{label}_no");
        self.asm.label(label);
        // len(text) in RAX
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&l1);
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, &l1_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&l1);
        self.asm.label(&l1_done);
        // len(suffix) in R9
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&l2);
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rdx, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, &l2_done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&l2);
        self.asm.label(&l2_done);
        self.asm.cmp_rr(Reg::Rax, Reg::R9);
        self.asm.jcc(Cond::B, &no); // len(text) < len(suffix)
        self.asm.sub_rr(Reg::Rax, Reg::R9); // start offset
        self.asm.add_rr(Reg::Rcx, Reg::Rax); // base of suffix window
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label(&cmp_l);
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::Ae, &yes);
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rcx, Reg::R10, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::R10, 1, 0));
        self.asm.cmp_rr(Reg::R8, Reg::R11);
        self.asm.jcc(Cond::Ne, &no);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(&cmp_l);
        self.asm.label(&yes);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        self.asm.label(&no);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    /// `index_of(haystack, needle) -> integer`, -1 when not found.
    fn emit_index_of_helper(&mut self) -> Result<(), String> {
        self.asm.label("__rt_index_of");
        let empty = "__rt_index_of_zero";
        let outer = "__rt_index_of_outer";
        let inner = "__rt_index_of_inner";
        let next = "__rt_index_of_next";
        let found = "__rt_index_of_found";
        let notfound = "__rt_index_of_notfound";
        // Empty needle is always found at 0.
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::Rdx, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, empty);
        self.asm.xor_rr(Reg::R8, Reg::R8); // i
        self.asm.label(outer);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, notfound);
        self.asm.xor_rr(Reg::R9, Reg::R9); // j
        self.asm.label(inner);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, found);
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.add_rr(Reg::Rax, Reg::R9);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, next);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(inner);
        self.asm.label(next);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(outer);
        self.asm.label(found);
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.ret();
        self.asm.label(empty);
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label(notfound);
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.ret();
        Ok(())
    }

    fn emit_index_of(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_index_of")?;
        self.asm.label(label);
        self.asm.jmp_label("__rt_index_of");
        Ok(())
    }

    fn emit_contains(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_index_of")?;
        let no = format!("{label}_no");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.asm.call_label("__rt_index_of");
        self.asm.cmp_ri(Reg::Rax, 0);
        self.asm.jcc(Cond::L, &no);
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.jmp_label(&done);
        self.asm.label(&no);
        self.asm.xor_eax_eax();
        self.asm.label(&done);
        self.asm.ret();
        Ok(())
    }

    fn emit_streq(&mut self) -> Result<(), String> {
        self.asm.label("__rt_streq");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_streq_loop");
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_streq_no");
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_streq_yes");
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_streq_loop");
        self.asm.label("__rt_streq_no");
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label("__rt_streq_yes");
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        Ok(())
    }

    fn emit_memzero(&mut self) -> Result<(), String> {
        self.asm.label("__rt_memzero");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_memzero_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::Rdx);
        self.asm.jcc(Cond::Ae, "__rt_memzero_done");
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_memzero_loop");
        self.asm.label("__rt_memzero_done");
        self.asm.ret();
        Ok(())
    }

    fn emit_memcpy(&mut self) -> Result<(), String> {
        self.asm.label("__rt_memcpy");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_memcpy_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_memcpy_done");
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), Reg::R9);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_memcpy_loop");
        self.asm.label("__rt_memcpy_done");
        self.asm.ret();
        Ok(())
    }

    fn emit_i64_to_str(&mut self) -> Result<(), String> {
        self.asm.label("__rt_i64_to_str");
        self.asm.mov_rr(Reg::R11, Reg::Rdx);
        self.asm.add_ri(Reg::R11, 20);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ge, "__rt_i64_pos");
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.neg_r(Reg::Rcx);
        self.asm.label("__rt_i64_pos");
        self.asm.mov_ri(Reg::R10, 10);
        self.asm.label("__rt_i64_loop");
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::R10);
        self.asm.add_ri(Reg::Rdx, 48);
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rdx);
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ne, "__rt_i64_loop");
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_i64_done");
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 45);
        self.asm.label("__rt_i64_done");
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.ret();
        Ok(())
    }

    /// `__rt_f64_to_str`: RCX = IEEE-754 bits of a double, returns RAX =
    /// NUL-terminated decimal text allocated from the text arena. Formats
    /// finite values with up to six fractional digits and prints NaN and
    /// infinities explicitly.
    fn emit_f64_to_str(&mut self) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.ensure("__rt_i64_to_str")?;
        self.add_data("__rt_nan", b"NaN\0", 1)?;
        self.add_data("__rt_inf", b"inf\0", 1)?;
        self.add_data("__rt_neginf", b"-inf\0", 1)?;
        self.asm.label("__rt_f64_to_str");
        self.prologue(128);
        // Classify NaN and infinity before converting to an integer.
        self.asm.mov_rr(Reg::R10, Reg::Rcx);
        self.asm.shr_ri(Reg::R10, 52);
        self.asm.and_ri(Reg::R10, 0x7ff);
        self.asm.cmp_ri(Reg::R10, 0x7ff);
        self.asm.jcc(Cond::Ne, "__rt_f64_finite");
        self.asm.mov_rr(Reg::R10, Reg::Rcx);
        self.asm.mov_ri(Reg::R11, 0x000f_ffff_ffff_ffff);
        self.asm.and_rr(Reg::R10, Reg::R11);
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Ne, "__rt_f64_nan");
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::Ge, "__rt_f64_posinf");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_neginf"));
        self.epilogue();
        self.asm.label("__rt_f64_posinf");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_inf"));
        self.epilogue();
        self.asm.label("__rt_f64_nan");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_nan"));
        self.epilogue();
        self.asm.label("__rt_f64_finite");
        // xmm0 = the double, r10 = its bits (for the sign test).
        self.asm.movq_xmm_r(0, Reg::Rcx);
        self.asm.movq_r_xmm(Reg::R10, 0);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::Ge, "__rt_f64_sign_done");
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.mov_ri(Reg::R11, i64::MAX);
        self.asm.and_rr(Reg::R10, Reg::R11);
        self.asm.label("__rt_f64_keep_sign");
        self.asm.movq_xmm_r(0, Reg::R10);
        self.asm.label("__rt_f64_sign_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R8);
        // Integer part (truncated toward zero) and the scaled fraction.
        self.asm.cvttsd2si(Reg::R9, 0);
        self.asm.cvtsi2sd(1, Reg::R9);
        self.asm.subsd(0, 1);
        self.asm.mov_ri(Reg::R10, 1000000);
        self.asm.cvtsi2sd(2, Reg::R10);
        self.asm.mulsd(0, 2);
        self.asm.cvttsd2si(Reg::R10, 0);
        self.asm.cmp_ri(Reg::R10, 1000000);
        self.asm.jcc(Cond::L, "__rt_f64_frac_ok");
        self.asm.inc_r(Reg::R9);
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label("__rt_f64_frac_ok");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R10);
        // 64 bytes of scratch for the final text.
        self.asm.mov_ri(Reg::Rax, 64);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        // Optional minus sign.
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_no_sign");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 45);
        self.asm.inc_r(Reg::R11);
        self.asm.label("__rt_f64_no_sign");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::R11);
        // Integer digits via the shared i64 formatter, then copy them.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -112));
        self.asm.call_label("__rt_i64_to_str");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -56));
        self.asm.label("__rt_f64_copy_int");
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R10, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, "__rt_f64_copy_int_done");
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R9);
        self.asm.inc_r(Reg::R10);
        self.asm.inc_r(Reg::R11);
        self.asm.jmp_label("__rt_f64_copy_int");
        self.asm.label("__rt_f64_copy_int_done");
        // Fractional digits, only when the fraction is non-zero.
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::E, "__rt_f64_done");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 46);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R11);
        self.asm.mov_ri(Reg::R9, 100000);
        self.asm.mov_ri(Reg::R10, 10);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -72), 6);
        self.asm.label("__rt_f64_frac_loop");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -72));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_f64_frac_loop_done");
        self.asm.mov_rr(Reg::Rax, Reg::R8);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::R9);
        self.asm.mov_rr(Reg::R8, Reg::Rdx);
        self.asm.add_ri(Reg::Rax, 48);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rax);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.div_r(Reg::R10);
        self.asm.mov_rr(Reg::R9, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -72));
        self.asm.dec_r(Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rcx);
        self.asm.jmp_label("__rt_f64_frac_loop");
        self.asm.label("__rt_f64_frac_loop_done");
        // Trim trailing zeros; drop the dot when every digit was zero.
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -64));
        self.asm.label("__rt_f64_trim");
        self.asm.cmp_rr(Reg::R11, Reg::R9);
        self.asm.jcc(Cond::Be, "__rt_f64_trim_dot");
        self.asm.movzx_rm8(Reg::R10, Mem::base(Reg::R11, -1));
        self.asm.cmp_ri(Reg::R10, 48);
        self.asm.jcc(Cond::Ne, "__rt_f64_trim_done");
        self.asm.dec_r(Reg::R11);
        self.asm.jmp_label("__rt_f64_trim");
        self.asm.label("__rt_f64_trim_dot");
        self.asm.dec_r(Reg::R11);
        self.asm.label("__rt_f64_trim_done");
        self.asm.label("__rt_f64_done");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.epilogue();
        Ok(())
    }

    // ---- salida de texto ----
    fn emit_write_all(&mut self) -> Result<(), String> {
        self.asm.label("__rt_write_all");
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.label("__rt_write_all_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_all_done");
        self.asm.mov_ri(Reg::R11, 0x7fff_ffff);
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Be, "__rt_write_all_size");
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.label("__rt_write_all_size");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -32), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rr(Reg::R8, Reg::Rax);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "WriteFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_write_all_fail");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_all_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::R11);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R11);
        self.asm.jmp_label("__rt_write_all_loop");
        self.asm.label("__rt_write_all_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_write_all_done");
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    fn emit_write_stdout(&mut self) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_stdout();
        }
        if self.target == Target::UefiX64 {
            self.ensure("__rt_uefi_write")?;
            self.asm.label("__rt_write_stdout");
            self.asm.jmp_label("__rt_uefi_write");
            return Ok(());
        }
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stdout");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_ri(Reg::Rcx, -11);
        self.call_import("kernel32.dll", "GetStdHandle");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    fn emit_write_stderr(&mut self) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_stderr();
        }
        if self.target == Target::UefiX64 {
            self.ensure("__rt_write_stdout")?;
            self.asm.label("__rt_write_stderr");
            self.asm.jmp_label("__rt_write_stdout");
            return Ok(());
        }
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stderr");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_ri(Reg::Rcx, -12);
        self.call_import("kernel32.dll", "GetStdHandle");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    fn emit_print(&mut self, label: &str, newline: bool, err: bool) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        if err {
            self.ensure("__rt_write_stderr")?;
        } else {
            self.ensure("__rt_write_stdout")?;
        }
        self.asm.label(label);
        self.prologue(32);
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.call_label(if err {
            "__rt_write_stderr"
        } else {
            "__rt_write_stdout"
        });
        if newline {
            self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
            self.asm.mov_ri(Reg::Rdx, 1);
            self.asm.call_label(if err {
                "__rt_write_stderr"
            } else {
                "__rt_write_stdout"
            });
        }
        self.epilogue();
        Ok(())
    }

    /// `print_real(bits: integer)`: RCX holds the IEEE-754 bit pattern of a
    /// double. Formats it as decimal text and writes it (plus an optional
    /// newline) to stdout or stderr.
    fn emit_print_real(&mut self, label: &str, newline: bool, err: bool) -> Result<(), String> {
        self.ensure("__rt_f64_to_str")?;
        self.ensure("__rt_strlen")?;
        if err {
            self.ensure("__rt_write_stderr")?;
        } else {
            self.ensure("__rt_write_stdout")?;
        }
        let write = if err {
            "__rt_write_stderr"
        } else {
            "__rt_write_stdout"
        };
        self.asm.label(label);
        self.prologue(32);
        self.asm.call_label("__rt_f64_to_str");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.call_label(write);
        if newline {
            self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
            self.asm.mov_ri(Reg::Rdx, 1);
            self.asm.call_label(write);
        }
        self.epilogue();
        Ok(())
    }

    fn emit_print_int(&mut self, label: &str, newline: bool, err: bool) -> Result<(), String> {
        self.ensure("__rt_i64_to_str")?;
        self.ensure("__rt_strlen")?;
        if err {
            self.ensure("__rt_write_stderr")?;
        } else {
            self.ensure("__rt_write_stdout")?;
        }
        let write = if err {
            "__rt_write_stderr"
        } else {
            "__rt_write_stdout"
        };
        self.asm.label(label);
        self.prologue(96);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm.call_label("__rt_i64_to_str");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.call_label(write);
        if newline {
            self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
            self.asm.mov_ri(Reg::Rdx, 1);
            self.asm.call_label(write);
        }
        self.epilogue();
        Ok(())
    }

    fn emit_exit(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_exit(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "ExitProcess");
        self.asm.int3();
        Ok(())
    }

    fn emit_sleep(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_sleep(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "Sleep");
        self.epilogue();
        Ok(())
    }

    fn emit_system(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_system(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("msvcrt.dll", "system");
        self.epilogue();
        Ok(())
    }

    fn emit_write_text(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_text(label);
        }
        self.ensure("__rt_strlen")?;
        let fail = format!("{label}_fail");
        let close_ok = format!("{label}_close_ok");
        let close_fail = format!("{label}_close_fail");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
                                                             // CreateFileA
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x40000000); // GENERIC_WRITE
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 2); // CREATE_ALWAYS
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
                                                             // length
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &close_ok);
        // WriteFile
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "WriteFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &close_fail);
        self.asm.label(&close_ok);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label(&close_fail);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    fn emit_substr(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let loop_l = format!("{label}_loop");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // start
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // len
                                                            // allocate len + 1
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // dst
                                                             // copy
        self.asm.xor_rr(Reg::R10, Reg::R10); // i
        self.asm.label(&loop_l);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24)); // len
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ae, &done);
        // src offset = start + i
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        // byte = text[offset]
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        // dst[i] = byte
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::R10, 1, 0), Reg::R9);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&done);
        // NUL terminate at dst[len]
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.epilogue();
        Ok(())
    }

    fn emit_file_exists(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_file_exists(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "GetFileAttributesA");
        self.asm.mov_eax_eax();
        self.asm.mov_ri(Reg::Rdx, 4294967295);
        self.asm.cmp_rr(Reg::Rax, Reg::Rdx);
        self.asm.setcc_al(Cond::Ne);
        self.asm.movzx_eax_al();
        self.epilogue();
        Ok(())
    }

    /// `read_text(path) -> text`: the whole file as text, or "" when the
    /// file does not exist or cannot be read (check with `file_exists`).
    /// The content is copied into the text arena, so it lives as long as
    /// any other runtime text.
    fn emit_read_text(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_read_text(label);
        }
        self.ensure("__rt_alloc")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let ok = format!("{label}_ok");
        let empty = format!("{label}_empty");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x8000_0000); // GENERIC_READ
        self.asm.mov_ri(Reg::R8, 1); // FILE_SHARE_READ
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 3); // OPEN_EXISTING
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // handle
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "GetFileSizeEx");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &io_fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_ri(Reg::R10, 1024 * 1024);
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::A, &io_fail); // larger than 1 MiB: treat as error
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // size
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // dst
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &empty);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "ReadFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &io_fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.label(&empty);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rdx, 1, 0), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        self.asm.label(&io_fail);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.label(&fail);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        let _ = ok;
        Ok(())
    }

    /// `write_text_file(path, content) -> boolean`: true on success.
    fn emit_write_text_file(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_text_file(label);
        }
        self.ensure("__rt_strlen")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x40000000); // GENERIC_WRITE
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 2); // CREATE_ALWAYS
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // length
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "WriteFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &io_fail);
        self.asm.label(&done);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 1);
        self.asm.jmp_label(&format!("{label}_close"));
        self.asm.label(&io_fail);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.label(&format!("{label}_close"));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `append_text(path, content) -> boolean`: opens the file for appending
    /// (creating it when missing) and writes the content. true on success.
    fn emit_append_text(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_append_text(label);
        }
        self.ensure("__rt_strlen")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x40000000); // GENERIC_WRITE
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 4); // OPEN_ALWAYS
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
                                                             // Seek to the end: FILE_END = 2.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.mov_ri(Reg::R9, 2);
        self.call_import("kernel32.dll", "SetFilePointerEx");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // length
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "WriteFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, &io_fail);
        self.asm.label(&done);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 1);
        self.asm.jmp_label(&format!("{label}_close"));
        self.asm.label(&io_fail);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.label(&format!("{label}_close"));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `slice(s, start, end) -> text`, end exclusive, clamped to the text
    /// length. Unlike `substr` (start, length), this takes the final index.
    /// `parse_int(text) -> integer`: decimal digits with an optional leading
    /// `-`. Any other input (empty text, spaces, a trailing non-digit) yields 0.
    /// Overflow wraps in two's complement, like the arithmetic operators.
    fn emit_parse_int(&mut self, label: &str) -> Result<(), String> {
        let digits = format!("{label}_digits");
        let loop_l = format!("{label}_loop");
        let done = format!("{label}_done");
        let finish = format!("{label}_finish");
        let bad = format!("{label}_bad");
        self.asm.label(label);
        self.asm.xor_eax_eax(); // accumulated value
        self.asm.xor_rr(Reg::R8, Reg::R8); // index
        self.asm.mov_ri(Reg::R9, 1); // sign
        self.asm.movzx_rm8(Reg::R10, Mem::base(Reg::Rcx, 0));
        self.asm.cmp_ri(Reg::R10, 45); // '-'
        self.asm.jcc(Cond::Ne, &digits);
        self.asm.mov_ri(Reg::R9, -1);
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.label(&digits);
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &done);
        self.asm.cmp_ri(Reg::R10, 48); // '0'
        self.asm.jcc(Cond::B, &bad);
        self.asm.cmp_ri(Reg::R10, 57); // '9'
        self.asm.jcc(Cond::A, &bad);
        self.asm.sub_ri(Reg::R10, 48);
        self.asm.imul_ri(Reg::Rax, 10);
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&done);
        self.asm.cmp_ri(Reg::R9, 0);
        self.asm.jcc(Cond::G, &finish);
        self.asm.neg_r(Reg::Rax);
        self.asm.label(&finish);
        self.asm.ret();
        self.asm.label(&bad);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    /// `str_cmp(a, b) -> integer`: byte-wise ordering of the UTF-8 texts,
    /// negative when a < b, 0 when equal and positive when a > b.
    fn emit_str_cmp(&mut self, label: &str) -> Result<(), String> {
        let loop_l = format!("{label}_loop");
        let diff = format!("{label}_diff");
        let equal = format!("{label}_equal");
        self.asm.label(label);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R9, Mem::index(Reg::Rcx, Reg::R8, 1, 0));
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rdx, Reg::R8, 1, 0));
        self.asm.cmp_rr(Reg::R9, Reg::R10);
        self.asm.jcc(Cond::Ne, &diff);
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &equal);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&diff);
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.ret();
        self.asm.label(&equal);
        self.asm.xor_eax_eax();
        self.asm.ret();
        Ok(())
    }

    /// `len_bytes(array) -> integer`: the capacity of a `bytes[N]` value.
    /// N is fixed by its type, so the value arrives in RDX (the capacity
    /// register used for array builtins).
    fn emit_len_bytes(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.asm.mov_rr(Reg::Rax, Reg::Rdx);
        self.asm.ret();
        Ok(())
    }

    /// `split_into(text, separator, out) -> integer`: writes one 8-byte
    /// piece per split part into `out`: start:u32 (LE) then len:u32 (LE),
    /// both byte offsets into `text`. Returns the number of pieces written;
    /// stops when `out` is full. Consecutive separators produce empty
    /// pieces, the text after the last separator is always a piece, and an
    /// empty separator yields the whole text as a single piece.
    fn emit_split_into(&mut self, label: &str) -> Result<(), String> {
        let sep_len_l = format!("{label}_sep_len");
        let sep_len_done = format!("{label}_sep_len_done");
        let empty_sep = format!("{label}_empty_sep");
        let empty_len = format!("{label}_empty_len");
        let empty_len_done = format!("{label}_empty_len_done");
        let find = format!("{label}_find");
        let last = format!("{label}_last");
        let inner = format!("{label}_inner");
        let match_l = format!("{label}_match");
        let nomatch = format!("{label}_nomatch");
        let store = format!("{label}_store");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // separator
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // out
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R9); // capacity
                                                            // Length of the separator.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&sep_len_l);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &sep_len_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&sep_len_l);
        self.asm.label(&sep_len_done);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &empty_sep);
        // i = 0, start = 0, count = 0
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 0);
        self.asm.label(&find);
        // Stop when the next piece does not fit (count * 8 + 8 > capacity).
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.shl_ri(Reg::Rax, 3);
        self.asm.add_ri(Reg::Rax, 8);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::A, &done);
        // The NUL at the end of the text closes the last piece.
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rdx, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &last);
        // Does the separator start at i?
        self.asm.xor_rr(Reg::R11, Reg::R11);
        self.asm.label(&inner);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.asm.add_rr(Reg::Rdx, Reg::R11);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rdx, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &nomatch);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm
            .movzx_rm8(Reg::Rax, Mem::index(Reg::Rcx, Reg::R11, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::Rax);
        self.asm.jcc(Cond::Ne, &nomatch);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.cmp_rr(Reg::R11, Reg::Rax);
        self.asm.jcc(Cond::B, &inner);
        self.asm.jmp_label(&match_l);
        self.asm.label(&nomatch);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.jmp_label(&find);
        self.asm.label(&match_l);
        // Write the piece, then skip the separator.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.shl_ri(Reg::R11, 32);
        self.asm.or_rr(Reg::R11, Reg::Rax);
        self.asm.jmp_label(&store);
        self.asm.label(&last);
        // Last piece: from start to the NUL.
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.shl_ri(Reg::R11, 32);
        self.asm.or_rr(Reg::R11, Reg::Rax);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.shl_ri(Reg::R10, 3);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 2), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 4), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 6), Reg::R11);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.jmp_label(&done);
        self.asm.label(&store);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.shl_ri(Reg::R10, 3);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 2), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 4), Reg::R11);
        self.asm.shr_ri(Reg::R11, 16);
        self.asm
            .mov_mem16_reg(Mem::index(Reg::R8, Reg::R10, 1, 6), Reg::R11);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.jmp_label(&find);
        self.asm.label(&empty_sep);
        // No separator: the whole text is one piece. R8 holds `out`.
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 0);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_ri(Reg::R9, 8);
        self.asm.jcc(Cond::B, &done);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rax, Reg::Rax);
        self.asm.label(&empty_len);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &empty_len_done);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label(&empty_len);
        self.asm.label(&empty_len_done);
        self.asm.mov_mem32_imm(Mem::base(Reg::R8, 0), 0);
        self.asm.mov_mem16_reg(Mem::base(Reg::R8, 4), Reg::Rax);
        self.asm.shr_ri(Reg::Rax, 16);
        self.asm.mov_mem16_reg(Mem::base(Reg::R8, 6), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 1);
        self.asm.jmp_label(&done);
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.epilogue();
        Ok(())
    }

    /// `to_hex` / `to_bin`: the 64-bit two's complement pattern in base 16
    /// or 2, no prefix and no leading zeros (0 prints as "0").
    fn emit_to_base(&mut self, label: &str, mask: i64, shift: i64) -> Result<(), String> {
        self.ensure("__rt_to_base")?;
        self.asm.label(label);
        self.asm.mov_ri(Reg::R8, mask);
        self.asm.mov_ri(Reg::R9, shift);
        self.asm.jmp_label("__rt_to_base");
        Ok(())
    }

    /// Shared digits loop for `to_hex`/`to_bin`.
    /// Input: RCX = value, R8 = digit mask, R9 = shift amount.
    fn emit_to_base_helper(&mut self) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let loop_l = "__rt_to_base_loop";
        let digit = "__rt_to_base_digit";
        let store = "__rt_to_base_store";
        let zero = "__rt_to_base_zero";
        let done = "__rt_to_base_done";
        self.asm.label("__rt_to_base");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // value
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::R8); // mask
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R9); // shift
                                                            // 64 digits plus the NUL is the worst case (binary).
        self.asm.mov_ri(Reg::Rax, 65);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // buffer
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.add_ri(Reg::R11, 64);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, &zero);
        self.asm.label(&loop_l);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.and_rr(Reg::Rax, Reg::R8);
        self.asm.cmp_ri(Reg::Rax, 10);
        self.asm.jcc(Cond::B, &digit);
        self.asm.add_ri(Reg::Rax, 87); // 'a' - 10
        self.asm.jmp_label(&store);
        self.asm.label(&digit);
        self.asm.add_ri(Reg::Rax, 48); // '0'
        self.asm.label(&store);
        self.asm.dec_r(Reg::R11);
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rax);
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.shr_cl(Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdx);
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Ne, &loop_l);
        self.asm.jmp_label(&done);
        self.asm.label(&zero);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 48);
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 1), 0);
        self.asm.label(&done);
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.epilogue();
        Ok(())
    }

    fn emit_slice(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let loop_l = format!("{label}_loop");
        let done = format!("{label}_done");
        let copy = format!("{label}_copy");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // text
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // start
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // end
                                                            // length of text in R9
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&loop_l);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&loop_l);
        self.asm.label(&done);
        // clamp start to [0, len] and end to [start, len]
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Ge, &format!("{label}_start_ok"));
        self.asm.xor_rr(Reg::R11, Reg::R11);
        self.asm.label(&format!("{label}_start_ok"));
        self.asm.cmp_rr(Reg::R11, Reg::R9);
        self.asm.jcc(Cond::Be, &format!("{label}_start_clamped"));
        self.asm.mov_rr(Reg::R11, Reg::R9);
        self.asm.label(&format!("{label}_start_clamped"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R11); // start
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ge, &format!("{label}_end_ge_start"));
        self.asm.mov_rr(Reg::R10, Reg::R11);
        self.asm.label(&format!("{label}_end_ge_start"));
        self.asm.cmp_rr(Reg::R10, Reg::R9);
        self.asm.jcc(Cond::Be, &format!("{label}_end_clamped"));
        self.asm.mov_rr(Reg::R10, Reg::R9);
        self.asm.label(&format!("{label}_end_clamped"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R10); // end
                                                             // allocate end - start + 1
        self.asm.sub_rr(Reg::R10, Reg::R11);
        self.asm.mov_rr(Reg::Rax, Reg::R10);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax); // dst
        self.asm.xor_rr(Reg::R10, Reg::R10); // i
        self.asm.label(&copy);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.sub_rr(Reg::R11, Reg::R9);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ae, &format!("{label}_copy_done"));
        self.asm.add_rr(Reg::R9, Reg::R10); // src offset
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm
            .movzx_rm8(Reg::R8, Mem::index(Reg::Rcx, Reg::R9, 1, 0));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -48));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::R10, 1, 0), Reg::R8);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(&copy);
        self.asm.label(&format!("{label}_copy_done"));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -48));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::R10, 1, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.epilogue();
        Ok(())
    }

    fn emit_trap(&mut self) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_write_stderr")?;
        self.asm.label("__rt_trap");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rcx);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.call_label("__rt_write_stderr");
        if self.target == Target::UefiX64 {
            self.asm.label("__rt_trap_hang");
            self.asm.jmp_label("__rt_trap_hang");
            return Ok(());
        }
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        if self.target == Target::LinuxX64 {
            self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
            self.syscall(60);
        } else {
            self.call_import("kernel32.dll", "ExitProcess");
        }
        self.asm.int3();
        Ok(())
    }

    fn emit_args_init(&mut self) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_args_init();
        }
        self.add_bss("__rt_arg_store", 4096, 8)?;
        self.add_bss("__rt_argv", 512, 8)?;
        self.add_bss("__rt_argc", 8, 8)?;
        self.add_bss("__rt_args_ready", 1, 1)?;
        self.asm.label("__rt_args_init");
        self.prologue(64);
        self.call_import("kernel32.dll", "GetCommandLineA");
        self.asm.mov_rr(Reg::R10, Reg::Rax);
        self.asm.lea(Reg::R11, Mem::rip("__rt_arg_store"));
        self.asm.lea(Reg::R9, Mem::rip("__rt_argv"));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.label("__rt_args_skip");
        self.asm.movzx_rm8(Reg::Rax, Mem::base(Reg::R10, 0));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_args_finish");
        self.asm.cmp_ri(Reg::Rax, 32);
        self.asm.jcc(Cond::E, "__rt_args_skip_one");
        self.asm.cmp_ri(Reg::Rax, 9);
        self.asm.jcc(Cond::E, "__rt_args_skip_one");
        self.asm.cmp_ri(Reg::R8, 64);
        self.asm.jcc(Cond::Ae, "__rt_args_finish");
        self.asm
            .mov_mr(Mem::index(Reg::R9, Reg::R8, 8, 0), Reg::R11);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.label("__rt_args_token");
        self.asm.movzx_rm8(Reg::Rax, Mem::base(Reg::R10, 0));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_args_token_end");
        self.asm.cmp_ri(Reg::Rax, 34);
        self.asm.jcc(Cond::Ne, "__rt_args_not_quote");
        self.asm.xor_ri(Reg::Rdx, 1);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_args_token");
        self.asm.label("__rt_args_not_quote");
        self.asm.test_rr(Reg::Rdx, Reg::Rdx);
        self.asm.jcc(Cond::Ne, "__rt_args_store");
        self.asm.cmp_ri(Reg::Rax, 32);
        self.asm.jcc(Cond::E, "__rt_args_token_end");
        self.asm.cmp_ri(Reg::Rax, 9);
        self.asm.jcc(Cond::E, "__rt_args_token_end");
        self.asm.label("__rt_args_store");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_arg_store"));
        self.asm.add_ri(Reg::Rcx, 4096);
        self.asm.cmp_rr(Reg::R11, Reg::Rcx);
        self.asm.jcc(Cond::Ae, "__rt_args_finish");
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::Rax);
        self.asm.inc_r(Reg::R11);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_args_token");
        self.asm.label("__rt_args_token_end");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_arg_store"));
        self.asm.add_ri(Reg::Rcx, 4096);
        self.asm.cmp_rr(Reg::R11, Reg::Rcx);
        self.asm.jcc(Cond::Ae, "__rt_args_finish");
        self.asm.mov_mem8_imm(Mem::base(Reg::R11, 0), 0);
        self.asm.inc_r(Reg::R11);
        self.asm.inc_r(Reg::R8);
        self.asm.jmp_label("__rt_args_skip");
        self.asm.label("__rt_args_skip_one");
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label("__rt_args_skip");
        self.asm.label("__rt_args_finish");
        self.asm.mov_mr(Mem::rip("__rt_argc"), Reg::R8);
        self.asm.mov_mem8_imm(Mem::rip("__rt_args_ready"), 1);
        self.epilogue();
        Ok(())
    }

    fn emit_argc(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_args_init")?;
        self.asm.label(label);
        self.prologue(32);
        self.asm.movzx_rm8(Reg::R11, Mem::rip("__rt_args_ready"));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_argc_ready");
        self.asm.call_label("__rt_args_init");
        self.asm.label("__rt_argc_ready");
        self.asm.mov_rm(Reg::Rax, Mem::rip("__rt_argc"));
        self.epilogue();
        Ok(())
    }

    fn emit_arg(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_arg(label);
        }
        self.ensure("__rt_args_init")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.movzx_rm8(Reg::R11, Mem::rip("__rt_args_ready"));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_arg_ready");
        self.asm.call_label("__rt_args_init");
        self.asm.label("__rt_arg_ready");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_arg_empty");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_argc"));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_arg_empty");
        self.asm.lea(Reg::R10, Mem::rip("__rt_argv"));
        self.asm
            .mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::Rax, 8, 0));
        self.epilogue();
        self.asm.label("__rt_arg_empty");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    fn emit_read_entire_file(&mut self) -> Result<(), String> {
        self.asm.label("__rt_read_entire_file");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x8000_0000);
        self.asm.mov_ri(Reg::R8, 1);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 3);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, "__rt_read_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -40));
        self.call_import("kernel32.dll", "GetFileSizeEx");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_read_file_io_close");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_read_file_io_close");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::A, "__rt_read_file_large_close");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_read_file_empty_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -40));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "ReadFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_read_file_io_close");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        self.asm.label("__rt_read_file_empty_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label("__rt_read_file_large_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        self.asm.label("__rt_read_file_io_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_ri(Reg::Rax, -3);
        self.epilogue();
        self.asm.label("__rt_read_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    fn emit_write_entire_file(&mut self) -> Result<(), String> {
        self.asm.label("__rt_write_entire_file");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rdx, 0x4000_0000);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 2);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0x80);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("kernel32.dll", "CreateFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, "__rt_write_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "WriteFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_write_file_io_close");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_write_file_io_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label("__rt_write_file_io_close");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.call_import("kernel32.dll", "CloseHandle");
        self.asm.mov_ri(Reg::Rax, -3);
        self.epilogue();
        self.asm.label("__rt_write_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        Ok(())
    }

    fn emit_read_file(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_read_file(label);
        }
        self.ensure("__rt_read_entire_file")?;
        self.asm.label(label);
        self.asm.jmp_label("__rt_read_entire_file");
        Ok(())
    }

    fn emit_write_file(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_write_file(label);
        }
        self.ensure("__rt_write_entire_file")?;
        self.asm.label(label);
        self.asm.test_rr(Reg::R8, Reg::R8);
        self.asm.jcc(Cond::L, "__rt_write_file_bad_len");
        self.asm.cmp_rr(Reg::R8, Reg::R9);
        self.asm.jcc(Cond::A, "__rt_write_file_bad_len");
        self.asm.jmp_label("__rt_write_entire_file");
        self.asm.label("__rt_write_file_bad_len");
        self.asm.mov_ri(Reg::Rax, -4);
        self.asm.ret();
        Ok(())
    }

    fn emit_console_builtin(&mut self, label: &str, password: bool) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            self.ensure("__rt_console_read")?;
            self.asm.label(label);
            if password {
                self.asm.mov_ri(Reg::R8, 1);
            } else {
                self.asm.xor_rr(Reg::R8, Reg::R8);
            }
            self.asm.jmp_label("__rt_console_read");
            return Ok(());
        }
        if self.target == Target::UefiX64 {
            self.ensure("__rt_uefi_console_read")?;
            self.asm.label(label);
            if password {
                self.asm.xor_rr(Reg::R8, Reg::R8);
            } else {
                self.asm.mov_ri(Reg::R8, 1);
            }
            self.asm.jmp_label("__rt_uefi_console_read");
            return Ok(());
        }
        self.ensure("__rt_console_read")?;
        self.asm.label(label);
        if password {
            self.asm.mov_ri(Reg::R8, 1);
        } else {
            self.asm.xor_rr(Reg::R8, Reg::R8);
        }
        self.asm.jmp_label("__rt_console_read");
        Ok(())
    }

    fn emit_console_read(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_stdout")?;
        self.asm.label("__rt_console_read");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_ri(Reg::R11, 1);
        self.asm.jcc(Cond::Le, "__rt_console_empty");
        self.asm.mov_ri(Reg::Rcx, -10);
        self.call_import("kernel32.dll", "GetStdHandle");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, "__rt_console_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.call_import("kernel32.dll", "GetConsoleMode");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.and_ri(Reg::R11, -5);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rr(Reg::Rdx, Reg::R11);
        self.call_import("kernel32.dll", "SetConsoleMode");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_console_do_read");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 1);
        self.asm.label("__rt_console_do_read");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.dec_r(Reg::R8);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("kernel32.dll", "ReadFile");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_console_read_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_no_restore_ok");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.call_import("kernel32.dll", "SetConsoleMode");
        self.asm.label("__rt_console_no_restore_ok");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_strip");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.call_label("__rt_write_stdout");
        self.asm.label("__rt_console_strip");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.label("__rt_console_strip_loop");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_terminate");
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, -1));
        self.asm.cmp_ri(Reg::R11, 13);
        self.asm.jcc(Cond::E, "__rt_console_strip_dec");
        self.asm.cmp_ri(Reg::R11, 10);
        self.asm.jcc(Cond::E, "__rt_console_strip_dec");
        self.asm.jmp_label("__rt_console_terminate");
        self.asm.label("__rt_console_strip_dec");
        self.asm.dec_r(Reg::Rax);
        self.asm.jmp_label("__rt_console_strip_loop");
        self.asm.label("__rt_console_terminate");
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        self.epilogue();
        self.asm.label("__rt_console_read_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -56));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -48));
        self.call_import("kernel32.dll", "SetConsoleMode");
        self.asm.label("__rt_console_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_console_empty");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    fn emit_vault_wrapper(&mut self, label: &str, create: bool) -> Result<(), String> {
        let target = if create {
            "__rt_vault_create"
        } else {
            "__rt_vault_login"
        };
        self.ensure(target)?;
        self.asm.label(label);
        self.asm.jmp_label(target);
        Ok(())
    }

    fn emit_memeq(&mut self) -> Result<(), String> {
        self.asm.label("__rt_memeq");
        self.asm.xor_eax_eax();
        self.asm.label("__rt_memeq_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_memeq_yes");
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_memeq_no");
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_memeq_loop");
        self.asm.label("__rt_memeq_no");
        self.asm.xor_eax_eax();
        self.asm.ret();
        self.asm.label("__rt_memeq_yes");
        self.asm.mov_ri(Reg::Rax, 1);
        self.asm.ret();
        Ok(())
    }

    fn emit_ct_eq(&mut self) -> Result<(), String> {
        self.asm.label("__rt_ct_eq");
        self.asm.xor_eax_eax();
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label("__rt_ct_eq_loop");
        self.asm.cmp_rr(Reg::Rax, Reg::R8);
        self.asm.jcc(Cond::Ae, "__rt_ct_eq_done");
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::Rcx, Reg::Rax, 1, 0));
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rdx, Reg::Rax, 1, 0));
        self.asm.xor_rr(Reg::R10, Reg::R11);
        self.asm.or_rr(Reg::R9, Reg::R10);
        self.asm.inc_r(Reg::Rax);
        self.asm.jmp_label("__rt_ct_eq_loop");
        self.asm.label("__rt_ct_eq_done");
        self.asm.xor_eax_eax();
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.asm.ret();
        Ok(())
    }

    fn emit_vault_common(&mut self) -> Result<(), String> {
        self.add_utf16("__rt_alg_sha256", "SHA256")?;
        self.asm.label("__rt_derive_key");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R8);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R9);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -8), 0);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.lea(Reg::Rdx, Mem::rip("__rt_alg_sha256"));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.mov_ri(Reg::R9, 8);
        self.call_import("bcrypt.dll", "BCryptOpenAlgorithmProvider");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_derive_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 16);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 100000);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 48), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 56), 32);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 64), 0);
        self.call_import("bcrypt.dll", "BCryptDeriveKeyPBKDF2");
        self.asm.mov_eax_eax();
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.call_import("bcrypt.dll", "BCryptCloseAlgorithmProvider");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_derive_fail");
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label("__rt_derive_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    fn emit_gcm(&mut self) -> Result<(), String> {
        self.ensure("__rt_memzero")?;
        self.add_utf16("__rt_alg_aes", "AES")?;
        self.add_utf16("__rt_prop_chaining", "ChainingMode")?;
        self.add_utf16("__rt_chain_gcm", "ChainingModeGCM")?;
        self.asm.label("__rt_gcm");
        self.prologue(320);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R9);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 48));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 56));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 64));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 72));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, 80));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -80), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -88), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -216), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -224), 0);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -208));
        self.asm.mov_ri(Reg::Rdx, 88);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.lea(Reg::Rdx, Mem::rip("__rt_alg_aes"));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.call_import("bcrypt.dll", "BCryptOpenAlgorithmProvider");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.lea(Reg::Rdx, Mem::rip("__rt_prop_chaining"));
        self.asm.lea(Reg::R8, Mem::rip("__rt_chain_gcm"));
        self.asm.mov_ri(Reg::R9, 32);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.call_import("bcrypt.dll", "BCryptSetProperty");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -88));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 32);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 0);
        self.call_import("bcrypt.dll", "BCryptGenerateSymmetricKey");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -208), 88);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -204), 1);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -200), Reg::Rax);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -192), 12);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -184), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -176), 44);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -160), 16);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -152), 0);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -144), 0);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -140), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -136), 0);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -128), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -88));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -208));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 32), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 40), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -64));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 48), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 56), Reg::Rax);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -216));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 64), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 72), 0);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -72));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_gcm_decrypt");
        self.call_import("bcrypt.dll", "BCryptEncrypt");
        self.asm.jmp_label("__rt_gcm_after");
        self.asm.label("__rt_gcm_decrypt");
        self.call_import("bcrypt.dll", "BCryptDecrypt");
        self.asm.label("__rt_gcm_after");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_gcm_fail");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -216));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_gcm_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -224), 0);
        self.asm.jmp_label("__rt_gcm_cleanup");
        self.asm.label("__rt_gcm_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -224), -1);
        self.asm.label("__rt_gcm_cleanup");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -88));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_gcm_no_key");
        self.call_import("bcrypt.dll", "BCryptDestroyKey");
        self.asm.label("__rt_gcm_no_key");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.test_rr(Reg::Rcx, Reg::Rcx);
        self.asm.jcc(Cond::E, "__rt_gcm_done");
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.call_import("bcrypt.dll", "BCryptCloseAlgorithmProvider");
        self.asm.label("__rt_gcm_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -224));
        self.epilogue();
        Ok(())
    }
    fn emit_vault_create_impl(&mut self) -> Result<(), String> {
        self.ensure("__rt_memzero")?;
        self.ensure("__rt_memcpy")?;
        self.ensure("__rt_derive_key")?;
        self.ensure("__rt_gcm")?;
        self.ensure("__rt_write_entire_file")?;
        self.asm.label("__rt_vault_create");
        self.prologue(512);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_vault_create_bad_len");
        self.asm.cmp_ri(Reg::Rax, 64);
        self.asm.jcc(Cond::A, "__rt_vault_create_bad_len");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        // Entrada del KDF: contrasena exacta + terminador 0x01. CNG recorta
        // ceros finales de la contrasena, asi que este terminador evita que
        // "abc" y "abc\0" produzcan la misma clave.
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rdx, Reg::Rcx, 1, 0), 1);
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -292));
        self.asm.mov_ri(Reg::R8, 28);
        self.asm.mov_ri(Reg::R9, 2);
        self.call_import("bcrypt.dll", "BCryptGenRandom");
        self.asm.mov_eax_eax();
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_create_rng_fail");
        self.asm.mov_ri(Reg::R11, 0x544C55415647534C);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -160), Reg::R11);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -152), 1);
        self.asm.mov_mem32_imm(Mem::base(Reg::Rbp, -148), 0);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -144));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -280));
        self.asm.mov_ri(Reg::R8, 16);
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -128));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -292));
        self.asm.mov_ri(Reg::R8, 12);
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.add_ri(Reg::Rdx, 1);
        self.asm.lea(Reg::R8, Mem::base(Reg::Rbp, -280));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -264));
        self.asm.call_label("__rt_derive_key");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_create_derive_fail");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::R8, 64);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -292));
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -52));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -160));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 40), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 44);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -116));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 56), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 64), 1);
        self.asm.call_label("__rt_gcm");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_create_gcm_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -160));
        self.asm.mov_ri(Reg::R8, 124);
        self.asm.call_label("__rt_write_entire_file");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.jmp_label("__rt_vault_create_wipe");
        self.asm.label("__rt_vault_create_bad_len");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -5);
        self.asm.jmp_label("__rt_vault_create_done");
        self.asm.label("__rt_vault_create_rng_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -6);
        self.asm.jmp_label("__rt_vault_create_done");
        self.asm.label("__rt_vault_create_derive_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -7);
        self.asm.jmp_label("__rt_vault_create_wipe");
        self.asm.label("__rt_vault_create_gcm_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -8);
        self.asm.label("__rt_vault_create_wipe");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.mov_ri(Reg::Rdx, 32);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -116));
        self.asm.mov_ri(Reg::Rdx, 80);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_ri(Reg::Rdx, 65);
        self.asm.call_label("__rt_memzero");
        self.asm.label("__rt_vault_create_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.epilogue();
        Ok(())
    }

    fn emit_vault_login_impl(&mut self) -> Result<(), String> {
        self.ensure("__rt_memzero")?;
        self.ensure("__rt_memcpy")?;
        self.ensure("__rt_memeq")?;
        self.ensure("__rt_ct_eq")?;
        self.ensure("__rt_derive_key")?;
        self.ensure("__rt_gcm")?;
        self.ensure("__rt_read_entire_file")?;
        self.asm.label("__rt_vault_login");
        self.prologue(512);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_vault_login_bad_len");
        self.asm.cmp_ri(Reg::Rax, 64);
        self.asm.jcc(Cond::A, "__rt_vault_login_bad_len");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -160));
        self.asm.mov_ri(Reg::R8, 128);
        self.asm.call_label("__rt_read_entire_file");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -168), Reg::Rax);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_vault_login_done_no_secret");
        self.asm.cmp_ri(Reg::Rax, 124);
        self.asm.jcc(Cond::Ne, "__rt_vault_login_bad_size");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -160));
        self.asm.mov_ri(Reg::R10, 0x544C55415647534C);
        self.asm.cmp_rr(Reg::R11, Reg::R10);
        self.asm.jcc(Cond::Ne, "__rt_vault_login_bad_format");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -152));
        self.asm.cmp_ri(Reg::R11, 1);
        self.asm.jcc(Cond::Ne, "__rt_vault_login_bad_format");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        // Misma entrada de KDF que en create: bytes exactos + 0x01.
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_memcpy");
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rdx, Reg::Rcx, 1, 0), 1);
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.add_ri(Reg::Rdx, 1);
        self.asm.lea(Reg::R8, Mem::base(Reg::Rbp, -144));
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -264));
        self.asm.call_label("__rt_derive_key");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_login_derive_fail");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -116));
        self.asm.mov_ri(Reg::R8, 64);
        self.asm.lea(Reg::R9, Mem::base(Reg::Rbp, -128));
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -52));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 32), Reg::Rax);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -160));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 40), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 48), 44);
        self.asm.lea(Reg::Rax, Mem::base(Reg::Rbp, -116));
        self.asm.mov_mr(Mem::base(Reg::Rsp, 56), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rsp, 64), 0);
        self.asm.call_label("__rt_gcm");
        self.asm.test_eax();
        self.asm.jcc(Cond::L, "__rt_vault_login_auth_fail");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -116));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::R8, 64);
        self.asm.call_label("__rt_ct_eq");
        self.asm.test_eax();
        self.asm.jcc(Cond::E, "__rt_vault_login_auth_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), 0);
        self.asm.jmp_label("__rt_vault_login_wipe");
        self.asm.label("__rt_vault_login_bad_len");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -5);
        self.asm.jmp_label("__rt_vault_login_done_no_secret");
        self.asm.label("__rt_vault_login_bad_size");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -6);
        self.asm.jmp_label("__rt_vault_login_done_no_secret");
        self.asm.label("__rt_vault_login_bad_format");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -7);
        self.asm.jmp_label("__rt_vault_login_done_no_secret");
        self.asm.label("__rt_vault_login_derive_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), -8);
        self.asm.jmp_label("__rt_vault_login_wipe");
        self.asm.label("__rt_vault_login_auth_fail");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -168), 1);
        self.asm.label("__rt_vault_login_wipe");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -232));
        self.asm.mov_ri(Reg::Rdx, 64);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -264));
        self.asm.mov_ri(Reg::Rdx, 32);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -116));
        self.asm.mov_ri(Reg::Rdx, 80);
        self.asm.call_label("__rt_memzero");
        self.asm.lea(Reg::Rcx, Mem::base(Reg::Rbp, -376));
        self.asm.mov_ri(Reg::Rdx, 65);
        self.asm.call_label("__rt_memzero");
        self.asm.label("__rt_vault_login_done_no_secret");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -168));
        self.epilogue();
        Ok(())
    }
    fn emit_uefi_putc(&mut self) -> Result<(), String> {
        self.asm.label("__rt_uefi_putc");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_rm(Reg::Rax, Mem::rip("__rt_system_table"));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_uefi_putc_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rax, 64));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_uefi_putc_done");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem16_reg(Mem::base(Reg::Rbp, -32), Reg::R11);
        self.asm.xor_rr(Reg::R11, Reg::R11);
        self.asm.mov_mem16_reg(Mem::base(Reg::Rbp, -30), Reg::R11);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rax, 8));
        self.asm.call_reg(Reg::Rax);
        self.asm.label("__rt_uefi_putc_done");
        self.epilogue();
        Ok(())
    }

    fn emit_uefi_write(&mut self) -> Result<(), String> {
        self.ensure("__rt_uefi_putc")?;
        self.asm.label("__rt_uefi_write");
        self.asm.push_r(Reg::Rbp);
        self.asm.mov_rr(Reg::Rbp, Reg::Rsp);
        self.asm.push_r(Reg::R12);
        self.asm.push_r(Reg::R13);
        self.asm.push_r(Reg::R14);
        self.asm.sub_rsp(40);
        self.asm.mov_rr(Reg::R12, Reg::Rcx);
        self.asm.mov_rr(Reg::R13, Reg::Rdx);
        self.asm.label("__rt_uefi_write_loop");
        self.asm.test_rr(Reg::R13, Reg::R13);
        self.asm.jcc(Cond::E, "__rt_uefi_write_done");
        self.asm.movzx_rm8(Reg::R10, Mem::base(Reg::R12, 0));
        self.asm.cmp_ri(Reg::R10, 0x80);
        self.asm.jcc(Cond::B, "__rt_uefi_write_ascii");
        self.asm.cmp_ri(Reg::R10, 0xC2);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.cmp_ri(Reg::R10, 0xDF);
        self.asm.jcc(Cond::Be, "__rt_uefi_write_two");
        self.asm.cmp_ri(Reg::R10, 0xEF);
        self.asm.jcc(Cond::Be, "__rt_uefi_write_three");
        self.asm.cmp_ri(Reg::R10, 0xF4);
        self.asm.jcc(Cond::Be, "__rt_uefi_write_four");
        self.asm.jmp_label("__rt_uefi_write_invalid");

        self.asm.label("__rt_uefi_write_ascii");
        self.asm.inc_r(Reg::R12);
        self.asm.dec_r(Reg::R13);
        self.asm.cmp_ri(Reg::R10, 10);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_put");
        self.asm.mov_ri(Reg::Rcx, 13);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.mov_ri(Reg::Rcx, 10);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_write_loop");
        self.asm.label("__rt_uefi_write_put");
        self.asm.mov_rr(Reg::Rcx, Reg::R10);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_write_loop");

        self.asm.label("__rt_uefi_write_two");
        self.asm.cmp_ri(Reg::R13, 2);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R12, 1));
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.and_ri(Reg::Rax, 0xC0);
        self.asm.cmp_ri(Reg::Rax, 0x80);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_invalid");
        self.asm.and_ri(Reg::R10, 0x1F);
        self.asm.shl_ri(Reg::R10, 6);
        self.asm.and_ri(Reg::R11, 0x3F);
        self.asm.or_rr(Reg::R10, Reg::R11);
        self.asm.cmp_ri(Reg::R10, 0x80);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.add_ri(Reg::R12, 2);
        self.asm.sub_ri(Reg::R13, 2);
        self.asm.mov_rr(Reg::Rcx, Reg::R10);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_write_loop");

        self.asm.label("__rt_uefi_write_three");
        self.asm.cmp_ri(Reg::R13, 3);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R12, 1));
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.and_ri(Reg::Rax, 0xC0);
        self.asm.cmp_ri(Reg::Rax, 0x80);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_invalid");
        self.asm.and_ri(Reg::R10, 0x0F);
        self.asm.shl_ri(Reg::R10, 12);
        self.asm.and_ri(Reg::R11, 0x3F);
        self.asm.shl_ri(Reg::R11, 6);
        self.asm.or_rr(Reg::R10, Reg::R11);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R12, 2));
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.and_ri(Reg::Rax, 0xC0);
        self.asm.cmp_ri(Reg::Rax, 0x80);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_invalid");
        self.asm.and_ri(Reg::R11, 0x3F);
        self.asm.or_rr(Reg::R10, Reg::R11);
        self.asm.cmp_ri(Reg::R10, 0x800);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.cmp_ri(Reg::R10, 0xD800);
        self.asm.jcc(Cond::B, "__rt_uefi_write_three_ok");
        self.asm.cmp_ri(Reg::R10, 0xDFFF);
        self.asm.jcc(Cond::Be, "__rt_uefi_write_invalid");
        self.asm.label("__rt_uefi_write_three_ok");
        self.asm.add_ri(Reg::R12, 3);
        self.asm.sub_ri(Reg::R13, 3);
        self.asm.mov_rr(Reg::Rcx, Reg::R10);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_write_loop");

        self.asm.label("__rt_uefi_write_four");
        self.asm.cmp_ri(Reg::R13, 4);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R12, 1));
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.and_ri(Reg::Rax, 0xC0);
        self.asm.cmp_ri(Reg::Rax, 0x80);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_invalid");
        self.asm.and_ri(Reg::R10, 0x07);
        self.asm.shl_ri(Reg::R10, 18);
        self.asm.and_ri(Reg::R11, 0x3F);
        self.asm.shl_ri(Reg::R11, 12);
        self.asm.or_rr(Reg::R10, Reg::R11);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R12, 2));
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.and_ri(Reg::Rax, 0xC0);
        self.asm.cmp_ri(Reg::Rax, 0x80);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_invalid");
        self.asm.and_ri(Reg::R11, 0x3F);
        self.asm.shl_ri(Reg::R11, 6);
        self.asm.or_rr(Reg::R10, Reg::R11);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R12, 3));
        self.asm.mov_rr(Reg::Rax, Reg::R11);
        self.asm.and_ri(Reg::Rax, 0xC0);
        self.asm.cmp_ri(Reg::Rax, 0x80);
        self.asm.jcc(Cond::Ne, "__rt_uefi_write_invalid");
        self.asm.and_ri(Reg::R11, 0x3F);
        self.asm.or_rr(Reg::R10, Reg::R11);
        self.asm.cmp_ri(Reg::R10, 0x10000);
        self.asm.jcc(Cond::B, "__rt_uefi_write_invalid");
        self.asm.cmp_ri(Reg::R10, 0x10FFFF);
        self.asm.jcc(Cond::A, "__rt_uefi_write_invalid");
        self.asm.sub_ri(Reg::R10, 0x10000);
        self.asm.mov_rr(Reg::R14, Reg::R10);
        self.asm.shr_ri(Reg::R14, 10);
        self.asm.add_ri(Reg::R14, 0xD800);
        self.asm.and_ri(Reg::R10, 0x3FF);
        self.asm.add_ri(Reg::R10, 0xDC00);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R10);
        self.asm.add_ri(Reg::R12, 4);
        self.asm.sub_ri(Reg::R13, 4);
        self.asm.mov_rr(Reg::Rcx, Reg::R14);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_write_loop");

        self.asm.label("__rt_uefi_write_invalid");
        self.asm.inc_r(Reg::R12);
        self.asm.dec_r(Reg::R13);
        self.asm.mov_ri(Reg::Rcx, 0xFFFD);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_write_loop");
        self.asm.label("__rt_uefi_write_done");
        self.asm.add_rsp(40);
        self.asm.pop_r(Reg::R14);
        self.asm.pop_r(Reg::R13);
        self.asm.pop_r(Reg::R12);
        self.epilogue();
        Ok(())
    }

    fn emit_uefi_console_read(&mut self) -> Result<(), String> {
        self.ensure("__rt_uefi_putc")?;
        self.asm.label("__rt_uefi_console_read");
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -24), 0);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R8);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -48), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_ri(Reg::Rax, 2);
        self.asm.jcc(Cond::L, "__rt_uefi_console_empty");
        self.asm.mov_rm(Reg::Rax, Mem::rip("__rt_system_table"));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_uefi_console_empty");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rax, 48));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_uefi_console_empty");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R10);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rax, 96));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_uefi_console_empty");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::R11);
        self.asm.label("__rt_uefi_console_loop");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::R10, 16));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_uefi_console_read_key");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.mov_ri(Reg::Rcx, 1);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -56));
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::R11, 96));
        self.asm.call_reg(Reg::R11);
        self.asm.label("__rt_uefi_console_read_key");
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -64), 0);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -40));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -64));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::R10, 8));
        self.asm.call_reg(Reg::R10);
        self.asm.test_eax();
        self.asm.jcc(Cond::Ne, "__rt_uefi_console_loop");
        self.asm.movzx_rm16(Reg::Rax, Mem::base(Reg::Rbp, -62));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_uefi_console_loop");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rax);
        self.asm.cmp_ri(Reg::Rax, 13);
        self.asm.jcc(Cond::E, "__rt_uefi_console_finish");
        self.asm.cmp_ri(Reg::Rax, 8);
        self.asm.jcc(Cond::E, "__rt_uefi_console_backspace");
        self.asm.cmp_ri(Reg::Rax, 32);
        self.asm.jcc(Cond::B, "__rt_uefi_console_loop");
        self.asm.cmp_ri(Reg::Rax, 0x7F);
        self.asm.jcc(Cond::A, "__rt_uefi_console_loop");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.dec_r(Reg::R11);
        self.asm.cmp_rr(Reg::R10, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_uefi_console_loop");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm
            .mov_mr_byte(Mem::index(Reg::Rcx, Reg::R10, 1, 0), Reg::Rax);
        self.asm.inc_r(Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R10);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_uefi_console_loop");
        self.asm.mov_rr(Reg::Rcx, Reg::Rax);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_console_loop");
        self.asm.label("__rt_uefi_console_backspace");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, "__rt_uefi_console_loop");
        self.asm.dec_r(Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R10);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_uefi_console_loop");
        self.asm.mov_ri(Reg::Rcx, 8);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.mov_ri(Reg::Rcx, 32);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.mov_ri(Reg::Rcx, 8);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.jmp_label("__rt_uefi_console_loop");
        self.asm.label("__rt_uefi_console_finish");
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::R10, 1, 0), 0);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_uefi_console_done");
        self.asm.mov_ri(Reg::Rcx, 13);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.mov_ri(Reg::Rcx, 10);
        self.asm.call_label("__rt_uefi_putc");
        self.asm.label("__rt_uefi_console_done");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        self.asm.label("__rt_uefi_console_empty");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    // ---- linux-x64: raw Linux syscalls, no C library ----
    //
    // The generated ELF has no interpreter, so every OS service is a
    // `syscall` instruction. The helpers below use the Linux x86-64 ABI
    // (number in RAX, args in RDI, RSI, RDX, R10, R8, R9).

    /// `write(fd, buf, len)`: writes the whole buffer, retrying short
    /// writes. Input: RDI fd, RSI buffer, RDX length. Returns 0 on success
    /// or -1 when the kernel reports an error.
    fn emit_linux_write_all(&mut self) -> Result<(), String> {
        self.asm.label("__rt_write_all");
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rdi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdx);
        self.asm.label("__rt_write_all_loop");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_write_all_done");
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.syscall(1); // write
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_write_all_fail");
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::R11);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.sub_rr(Reg::R11, Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R11);
        self.asm.jmp_label("__rt_write_all_loop");
        self.asm.label("__rt_write_all_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_write_all_done");
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `write_stdout(buf: text, len: integer)` on Linux.
    fn emit_linux_write_stdout(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stdout");
        self.prologue(64);
        self.asm.mov_rr(Reg::Rsi, Reg::Rcx);
        self.asm.mov_ri(Reg::Rdi, 1);
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    fn emit_linux_write_stderr(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        self.asm.label("__rt_write_stderr");
        self.prologue(64);
        self.asm.mov_rr(Reg::Rsi, Reg::Rcx);
        self.asm.mov_ri(Reg::Rdi, 2);
        self.asm.call_label("__rt_write_all");
        self.epilogue();
        Ok(())
    }

    fn emit_linux_exit(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
        self.syscall(60); // exit
        self.asm.int3();
        Ok(())
    }

    /// `sleep(milliseconds)` with `nanosleep`.
    fn emit_linux_sleep(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.mov_ri(Reg::R10, 1000);
        self.asm.cqo();
        self.asm.idiv_r(Reg::R10);
        self.asm.mov_rr(Reg::Rdi, Reg::Rax); // seconds
        self.asm.imul_ri(Reg::Rdx, 1_000_000); // nanoseconds
        self.asm.sub_rsp(16);
        self.asm.mov_mr(Mem::base(Reg::Rsp, 0), Reg::Rdi);
        self.asm.mov_mr(Mem::base(Reg::Rsp, 8), Reg::Rdx);
        self.asm.mov_rr(Reg::Rdi, Reg::Rsp);
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi);
        self.syscall(35); // nanosleep
        self.asm.add_rsp(16);
        self.epilogue();
        Ok(())
    }

    /// `system(command)` with fork + execve("/bin/sh", ["sh", "-c", cmd]) +
    /// wait4. Returns the child exit status, or 128 + signal when killed.
    fn emit_linux_system(&mut self, label: &str) -> Result<(), String> {
        self.add_data("__rt_sh_path", b"/bin/sh\0", 1)?;
        self.add_data("__rt_sh", b"sh\0", 1)?;
        self.add_data("__rt_sh_c", b"-c\0", 1)?;
        self.asm.label(label);
        self.prologue(256);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // command
        self.syscall(57); // fork
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_system_fail");
        self.asm.jcc(Cond::E, "__rt_system_child");
        // parent: wait4(pid, &status, 0, 0)
        self.asm.mov_rr(Reg::Rdi, Reg::Rax);
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -16), 0);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.syscall(61); // wait4
        self.asm.mov_rm32(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rr(Reg::R11, Reg::Rax);
        self.asm.and_ri(Reg::R11, 0x7F);
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_system_exited");
        self.asm.and_ri(Reg::Rax, 0x7F);
        self.asm.add_ri(Reg::Rax, 128);
        self.epilogue();
        self.asm.label("__rt_system_exited");
        self.asm.shr_ri(Reg::Rax, 8);
        self.asm.and_ri(Reg::Rax, 0xFF);
        self.epilogue();
        self.asm.label("__rt_system_child");
        // argv: ["sh", "-c", command, NULL]. The array must be at
        // increasing addresses: argv[0] at rbp-40, argv[1] at rbp-32, ...
        self.asm.lea(Reg::R11, Mem::rip("__rt_sh"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R11);
        self.asm.lea(Reg::R11, Mem::rip("__rt_sh_c"));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R11);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R11);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -16), 0);
        self.asm.lea(Reg::Rdi, Mem::rip("__rt_sh_path"));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -40));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx); // empty environment
        self.syscall(59); // execve
        self.asm.mov_ri(Reg::Rdi, 127);
        self.syscall(60); // exit (execve failed)
        self.asm.label("__rt_system_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    /// `write_text(path, content) -> integer` on Linux.
    fn emit_linux_write_text(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        self.asm.label(label);
        self.prologue(96);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // content
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x241); // O_WRONLY|O_CREAT|O_TRUNC
        self.asm.mov_ri(Reg::Rdx, 0x1A4); // 0644
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // fd
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // result
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.epilogue();
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    /// `file_exists(path) -> boolean` with `stat`.
    fn emit_linux_file_exists(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(160);
        self.asm.mov_rm(Reg::Rdi, Reg::Rcx);
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -144));
        self.syscall(4); // stat
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.epilogue();
        Ok(())
    }

    /// `read_file(path, buffer, capacity) -> integer` on Linux.
    fn emit_linux_read_file(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(160);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // buffer
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // capacity
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi); // O_RDONLY
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_read_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // fd
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.syscall(0); // read
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // n
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ge, "__rt_read_file_done");
        self.asm.mov_ri(Reg::Rax, -3);
        self.asm.label("__rt_read_file_done");
        self.epilogue();
        self.asm.label("__rt_read_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    /// `write_file(path, buffer, length) -> integer` on Linux.
    fn emit_linux_write_file(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_write_all")?;
        self.asm.label(label);
        self.prologue(160);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x241);
        self.asm.mov_ri(Reg::Rdx, 0x1A4);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_write_file_open_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.epilogue();
        self.asm.label("__rt_write_file_open_fail");
        self.asm.mov_ri(Reg::Rax, -2);
        self.epilogue();
        Ok(())
    }

    /// `read_text(path) -> text` on Linux: whole file copied into the arena.
    fn emit_linux_read_text(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        self.ensure("__rt_trap")?;
        let fail = format!("{label}_fail");
        let io_fail = format!("{label}_io_fail");
        let too_large = format!("{label}_too_large");
        let empty = format!("{label}_empty");
        self.asm.label(label);
        self.prologue(192);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // fd
                                                             // fstat(fd, &stat) to size the allocation; st_size is at offset 48.
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -160));
        self.syscall(5); // fstat
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -160 + 48)); // st_size
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_ri(Reg::R10, 1024 * 1024);
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::A, &too_large); // larger than 1 MiB: trap
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // size
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // dst
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &empty);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.syscall(0); // read
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &io_fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.label(&empty);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rdx, 1, 0), 0);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.epilogue();
        self.asm.label(&too_large);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.syscall(3); // close
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::Arena));
        self.asm
            .lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::Arena)));
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
        self.asm.label(&io_fail);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.syscall(3); // close
        self.asm.label(&fail);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    /// `write_text_file(path, content) -> boolean` on Linux.
    fn emit_linux_write_text_file(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x241);
        self.asm.mov_ri(Reg::Rdx, 0x1A4);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `append_text(path, content) -> boolean` on Linux.
    fn emit_linux_append_text(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_write_all")?;
        let fail = format!("{label}_fail");
        self.asm.label(label);
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x441); // O_WRONLY|O_CREAT|O_APPEND
        self.asm.mov_ri(Reg::Rdx, 0x1A4);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_strlen");
        self.asm.mov_rr(Reg::Rdx, Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.call_label("__rt_write_all");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.setcc_al(Cond::E);
        self.asm.movzx_eax_al();
        self.epilogue();
        self.asm.label(&fail);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// `read_line`/`read_password` on Linux (terminal echo is not disabled).
    fn emit_linux_console_read(&mut self) -> Result<(), String> {
        self.ensure("__rt_write_stdout")?;
        self.asm.label("__rt_console_read");
        self.prologue(128);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // buffer
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // capacity
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::R8); // password flag
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_ri(Reg::R11, 1);
        self.asm.jcc(Cond::Le, "__rt_console_empty");
        self.asm.xor_rr(Reg::Rdi, Reg::Rdi); // fd 0 (stdin)
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -16));
        self.asm.dec_r(Reg::Rdx);
        self.syscall(0); // read
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, "__rt_console_fail");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // n
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -24));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, "__rt_console_strip");
        self.asm.lea(Reg::Rcx, Mem::rip("__rt_newline"));
        self.asm.mov_ri(Reg::Rdx, 1);
        self.asm.call_label("__rt_write_stdout");
        self.asm.label("__rt_console_strip");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.label("__rt_console_strip_loop");
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, "__rt_console_terminate");
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::Rcx, Reg::Rax, 1, -1));
        self.asm.cmp_ri(Reg::R11, 13);
        self.asm.jcc(Cond::E, "__rt_console_strip_dec");
        self.asm.cmp_ri(Reg::R11, 10);
        self.asm.jcc(Cond::E, "__rt_console_strip_dec");
        self.asm.jmp_label("__rt_console_terminate");
        self.asm.label("__rt_console_strip_dec");
        self.asm.dec_r(Reg::Rax);
        self.asm.jmp_label("__rt_console_strip_loop");
        self.asm.label("__rt_console_terminate");
        self.asm
            .mov_mem8_imm(Mem::index(Reg::Rcx, Reg::Rax, 1, 0), 0);
        self.epilogue();
        self.asm.label("__rt_console_fail");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        self.asm.label("__rt_console_empty");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.xor_eax_eax();
        self.epilogue();
        Ok(())
    }

    /// Linux argument initialization: argc/argv come from the initial stack,
    /// saved by the entry point in `__rt_initial_sp` (argc at [sp], argv at
    /// sp+8).
    fn emit_linux_args_init(&mut self) -> Result<(), String> {
        self.add_bss("__rt_argv", 8, 8)?;
        self.add_bss("__rt_argc", 8, 8)?;
        self.add_bss("__rt_args_ready", 1, 1)?;
        self.asm.label("__rt_args_init");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_initial_sp"));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::R11, 0));
        self.asm.mov_mr(Mem::rip("__rt_argc"), Reg::Rax);
        self.asm.add_ri(Reg::R11, 8);
        self.asm.mov_mr(Mem::rip("__rt_argv"), Reg::R11);
        self.asm.mov_mem8_imm(Mem::rip("__rt_args_ready"), 1);
        self.asm.ret();
        Ok(())
    }

    /// `arg(index)` on Linux: argv is a pointer array at `__rt_argv`.
    fn emit_linux_arg(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_args_init")?;
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.movzx_rm8(Reg::R11, Mem::rip("__rt_args_ready"));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::Ne, "__rt_arg_ready");
        self.asm.call_label("__rt_args_init");
        self.asm.label("__rt_arg_ready");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, "__rt_arg_empty");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_argc"));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::Ae, "__rt_arg_empty");
        self.asm.mov_rm(Reg::R10, Mem::rip("__rt_argv"));
        self.asm
            .mov_rm(Reg::Rax, Mem::index(Reg::R10, Reg::Rax, 8, 0));
        self.epilogue();
        self.asm.label("__rt_arg_empty");
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    fn emit_list_dir(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_list_dir(label);
        }
        self.emit_win_list_dir(label)
    }

    fn emit_mkdir(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_mkdir(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.call_import("kernel32.dll", "CreateDirectoryA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &format!("{label}_fail"));
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label(&format!("{label}_fail"));
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    fn emit_remove(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_remove(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "DeleteFileA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &format!("{label}_fail"));
        self.asm.xor_eax_eax();
        self.epilogue();
        self.asm.label(&format!("{label}_fail"));
        self.asm.mov_ri(Reg::Rax, -1);
        self.epilogue();
        Ok(())
    }

    fn emit_getenv(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_getenv(label);
        }
        self.ensure("__rt_alloc")?;
        let notfound = format!("{label}_notfound");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // name
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.xor_rr(Reg::R8, Reg::R8);
        self.call_import("kernel32.dll", "GetEnvironmentVariableA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &notfound);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // size with NUL
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // buffer
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdx, Mem::base(Reg::Rbp, -24));
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.call_import("kernel32.dll", "GetEnvironmentVariableA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &notfound);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        self.asm.label(&notfound);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.epilogue();
        Ok(())
    }

    fn emit_random_int(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_random_int(label);
        }
        let fail = format!("{label}_fail");
        let ok = format!("{label}_ok");
        let full = format!("{label}_full");
        let done = format!("{label}_done");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // lo
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdx); // hi
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -32));
        self.asm.mov_ri(Reg::R8, 8);
        self.asm.mov_ri(Reg::R9, 2);
        self.call_import("bcrypt.dll", "BCryptGenRandom");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -16));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Le, &ok);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax);
        self.asm.label(&ok);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -8));
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &full);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // range
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -24));
        self.asm.div_r(Reg::R10);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.add_rr(Reg::Rax, Reg::Rdx);
        self.asm.jmp_label(&ret);
        self.asm.label(&full);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.jmp_label(&ret);
        self.asm.label(&fail);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.jmp_label(&done);
        self.asm.label(&ret);
        self.asm.label(&done);
        self.epilogue();
        Ok(())
    }

    fn emit_time_ms(&mut self, label: &str) -> Result<(), String> {
        if self.target == Target::LinuxX64 {
            return self.emit_linux_time_ms(label);
        }
        self.asm.label(label);
        self.prologue(32);
        self.call_import("kernel32.dll", "GetTickCount64");
        self.epilogue();
        Ok(())
    }

    fn emit_linux_mkdir(&mut self, label: &str) -> Result<(), String> {
        let fail = format!("{label}_fail");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(32);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdi);
        self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
        self.asm.mov_ri(Reg::Rsi, 0x1ED); // 0755
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(83); // mkdir
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.xor_eax_eax();
        self.asm.jmp_label(&ret);
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.epilogue();
        Ok(())
    }

    fn emit_linux_remove(&mut self, label: &str) -> Result<(), String> {
        let fail = format!("{label}_fail");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(32);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rdi);
        self.asm.mov_rr(Reg::Rdi, Reg::Rcx);
        self.syscall(87); // unlink
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &fail);
        self.asm.xor_eax_eax();
        self.asm.jmp_label(&ret);
        self.asm.label(&fail);
        self.asm.mov_ri(Reg::Rax, -1);
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -16));
        self.epilogue();
        Ok(())
    }

    fn emit_linux_getenv(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_args_init")?;
        let next = format!("{label}_next");
        let cmp = format!("{label}_cmp");
        let name_end = format!("{label}_name_end");
        let advance = format!("{label}_advance");
        let notfound = format!("{label}_notfound");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.call_label("__rt_args_init");
        self.asm.mov_rm(Reg::R11, Mem::rip("__rt_argc"));
        self.asm.inc_r(Reg::R11);
        self.asm.shl_ri(Reg::R11, 3);
        self.asm.mov_rm(Reg::R10, Mem::rip("__rt_argv"));
        self.asm.add_rr(Reg::R11, Reg::R10);
        self.asm.label(&next);
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::R11, 0));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &notfound);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::Rcx, Reg::Rcx);
        self.asm.label(&cmp);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R8, Reg::Rcx, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &name_end);
        self.asm
            .movzx_rm8(Reg::Rdx, Mem::index(Reg::R9, Reg::Rcx, 1, 0));
        self.asm.cmp_rr(Reg::R10, Reg::Rdx);
        self.asm.jcc(Cond::Ne, &advance);
        self.asm.inc_r(Reg::Rcx);
        self.asm.jmp_label(&cmp);
        self.asm.label(&name_end);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R9, Reg::Rcx, 1, 0));
        self.asm.cmp_ri(Reg::R10, 61); // '='
        self.asm.jcc(Cond::Ne, &advance);
        self.asm.mov_rr(Reg::Rax, Reg::R9);
        self.asm.add_rr(Reg::Rax, Reg::Rcx);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.jmp_label(&ret);
        self.asm.label(&advance);
        self.asm.add_ri(Reg::R11, 8);
        self.asm.jmp_label(&next);
        self.asm.label(&notfound);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }

    fn emit_linux_random_int(&mut self, label: &str) -> Result<(), String> {
        let ok = format!("{label}_ok");
        let full = format!("{label}_full");
        let done = format!("{label}_done");
        let ret = format!("{label}_ret");
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rdx);
        self.asm.lea(Reg::Rdi, Mem::base(Reg::Rbp, -40));
        self.asm.mov_ri(Reg::Rsi, 8);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(318); // getrandom
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &done);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Le, &ok);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.label(&ok);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -8));
        self.asm.sub_rr(Reg::Rax, Reg::R10);
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &full);
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.div_r(Reg::R10);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.add_rr(Reg::Rax, Reg::Rdx);
        self.asm.jmp_label(&ret);
        self.asm.label(&full);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.jmp_label(&ret);
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -8));
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }

    fn emit_linux_time_ms(&mut self, label: &str) -> Result<(), String> {
        self.asm.label(label);
        self.prologue(64);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.mov_ri(Reg::Rdi, 1); // CLOCK_MONOTONIC
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -48));
        self.syscall(228); // clock_gettime
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.imul_ri(Reg::Rax, 1000);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.asm.mov_ri(Reg::R11, 1_000_000);
        self.asm.div_r(Reg::R11);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }

    /// `list_dir(path) -> text` on Windows via FindFirstFileA/FindNextFileA.
    /// Two passes: the first sums the entry name lengths, the second copies the
    /// names (separated by '\n') into one arena allocation.
    fn emit_win_list_dir(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_strlen")?;
        self.ensure("__rt_alloc")?;
        let empty = format!("{label}_empty");
        let copy_path = format!("{label}_copypath");
        let copy_done = format!("{label}_copydone");
        let p1_loop = format!("{label}_p1loop");
        let p1_count = format!("{label}_p1count");
        let p1_len = format!("{label}_p1len");
        let p1_len_done = format!("{label}_p1lendone");
        let p1_advance = format!("{label}_p1advance");
        let p2_loop = format!("{label}_p2loop");
        let p2_copy = format!("{label}_p2copy");
        let p2_nonewline = format!("{label}_p2nonewline");
        let p2_len = format!("{label}_p2len");
        let p2_len_done = format!("{label}_p2lendone");
        let p2_advance = format!("{label}_p2advance");
        let done = format!("{label}_done");
        self.asm.label(label);
        self.prologue(384);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rbx);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        // pattern = path + "\\*" in the arena
        self.asm.call_label("__rt_strlen");
        self.asm.add_ri(Reg::Rax, 3);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rax); // pattern
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::R9, Mem::base(Reg::Rbp, -8));
        self.asm.xor_rr(Reg::R10, Reg::R10);
        self.asm.label(&copy_path);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R9, Reg::R10, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &copy_done);
        self.asm
            .mov_mr_byte(Mem::index(Reg::R8, Reg::R10, 1, 0), Reg::R11);
        self.asm.inc_r(Reg::R10);
        self.asm.jmp_label(&copy_path);
        self.asm.label(&copy_done);
        self.asm.mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 92); // '\\'
        self.asm.inc_r(Reg::R10);
        self.asm.mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 42); // '*'
        self.asm.inc_r(Reg::R10);
        self.asm.mov_mem8_imm(Mem::index(Reg::R8, Reg::R10, 1, 0), 0);
        // pass 1: total length (name + '\n' per entry)
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindFirstFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &empty);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax); // handle
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -32), 0); // total
        self.asm.label(&p1_loop);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -340)); // cFileName
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 0));
        self.asm.cmp_ri(Reg::R11, 46); // '.'
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 1));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p1_advance);
        self.asm.cmp_ri(Reg::R11, 46);
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 2));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p1_advance);
        self.asm.label(&p1_count);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p1_len);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R10, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p1_len_done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p1_len);
        self.asm.label(&p1_len_done);
        self.asm.add_ri(Reg::R9, 1);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -32));
        self.asm.add_rr(Reg::R11, Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::R11);
        self.asm.label(&p1_advance);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindNextFileA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &p1_loop);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "FindClose");
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -32));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &empty);
        self.asm.dec_r(Reg::Rax); // drop the last newline
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax);
        // allocate total + 1
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax); // base
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax); // out ptr
        // pass 2: copy names
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -16));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindFirstFileA");
        self.asm.cmp_ri(Reg::Rax, -1);
        self.asm.jcc(Cond::E, &empty);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rax);
        self.asm.label(&p2_loop);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -340));
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 0));
        self.asm.cmp_ri(Reg::R11, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 1));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p2_advance);
        self.asm.cmp_ri(Reg::R11, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R11, Mem::base(Reg::R10, 2));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p2_advance);
        self.asm.label(&p2_copy);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -48));
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -40));
        self.asm.cmp_rr(Reg::Rax, Reg::R11);
        self.asm.jcc(Cond::E, &p2_nonewline);
        self.asm.mov_mem8_imm(Mem::base(Reg::Rax, 0), 10);
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.label(&p2_nonewline);
        self.asm.lea(Reg::R10, Mem::base(Reg::Rbp, -340));
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p2_len);
        self.asm
            .movzx_rm8(Reg::R11, Mem::index(Reg::R10, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R11, Reg::R11);
        self.asm.jcc(Cond::E, &p2_len_done);
        self.asm.mov_rm(Reg::R8, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mr_byte(Mem::base(Reg::R8, 0), Reg::R11);
        self.asm.inc_r(Reg::R8);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::R8);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p2_len);
        self.asm.label(&p2_len_done);
        self.asm.label(&p2_advance);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.asm.lea(Reg::Rdx, Mem::base(Reg::Rbp, -384));
        self.call_import("kernel32.dll", "FindNextFileA");
        self.asm.mov_eax_eax();
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ne, &p2_loop);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -24));
        self.call_import("kernel32.dll", "FindClose");
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -48));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.jmp_label(&done);
        self.asm.label(&empty);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.asm.label(&done);
        self.asm.mov_rm(Reg::Rbx, Mem::base(Reg::Rbp, -56));
        self.epilogue();
        Ok(())
    }

    /// `list_dir(path) -> text` on Linux via open(O_DIRECTORY) + getdents64.
    /// Two passes rewind the directory: the first sums the entry name lengths,
    /// the second copies the non-dot names separated by '\n' into the arena.
    fn emit_linux_list_dir(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_alloc")?;
        let empty = format!("{label}_empty");
        let ret = format!("{label}_ret");
        let close_empty = format!("{label}_closeempty");
        let p1_read = format!("{label}_p1read");
        let p1_read_end = format!("{label}_p1readend");
        let p1_loop = format!("{label}_p1loop");
        let p1_count = format!("{label}_p1count");
        let p1_len = format!("{label}_p1len");
        let p1_len_done = format!("{label}_p1lendone");
        let p1_skip = format!("{label}_p1skip");
        let p2_read = format!("{label}_p2read");
        let p2_read_end = format!("{label}_p2readend");
        let p2_loop = format!("{label}_p2loop");
        let p2_copy = format!("{label}_p2copy");
        let p2_nonewline = format!("{label}_p2nonewline");
        let p2_len = format!("{label}_p2len");
        let p2_len_done = format!("{label}_p2lendone");
        let p2_skip = format!("{label}_p2skip");
        self.asm.label(label);
        self.prologue(4208);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -8), Reg::Rcx); // path
        self.asm.mov_mr(Mem::base(Reg::Rbp, -16), Reg::Rsi);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -24), Reg::Rdi);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -8));
        self.asm.mov_ri(Reg::Rsi, 0x10000); // O_DIRECTORY
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(2); // open
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::L, &empty);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -32), Reg::Rax); // fd
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -40), 0); // total
        self.asm.label(&p1_read);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -4208));
        self.asm.mov_ri(Reg::Rdx, 4096);
        self.syscall(217); // getdents64
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, &p1_read_end);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax); // n
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0); // pos
        self.asm.label(&p1_loop);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Ge, &p1_read);
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -4208));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.movzx_rm16(Reg::R10, Mem::base(Reg::R11, 16));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R10); // d_reclen
        self.asm.lea(Reg::R8, Mem::base(Reg::R11, 19)); // d_name
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 0));
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 1));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p1_skip);
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p1_count);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 2));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p1_skip);
        self.asm.label(&p1_count);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p1_len);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R8, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &p1_len_done);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p1_len);
        self.asm.label(&p1_len_done);
        self.asm.add_ri(Reg::R9, 1);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -40));
        self.asm.add_rr(Reg::R10, Reg::R9);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::R10);
        self.asm.label(&p1_skip);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.jmp_label(&p1_loop);
        self.asm.label(&p1_read_end);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::E, &close_empty);
        self.asm.dec_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -40), Reg::Rax);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.xor_rr(Reg::Rsi, Reg::Rsi);
        self.asm.xor_rr(Reg::Rdx, Reg::Rdx);
        self.syscall(8); // lseek to start
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -40));
        self.asm.add_ri(Reg::Rax, 1);
        self.asm.call_label("__rt_alloc");
        self.asm.mov_mr(Mem::base(Reg::Rbp, -72), Reg::Rax); // base
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::Rax); // out ptr
        self.asm.label(&p2_read);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.asm.lea(Reg::Rsi, Mem::base(Reg::Rbp, -4208));
        self.asm.mov_ri(Reg::Rdx, 4096);
        self.syscall(217);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Le, &p2_read_end);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -48), Reg::Rax);
        self.asm.mov_mem64_imm(Mem::base(Reg::Rbp, -56), 0);
        self.asm.label(&p2_loop);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -48));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::Ge, &p2_read);
        self.asm.lea(Reg::R11, Mem::base(Reg::Rbp, -4208));
        self.asm.add_rr(Reg::R11, Reg::Rax);
        self.asm.movzx_rm16(Reg::R10, Mem::base(Reg::R11, 16));
        self.asm.mov_mr(Mem::base(Reg::Rbp, -64), Reg::R10);
        self.asm.lea(Reg::R8, Mem::base(Reg::R11, 19));
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 0));
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 1));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p2_skip);
        self.asm.cmp_ri(Reg::R9, 46);
        self.asm.jcc(Cond::Ne, &p2_copy);
        self.asm.movzx_rm8(Reg::R9, Mem::base(Reg::R8, 2));
        self.asm.test_rr(Reg::R9, Reg::R9);
        self.asm.jcc(Cond::E, &p2_skip);
        self.asm.label(&p2_copy);
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -80));
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -72));
        self.asm.cmp_rr(Reg::Rax, Reg::R10);
        self.asm.jcc(Cond::E, &p2_nonewline);
        self.asm.mov_mem8_imm(Mem::base(Reg::Rax, 0), 10);
        self.asm.inc_r(Reg::Rax);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::Rax);
        self.asm.label(&p2_nonewline);
        self.asm.xor_rr(Reg::R9, Reg::R9);
        self.asm.label(&p2_len);
        self.asm
            .movzx_rm8(Reg::R10, Mem::index(Reg::R8, Reg::R9, 1, 0));
        self.asm.test_rr(Reg::R10, Reg::R10);
        self.asm.jcc(Cond::E, &p2_len_done);
        self.asm.mov_rm(Reg::R11, Mem::base(Reg::Rbp, -80));
        self.asm.mov_mr_byte(Mem::base(Reg::R11, 0), Reg::R10);
        self.asm.inc_r(Reg::R11);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -80), Reg::R11);
        self.asm.inc_r(Reg::R9);
        self.asm.jmp_label(&p2_len);
        self.asm.label(&p2_len_done);
        self.asm.label(&p2_skip);
        self.asm.mov_rm(Reg::R10, Mem::base(Reg::Rbp, -64));
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -56));
        self.asm.add_rr(Reg::Rax, Reg::R10);
        self.asm.mov_mr(Mem::base(Reg::Rbp, -56), Reg::Rax);
        self.asm.jmp_label(&p2_loop);
        self.asm.label(&p2_read_end);
        self.asm.mov_rm(Reg::Rcx, Mem::base(Reg::Rbp, -80));
        self.asm.mov_mem8_imm(Mem::base(Reg::Rcx, 0), 0);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3); // close
        self.asm.mov_rm(Reg::Rax, Mem::base(Reg::Rbp, -72));
        self.asm.jmp_label(&ret);
        self.asm.label(&close_empty);
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -32));
        self.syscall(3);
        self.asm.label(&empty);
        self.asm.lea(Reg::Rax, Mem::rip("__rt_empty"));
        self.asm.label(&ret);
        self.asm.mov_rm(Reg::Rsi, Mem::base(Reg::Rbp, -16));
        self.asm.mov_rm(Reg::Rdi, Mem::base(Reg::Rbp, -24));
        self.epilogue();
        Ok(())
    }
}
