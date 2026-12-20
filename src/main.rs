// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI for the SigmaOS `cat` port — faithful to GNU coreutils cat:
//! getopt_long "benstuvAET" (permuting, unique-prefix long options),
//! -A/-b/-e/-E/-n/-s/-t/-T/-u option effects, verbatim argv[0]
//! diagnostics, GNU-exact --help/--version with translation note.
#![forbid(unsafe_code)]

use sigmaos_cat::{cat_run, lc_messages_is_en, CatParams};
use std::env;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;

fn prog() -> Vec<u8> {
    env::args_os()
        .next()
        .map(|s| s.as_bytes().to_vec())
        .unwrap_or_else(|| b"cat".to_vec())
}

fn stderr_write(b: &[u8]) {
    let _ = std::io::stderr().write_all(b);
}
fn stdout_write(b: &[u8]) {
    let _ = std::io::stdout().write_all(b);
}

const HELP: &str = r#"Usage: %s [OPTION]... [FILE]...
Concatenate FILE(s) to standard output.

With no FILE, or when FILE is -, read standard input.

  -A, --show-all           equivalent to -vET
  -b, --number-nonblank    number nonempty output lines, overrides -n
  -e                       equivalent to -vE
  -E, --show-ends          display $ at end of each line
  -n, --number             number all output lines
  -s, --squeeze-blank      suppress repeated empty output lines
  -t                       equivalent to -vT
  -T, --show-tabs          display TAB characters as ^I
  -u                       (ignored)
  -v, --show-nonprinting   use ^ and M- notation, except for LFD and TAB
      --help        display this help and exit
      --version     output version information and exit

Examples:
  %s f - g  Output f's contents, then standard input, then g's contents.
  %s        Copy standard input to standard output.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Full documentation <https://www.gnu.org/software/coreutils/cat>
or available locally via: info '(coreutils) cat invocation'
"#;

const TRANSLATION_BUGS: &str =
    "Report any translation bugs to <https://translationproject.org/team/>\n";

fn version_text() -> Vec<u8> {
    // proper_name_lite picks the UTF-8 name only in a UTF-8 locale.
    let author = if sigmaos_cat::is_utf8_locale() {
        "Torbj\u{00f6}rn Granlund"
    } else {
        "Torbjorn Granlund"
    };
    format!(
        "cat (GNU coreutils) 9.4\n\
Copyright (C) 2023 Free Software Foundation, Inc.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by {author} and Richard M. Stallman.\n"
    )
    .into_bytes()
}

fn usage_success() -> ! {
    let p = prog();
    let mut out = Vec::new();
    let mut rest = HELP.as_bytes();
    while let Some(i) = rest.windows(2).position(|w| w == b"%s") {
        out.extend_from_slice(&rest[..i]);
        out.extend_from_slice(&p);
        rest = &rest[i + 2..];
    }
    out.extend_from_slice(rest);
    if !lc_messages_is_en() {
        let marker = b"\nFull documentation";
        if let Some(i) = out.windows(marker.len()).position(|w| w == marker) {
            let tail: Vec<u8> = out.split_off(i + 1);
            out.extend_from_slice(TRANSLATION_BUGS.as_bytes());
            out.extend_from_slice(&tail);
        } else {
            out.extend_from_slice(TRANSLATION_BUGS.as_bytes());
        }
    }
    stdout_write(&out);
    std::process::exit(0);
}

fn try_help() -> ! {
    let mut m = b"Try '".to_vec();
    m.extend_from_slice(&prog());
    m.extend_from_slice(b" --help' for more information.\n");
    stderr_write(&m);
    std::process::exit(1);
}

fn usage_error(msg: &[u8]) -> ! {
    let mut m = prog();
    m.extend_from_slice(b": ");
    m.extend_from_slice(msg);
    m.push(b'\n');
    stderr_write(&m);
    try_help();
}

struct LongOpt {
    name: &'static [u8],
    code: i32,
}

// Order matches cat.c long_options[].
const LONGOPTS: &[LongOpt] = &[
    LongOpt {
        name: b"number-nonblank",
        code: b'b' as i32,
    },
    LongOpt {
        name: b"number",
        code: b'n' as i32,
    },
    LongOpt {
        name: b"squeeze-blank",
        code: b's' as i32,
    },
    LongOpt {
        name: b"show-nonprinting",
        code: b'v' as i32,
    },
    LongOpt {
        name: b"show-ends",
        code: b'E' as i32,
    },
    LongOpt {
        name: b"show-tabs",
        code: b'T' as i32,
    },
    LongOpt {
        name: b"show-all",
        code: b'A' as i32,
    },
    LongOpt {
        name: b"help",
        code: -2,
    },
    LongOpt {
        name: b"version",
        code: -3,
    },
];

fn main() -> ExitCode {
    let pr = prog();
    let args: Vec<Vec<u8>> = env::args_os()
        .skip(1)
        .map(|s| s.as_bytes().to_vec())
        .collect();

    let mut number = false;
    let mut number_nonblank = false;
    let mut squeeze_blank = false;
    let mut show_ends = false;
    let mut show_nonprinting = false;
    let mut show_tabs = false;
    let mut operands: Vec<Vec<u8>> = Vec::new();

    // ---- getopt_long "benstuvAET" (permuting) ----
    let posix = env::var_os("POSIXLY_CORRECT").is_some();
    let mut options = true;
    let mut i = 0usize;
    while i < args.len() {
        let a = &args[i];
        if options && a.as_slice() == b"--" {
            options = false;
        } else if options && a.len() > 2 && a[0] == b'-' && a[1] == b'-' {
            let body = &a[2..];
            let eq = body.iter().position(|&b| b == b'=');
            let (name, inline_arg) = match eq {
                Some(p) => (&body[..p], Some(&body[p + 1..])),
                None => (body, None),
            };
            if name.is_empty() {
                usage_error(b"unrecognized option '--'");
            }
            let mut found: Option<&LongOpt> = LONGOPTS.iter().find(|o| o.name == name);
            if found.is_none() {
                let matches: Vec<&LongOpt> = LONGOPTS
                    .iter()
                    .filter(|o| o.name.len() > name.len() && o.name.starts_with(name))
                    .collect();
                if !matches.is_empty() && matches.iter().all(|m| m.code == matches[0].code) {
                    found = Some(matches[0]);
                } else if matches.len() > 1 {
                    let mut msg = b"option '--".to_vec();
                    msg.extend_from_slice(body);
                    msg.extend_from_slice(b"' is ambiguous; possibilities:");
                    for m in &matches {
                        msg.extend_from_slice(b" '--");
                        msg.extend_from_slice(m.name);
                        msg.push(b'\'');
                    }
                    usage_error(&msg);
                }
            }
            let lo = match found {
                Some(lo) => lo,
                None => {
                    let mut msg = b"unrecognized option '--".to_vec();
                    msg.extend_from_slice(body);
                    msg.push(b'\'');
                    usage_error(&msg);
                }
            };
            if inline_arg.is_some() {
                let mut msg = b"option '--".to_vec();
                msg.extend_from_slice(lo.name);
                msg.extend_from_slice(b"' doesn't allow an argument");
                usage_error(&msg);
            }
            let c = lo.code;
            if c == b'b' as i32 {
                number = true;
                number_nonblank = true;
            } else if c == b'n' as i32 {
                number = true;
            } else if c == b's' as i32 {
                squeeze_blank = true;
            } else if c == b'v' as i32 {
                show_nonprinting = true;
            } else if c == b'E' as i32 {
                show_ends = true;
            } else if c == b'T' as i32 {
                show_tabs = true;
            } else if c == b'A' as i32 {
                show_nonprinting = true;
                show_ends = true;
                show_tabs = true;
            } else if c == -2 {
                usage_success();
            } else {
                stdout_write(&version_text());
                std::process::exit(0);
            }
        } else if options && a.len() > 1 && a[0] == b'-' {
            let mut j = 1usize;
            while j < a.len() {
                let c = a[j];
                match c {
                    b'b' | b'e' | b'n' | b's' | b't' | b'u' | b'v' | b'A' | b'E' | b'T' => {
                        match c {
                            b'b' => {
                                number = true;
                                number_nonblank = true;
                            }
                            b'e' => {
                                show_ends = true;
                                show_nonprinting = true;
                            }
                            b'n' => number = true,
                            b's' => squeeze_blank = true,
                            b't' => {
                                show_tabs = true;
                                show_nonprinting = true;
                            }
                            b'u' => {}
                            b'v' => show_nonprinting = true,
                            b'A' => {
                                show_nonprinting = true;
                                show_ends = true;
                                show_tabs = true;
                            }
                            b'E' => show_ends = true,
                            b'T' => show_tabs = true,
                            _ => unreachable!(),
                        }
                        j += 1;
                    }
                    _ => {
                        let mut msg = b"invalid option -- '".to_vec();
                        msg.push(c);
                        msg.push(b'\'');
                        usage_error(&msg);
                    }
                }
            }
        } else {
            operands.push(a.clone());
            if posix {
                options = false;
            }
        }
        i += 1;
    }

    let code = cat_run(&CatParams {
        prog: pr,
        files: operands,
        number,
        number_nonblank,
        squeeze_blank,
        show_ends,
        show_nonprinting,
        show_tabs,
    });
    ExitCode::from(code as u8)
}
