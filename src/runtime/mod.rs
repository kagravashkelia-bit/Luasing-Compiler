use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::asm::{Asm, Cond, Mem, Reg};
use crate::ast::Type;
use crate::pe::{iat_label, DataSection};
use crate::Target;

pub type Imports = BTreeMap<String, BTreeSet<String>>;

/// Size of the bump-allocated text arena used by concatenation and
/// integer-to-text conversion. It lives in `.bss` (virtual, demand-zero),
/// so it does not add bytes to the executable file on disk.
/// Bump-allocated text arena size. It lives in `.bss` (virtual, demand-zero),
/// so it adds no bytes to the executable; 64 MiB lets text-heavy programs
/// (files, repeated `replace`, concatenation loops) run without exhausting
/// the arena at a few kilobytes. UEFI uses a smaller 8 MiB arena.
const TEXT_ARENA_SIZE: usize = 64 * 1024 * 1024;
const UEFI_TEXT_ARENA_SIZE: usize = 8 * 1024 * 1024;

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
    Malloc,
    Calloc,
    Realloc,
    Free,
    MemCopy,
    MemSet,
    PtrToInt,
    IntToPtr,
    // Freestanding hardware access (AA03): baremetal-x64 only.
    VolRead8,
    VolRead16,
    VolRead32,
    VolRead64,
    VolWrite8,
    VolWrite16,
    VolWrite32,
    VolWrite64,
    MemoryBarrier,
    PortIn8,
    PortIn16,
    PortIn32,
    PortOut8,
    PortOut16,
    PortOut32,
    CpuHlt,
    CpuCli,
    CpuSti,
    CpuPause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamTy {
    Int,
    Bool,
    Str,
    Bytes,
    Ptr,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub params: &'static [ParamTy],
    pub ret: Type,
}

/// Every name accepted by `Builtin::from_name`, for typo hints.
pub const BUILTIN_NAMES: &[&str] = &[
    "print", "show", "println", "say", "eprint", "eprintln", "len", "str_eq",
    "to_text", "argc", "arg", "exit", "read_line", "read_password", "read_file", "write_file",
    "file_exists", "create_vault", "enter_vault", "sleep", "abs", "min", "max", "concat",
    "to_string", "starts_with", "ends_with", "contains", "index_of", "system", "write_text", "substr",
    "slice", "read_text", "write_text_file", "append_text", "parse_int", "split_into", "len_bytes", "str_cmp",
    "to_hex", "to_bin", "list_dir", "mkdir", "remove", "getenv", "random_integer", "time_ms",
    "malloc", "calloc", "realloc", "free", "mem_copy", "mem_set", "pointer_to_integer", "integer_to_pointer",
];

impl Builtin {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "print" | "show" => Builtin::Print,
            "println" | "say" => Builtin::Println,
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
            "malloc" => Builtin::Malloc,
            "calloc" => Builtin::Calloc,
            "realloc" => Builtin::Realloc,
            "free" => Builtin::Free,
            "mem_copy" => Builtin::MemCopy,
            "mem_set" => Builtin::MemSet,
            "pointer_to_integer" => Builtin::PtrToInt,
            "integer_to_pointer" => Builtin::IntToPtr,
            "volatile_read8" => Builtin::VolRead8,
            "volatile_read16" => Builtin::VolRead16,
            "volatile_read32" => Builtin::VolRead32,
            "volatile_read64" => Builtin::VolRead64,
            "volatile_write8" => Builtin::VolWrite8,
            "volatile_write16" => Builtin::VolWrite16,
            "volatile_write32" => Builtin::VolWrite32,
            "volatile_write64" => Builtin::VolWrite64,
            "memory_barrier" => Builtin::MemoryBarrier,
            "port_in8" => Builtin::PortIn8,
            "port_in16" => Builtin::PortIn16,
            "port_in32" => Builtin::PortIn32,
            "port_out8" => Builtin::PortOut8,
            "port_out16" => Builtin::PortOut16,
            "port_out32" => Builtin::PortOut32,
            "cpu_hlt" => Builtin::CpuHlt,
            "cpu_cli" => Builtin::CpuCli,
            "cpu_sti" => Builtin::CpuSti,
            "cpu_pause" => Builtin::CpuPause,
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
            Builtin::StrLen => "len",
            Builtin::StrEq => "str_eq",
            Builtin::BytesToStr => "to_text",
            Builtin::Argc => "argc",
            Builtin::Arg => "arg",
            Builtin::Exit => "exit",
            Builtin::ReadLine => "read_line",
            Builtin::ReadPassword => "read_password",
            Builtin::ReadFile => "read_file",
            Builtin::WriteFile => "write_file",
            Builtin::FileExists => "file_exists",
            Builtin::VaultCreate => "create_vault",
            Builtin::VaultLogin => "enter_vault",
            Builtin::SleepMs => "sleep",
            Builtin::Abs => "abs",
            Builtin::Min => "min",
            Builtin::Max => "max",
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
            Builtin::Malloc => "malloc",
            Builtin::Calloc => "calloc",
            Builtin::Realloc => "realloc",
            Builtin::Free => "free",
            Builtin::MemCopy => "mem_copy",
            Builtin::MemSet => "mem_set",
            Builtin::PtrToInt => "pointer_to_integer",
            Builtin::IntToPtr => "integer_to_pointer",
            Builtin::VolRead8 => "volatile_read8",
            Builtin::VolRead16 => "volatile_read16",
            Builtin::VolRead32 => "volatile_read32",
            Builtin::VolRead64 => "volatile_read64",
            Builtin::VolWrite8 => "volatile_write8",
            Builtin::VolWrite16 => "volatile_write16",
            Builtin::VolWrite32 => "volatile_write32",
            Builtin::VolWrite64 => "volatile_write64",
            Builtin::MemoryBarrier => "memory_barrier",
            Builtin::PortIn8 => "port_in8",
            Builtin::PortIn16 => "port_in16",
            Builtin::PortIn32 => "port_in32",
            Builtin::PortOut8 => "port_out8",
            Builtin::PortOut16 => "port_out16",
            Builtin::PortOut32 => "port_out32",
            Builtin::CpuHlt => "cpu_hlt",
            Builtin::CpuCli => "cpu_cli",
            Builtin::CpuSti => "cpu_sti",
            Builtin::CpuPause => "cpu_pause",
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
            Builtin::Malloc => Spec {
                params: &[ParamTy::Int],
                ret: Type::Ptr(Box::new(Type::Byte)),
            },
            Builtin::Calloc => Spec {
                params: &[ParamTy::Int, ParamTy::Int],
                ret: Type::Ptr(Box::new(Type::Byte)),
            },
            Builtin::Realloc => Spec {
                params: &[ParamTy::Ptr, ParamTy::Int],
                ret: Type::Ptr(Box::new(Type::Byte)),
            },
            Builtin::Free => Spec {
                params: &[ParamTy::Ptr],
                ret: Type::Void,
            },
            Builtin::MemCopy => Spec {
                params: &[ParamTy::Ptr, ParamTy::Ptr, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::MemSet => Spec {
                params: &[ParamTy::Ptr, ParamTy::Int, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::PtrToInt => Spec {
                params: &[ParamTy::Ptr],
                ret: Type::Int,
            },
            Builtin::IntToPtr => Spec {
                params: &[ParamTy::Int],
                ret: Type::Ptr(Box::new(Type::Byte)),
            },
            Builtin::VolRead8 => Spec {
                params: &[ParamTy::Ptr],
                ret: Type::U8,
            },
            Builtin::VolRead16 => Spec {
                params: &[ParamTy::Ptr],
                ret: Type::U16,
            },
            Builtin::VolRead32 => Spec {
                params: &[ParamTy::Ptr],
                ret: Type::U32,
            },
            Builtin::VolRead64 => Spec {
                params: &[ParamTy::Ptr],
                ret: Type::U64,
            },
            Builtin::VolWrite8 => Spec {
                params: &[ParamTy::Ptr, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::VolWrite16 => Spec {
                params: &[ParamTy::Ptr, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::VolWrite32 => Spec {
                params: &[ParamTy::Ptr, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::VolWrite64 => Spec {
                params: &[ParamTy::Ptr, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::MemoryBarrier => Spec {
                params: &[],
                ret: Type::Void,
            },
            Builtin::PortIn8 => Spec {
                params: &[ParamTy::Int],
                ret: Type::U8,
            },
            Builtin::PortIn16 => Spec {
                params: &[ParamTy::Int],
                ret: Type::U16,
            },
            Builtin::PortIn32 => Spec {
                params: &[ParamTy::Int],
                ret: Type::U32,
            },
            Builtin::PortOut8 => Spec {
                params: &[ParamTy::Int, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::PortOut16 => Spec {
                params: &[ParamTy::Int, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::PortOut32 => Spec {
                params: &[ParamTy::Int, ParamTy::Int],
                ret: Type::Void,
            },
            Builtin::CpuHlt => Spec {
                params: &[],
                ret: Type::Void,
            },
            Builtin::CpuCli => Spec {
                params: &[],
                ret: Type::Void,
            },
            Builtin::CpuSti => Spec {
                params: &[],
                ret: Type::Void,
            },
            Builtin::CpuPause => Spec {
                params: &[],
                ret: Type::Void,
            },
        }
    }

    pub fn available(self, target: Target) -> bool {
        match target {
            Target::WinX64 => true,
            Target::BaremetalX64 => matches!(
                self,
                Builtin::Abs
                    | Builtin::Min
                    | Builtin::Max
                    | Builtin::StrLen
                    | Builtin::StrEq
                    | Builtin::StartsWith
                    | Builtin::EndsWith
                    | Builtin::Contains
                    | Builtin::IndexOf
                    | Builtin::ParseInt
                    | Builtin::LenBytes
                    | Builtin::StrCmp
                    | Builtin::MemCopy
                    | Builtin::MemSet
                    | Builtin::PtrToInt
                    | Builtin::IntToPtr
                    | Builtin::VolRead8
                    | Builtin::VolRead16
                    | Builtin::VolRead32
                    | Builtin::VolRead64
                    | Builtin::VolWrite8
                    | Builtin::VolWrite16
                    | Builtin::VolWrite32
                    | Builtin::VolWrite64
                    | Builtin::MemoryBarrier
                    | Builtin::PortIn8
                    | Builtin::PortIn16
                    | Builtin::PortIn32
                    | Builtin::PortOut8
                    | Builtin::PortOut16
                    | Builtin::PortOut32
                    | Builtin::CpuHlt
                    | Builtin::CpuCli
                    | Builtin::CpuSti
                    | Builtin::CpuPause
            ),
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
                    | Builtin::Malloc
                    | Builtin::Calloc
                    | Builtin::Realloc
                    | Builtin::Free
                    | Builtin::MemCopy
                    | Builtin::MemSet
                    | Builtin::PtrToInt
                    | Builtin::IntToPtr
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
                    | Builtin::Abs
                    | Builtin::Min
                    | Builtin::Max
                    | Builtin::Malloc
                    | Builtin::Calloc
                    | Builtin::Realloc
                    | Builtin::Free
                    | Builtin::MemCopy
                    | Builtin::MemSet
                    | Builtin::PtrToInt
                    | Builtin::IntToPtr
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
    NullPointer,
    BadFree,
}

pub fn trap_message(kind: TrapKind) -> &'static str {
    match kind {
        TrapKind::Bounds => "__rt_msg_bounds",
        TrapKind::Division => "__rt_msg_division",
        TrapKind::Shift => "__rt_msg_shift",
        TrapKind::Arena => "__rt_msg_arena",
        TrapKind::Overflow => "__rt_msg_overflow",
        TrapKind::Stack => "__rt_msg_stack",
        TrapKind::NullPointer => "__rt_msg_null",
        TrapKind::BadFree => "__rt_msg_heap",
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
        TrapKind::NullPointer => 76,
        TrapKind::BadFree => 77,
    }
}

pub struct EmitRequest {
    pub target: Target,
    pub used: BTreeSet<Builtin>,
    pub traps: BTreeSet<TrapKind>,
    /// Entry code is emitted only when the program has a `main` and the
    /// output is an executable; object files carry no entry point.
    pub main_label: Option<String>,
    pub main_void: bool,
    /// baremetal-x64 opt-in heap size (`heap <bytes>`); 0 means no heap.
    pub heap_size: Option<usize>,
    /// True when the program declares the external trap hook
    /// `foreign task luasing_trap(code: integer) -> nothing`.
    pub trap_hook: bool,
    /// Internal runtime helper labels requested directly by the code
    /// generator (for example `__rt_text_index` or `__rt_f64_to_str`).
    pub extra_helpers: BTreeSet<String>,
}

pub fn emit(
    asm: &mut Asm,
    data: &mut DataSection,
    req: &EmitRequest,
) -> Result<Imports, String> {
    let mut g = RuntimeGen {
        asm,
        data,
        imports: Imports::new(),
        target: req.target,
        emitted: HashSet::new(),
        heap_size: req.heap_size.unwrap_or(0),
        trap_hook: req.trap_hook,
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
            TrapKind::NullPointer => b"error: null pointer dereference\n\0",
            TrapKind::BadFree => b"error: invalid heap pointer\n\0",
        };
        g.add_data(trap_message(*kind), bytes, 1)?;
    }
    if !req.traps.is_empty() {
        g.ensure("__rt_trap")?;
    }
    for helper in &req.extra_helpers {
        g.ensure(helper)?;
    }
    for b in &req.used {
        g.emit_builtin(*b)?;
    }
    match &req.main_label {
        Some(main) => g.emit_entry(main, req.main_void)?,
        None => {
            // No entry code: the loader or the linker's runtime entry owns
            // the process. The stack-budget cell still has to exist because
            // every prologue compares against it.
            g.add_bss("__rt_stack_limit", 8, 8)?;
        }
    }
    Ok(g.imports)
}

struct RuntimeGen<'a> {
    asm: &'a mut Asm,
    data: &'a mut DataSection,
    imports: Imports,
    target: Target,
    emitted: HashSet<String>,
    /// Heap region size for baremetal-x64 (0 = heap not declared).
    heap_size: usize,
    /// Whether a trap calls the external `luasing_trap` hook.
    trap_hook: bool,
}


mod fs;
mod heap;
mod io;
mod linux;
mod process;
mod text;
mod uefi;
mod vault;

impl<'a> RuntimeGen<'a> {
    fn add_data(&mut self, label: &str, bytes: &[u8], align: usize) -> Result<(), String> {
        self.data.add_rdata(label, bytes, align)
    }

    fn add_bss(&mut self, label: &str, size: usize, align: usize) -> Result<(), String> {
        self.data.add_bss(label, size, align)?;
        Ok(())
    }

    fn ensure_bss(&mut self, label: &str, size: usize, align: usize) -> Result<(), String> {
        self.data.ensure_bss(label, size, align)?;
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
            "__rt_strlen_bytes" => self.emit_strlen_bytes(),
            "__rt_streq" => self.emit_streq(),
            "__rt_alloc" => self.emit_alloc(),
            "__rt_index_of" => self.emit_index_of_helper(),
            "__rt_memzero" => self.emit_memzero(),
            "__rt_memcpy" => self.emit_memcpy(),
            "__rt_mem_set" => self.emit_mem_set(),
            "__rt_heap_alloc" => self.emit_heap_alloc(),
            "__rt_heap_free" => self.emit_heap_free(),
            "__rt_heap_calloc" => self.emit_heap_calloc(),
            "__rt_heap_realloc" => self.emit_heap_realloc(),
            "__rt_ptr_identity" => self.emit_ptr_identity(),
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
            "__rt_text_index" => self.emit_text_index(),
            "__rt_utf8_seqlen" => self.emit_utf8_seqlen(),
            "__rt_utf8_sub" => self.emit_utf8_sub(),
            "__rt_utf8_offset" => self.emit_utf8_offset(),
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
            Builtin::Malloc => self.emit_heap_alias(&label, "__rt_heap_alloc"),
            Builtin::Calloc => self.emit_heap_alias(&label, "__rt_heap_calloc"),
            Builtin::Realloc => self.emit_heap_alias(&label, "__rt_heap_realloc"),
            Builtin::Free => self.emit_heap_alias(&label, "__rt_heap_free"),
            Builtin::MemCopy => self.emit_heap_alias(&label, "__rt_memcpy"),
            Builtin::MemSet => self.emit_heap_alias(&label, "__rt_mem_set"),
            Builtin::PtrToInt | Builtin::IntToPtr => self.emit_heap_alias(&label, "__rt_ptr_identity"),
            Builtin::VolRead8
            | Builtin::VolRead16
            | Builtin::VolRead32
            | Builtin::VolRead64
            | Builtin::VolWrite8
            | Builtin::VolWrite16
            | Builtin::VolWrite32
            | Builtin::VolWrite64
            | Builtin::MemoryBarrier
            | Builtin::PortIn8
            | Builtin::PortIn16
            | Builtin::PortIn32
            | Builtin::PortOut8
            | Builtin::PortOut16
            | Builtin::PortOut32
            | Builtin::CpuHlt
            | Builtin::CpuCli
            | Builtin::CpuSti
            | Builtin::CpuPause => {
                unreachable!("hardware builtins are emitted inline by the code generator")
            }
        }
    }

    /// Record the lowest stack address user code may use: the current stack
    /// pointer minus the target's budget. Function prologues compare their
    /// final `rsp` against this value and trap with code 75 instead of
    /// faulting the process.
    fn emit_stack_limit(&mut self, budget: i64) -> Result<(), String> {
        self.add_bss("__rt_stack_limit", 8, 8)?;
        self.asm.mov_rr(Reg::Rax, Reg::Rsp);
        self.asm.sub_ri(Reg::Rax, budget);
        self.asm.mov_mr(Mem::rip("__rt_stack_limit"), Reg::Rax);
        Ok(())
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
        match self.target {
            Target::BaremetalX64 => unreachable!("baremetal-x64 is object mode only: no hosted entry"),
            Target::WinX64 => {
                // 8 MiB stack reserve in the PE header; leave headroom for
                // the trap printer and the runtime helpers.
                self.emit_stack_limit(6 * 1024 * 1024)?;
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
                self.emit_stack_limit(6 * 1024 * 1024)?;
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
                // UEFI reserves 1 MiB of stack; use half and keep the rest
                // for the trap path.
                self.emit_stack_limit(512 * 1024)?;
                self.asm.call_label(main);
                self.asm.xor_eax_eax();
                self.asm.leave();
                self.asm.ret();
            }
        }
        Ok(())
    }

    fn emit_abs(&mut self, label: &str) -> Result<(), String> {
        self.ensure("__rt_trap")?;
        let done = format!("{label}_done");
        let bad = format!("{label}_overflow");
        self.asm.label(label);
        self.asm.mov_rr(Reg::Rax, Reg::Rcx);
        self.asm.test_rr(Reg::Rax, Reg::Rax);
        self.asm.jcc(Cond::Ge, &done);
        self.asm.neg_r(Reg::Rax);
        self.asm.jcc(Cond::O, &bad);
        self.asm.label(&done);
        self.asm.ret();
        self.asm.label(&bad);
        self.asm.mov_ri(Reg::Rcx, trap_code(TrapKind::Overflow));
        self.asm.lea(Reg::Rdx, Mem::rip(trap_message(TrapKind::Overflow)));
        self.asm.sub_rsp(8);
        self.asm.call_label("__rt_trap");
        self.asm.ud2();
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

}
