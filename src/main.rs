#![forbid(unsafe_code)]
use sigmaos_cat::{cat_files, cat_raw, CatOpts};
use std::env;
use std::fs::File;
use std::io::{self, BufReader};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "--version") {
        println!("Usage: cat [OPTION]... [FILE]...\n\nConcatenate FILE(s) to standard output.\nWith no FILE, or when FILE is -, read standard input.\n\n  -A, --show-all       equivalent to -vET\n  -b, --number-nonblank  number nonempty output lines, overrides -n\n  -e                    equivalent to -vE\n  -E, --show-ends      display $ at end of each line\n  -n, --number         number all output lines\n  -s, --squeeze-blank  suppress repeated empty output lines\n  -t                    equivalent to -vT\n  -T, --show-tabs      display TAB characters as ^I\n  -v, --show-nonprinting  use ^ and M- notation\n      --help        display this help and exit\n      --version     output version information and exit");
        return ExitCode::SUCCESS;
    }
    let mut o = CatOpts::default();
    let mut files: Vec<String> = Vec::new();
    for a in &args {
        match a.as_str() {
            "-A" | "--show-all" => o = o.show_all(),
            "-b" | "--number-nonblank" => {
                o.number_nonblank = true;
                o.number = false;
            }
            "-e" => {
                o.show_nonprinting = true;
                o.show_ends = true;
            }
            "-E" | "--show-ends" => o.show_ends = true,
            "-n" | "--number" => {
                if !o.number_nonblank {
                    o.number = true;
                }
            }
            "-s" | "--squeeze-blank" => o.squeeze_blank = true,
            "-t" => {
                o.show_nonprinting = true;
                o.show_tabs = true;
            }
            "-T" | "--show-tabs" => o.show_tabs = true,
            "-v" | "--show-nonprinting" => o.show_nonprinting = true,
            s if s.starts_with('-') && s.len() > 1 && s != "-" => {
                // combined short opts
                let mut ok = true;
                for c in s[1..].chars() {
                    match c {
                        'A' => o = o.show_all(),
                        'b' => {
                            o.number_nonblank = true;
                            o.number = false;
                        }
                        'e' => {
                            o.show_nonprinting = true;
                            o.show_ends = true;
                        }
                        'E' => o.show_ends = true,
                        'n' => {
                            if !o.number_nonblank {
                                o.number = true;
                            }
                        }
                        's' => o.squeeze_blank = true,
                        't' => {
                            o.show_nonprinting = true;
                            o.show_tabs = true;
                        }
                        'T' => o.show_tabs = true,
                        'v' => o.show_nonprinting = true,
                        _ => ok = false,
                    }
                }
                if !ok {
                    eprintln!("cat: invalid option -- '{}'", &s[1..2]);
                    eprintln!("Try 'cat --help' for more information.");
                    return ExitCode::from(1);
                }
            }
            _ => files.push(a.clone()),
        }
    }
    if files.is_empty() {
        files.push("-".to_string());
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let formatted = o.number
        || o.number_nonblank
        || o.show_ends
        || o.show_tabs
        || o.squeeze_blank
        || o.show_nonprinting;
    let status = if !formatted {
        // raw fast path per file
        let mut st = ExitCode::SUCCESS;
        for f in &files {
            let res = if f == "-" {
                cat_raw(io::stdin().lock(), &mut out)
            } else {
                File::open(f).and_then(|file| cat_raw(BufReader::new(file), &mut out))
            };
            if let Err(e) = res {
                eprintln!("cat: {f}: {e}");
                st = ExitCode::from(1);
            }
        }
        st
    } else {
        match cat_files(&files, &o, &mut out) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("cat: {e}");
                ExitCode::from(1)
            }
        }
    };
    status
}
