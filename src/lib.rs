//! cat — concatenate files and write to stdout.
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};

/// Options for cat output formatting.
#[derive(Debug, Default, Clone, Copy)]
pub struct CatOpts {
    pub number: bool,           // -n
    pub number_nonblank: bool,  // -b (overrides -n)
    pub show_ends: bool,        // -E
    pub show_tabs: bool,        // -T
    pub squeeze_blank: bool,    // -s
    pub show_nonprinting: bool, // -v
}

impl CatOpts {
    /// -A equivalent: -vET
    pub fn show_all(&self) -> Self {
        Self {
            show_nonprinting: true,
            show_ends: true,
            show_tabs: true,
            ..*self
        }
    }
}

fn printable(b: u8, opts: &CatOpts) -> String {
    // returns the display form of byte b (may be multichar for escapes)
    let mut s = String::new();
    match b {
        0..=8 | 11 | 12 | 14..=31 => {
            if opts.show_nonprinting {
                s.push('^');
                s.push((b + 64) as char);
            } else {
                s.push(b as char);
            }
        }
        127 => {
            if opts.show_nonprinting {
                s.push_str("^?");
            } else {
                s.push(127 as char);
            }
        }
        _ => s.push(b as char),
    }
    s
}

/// Process one byte stream line-by-line with numbering/ends/tabs.
/// `at_bol` tracks beginning-of-line for -b numbering and -s squeezing.
pub fn cat_reader<R: BufRead, W: Write + ?Sized>(
    r: R,
    opts: &CatOpts,
    out: &mut W,
    line_no: &mut u64,
    prev_blank: &mut bool,
) -> io::Result<()> {
    let mut reader = r;
    loop {
        let mut line = Vec::new();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let had_nl = line.last() == Some(&b'\n');
        if had_nl {
            line.pop();
        }
        let is_blank = line.iter().all(|&b| b == b' ' || b == b'\t');
        if opts.squeeze_blank && is_blank && *prev_blank {
            continue;
        }
        *prev_blank = is_blank;
        if opts.number_nonblank {
            if !is_blank {
                *line_no += 1;
                write!(out, "{:>6}\t", *line_no)?;
            }
            // blank lines get no prefix at all under -b
        } else if opts.number {
            *line_no += 1;
            write!(out, "{:>6}\t", *line_no)?;
        }
        for &b in &line {
            if opts.show_tabs && b == b'\t' {
                out.write_all(b"^I")?;
            } else {
                out.write_all(printable(b, opts).as_bytes())?;
            }
        }
        if had_nl {
            if opts.show_ends {
                out.write_all(b"$")?;
            }
            out.write_all(b"\n")?;
        }
    }
    Ok(())
}

/// Concatenate files (or "-" for stdin) with shared numbering state.
pub fn cat_files(files: &[String], opts: &CatOpts, out: &mut dyn Write) -> io::Result<()> {
    let mut line_no = 0u64;
    let mut prev_blank = false;
    for f in files {
        if f == "-" {
            let stdin = io::stdin();
            cat_reader(
                BufReader::new(stdin.lock()),
                opts,
                out,
                &mut line_no,
                &mut prev_blank,
            )?;
        } else {
            let file = File::open(f)?;
            cat_reader(
                BufReader::new(file),
                opts,
                out,
                &mut line_no,
                &mut prev_blank,
            )?;
        }
    }
    Ok(())
}

/// Fast path: no formatting options — raw byte copy.
pub fn cat_raw<R: Read, W: Write + ?Sized>(mut r: R, out: &mut W) -> io::Result<u64> {
    let mut buf = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        total += n as u64;
    }
    Ok(total)
}
