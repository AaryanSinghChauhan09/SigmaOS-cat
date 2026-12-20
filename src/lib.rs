//! Faithful port of the GNU coreutils cat(1) support core:
//! quotearg locale/shell quoting for diagnostics, errno_str,
//! io_blksize, safe_read/full_write semantics, the cat() format
//! state machine (line-number buffer, squeeze-blank, pending-CR,
//! M-/^ notation), simple_cat, and copy_cat (copy_file_range with
//! the GNU fallback errno set). unsafe confined to this file.
#![allow(missing_docs)]

use std::sync::OnceLock;

// ------------------------------------------------------------------
// Locale detection (gnulib gettext_quote / MB_CUR_MAX)
// ------------------------------------------------------------------

/// Whether the locale codeset is UTF-8 (single-byte locales get ''
/// quotes and per-byte isprint checks, like MB_CUR_MAX == 1).
pub fn is_utf8_locale() -> bool {
    static UTF8: OnceLock<bool> = OnceLock::new();
    *UTF8.get_or_init(|| {
        // SAFETY: one-time locale probe at first use.
        unsafe {
            libc::setlocale(libc::LC_ALL, c"".as_ptr());
            let cs = libc::nl_langinfo(libc::CODESET);
            if cs.is_null() {
                return false;
            }
            let v = std::ffi::CStr::from_ptr(cs).to_string_lossy();
            let u = v.to_ascii_uppercase();
            u.contains("UTF-8") || u.contains("UTF8")
        }
    })
}

fn unibyte_locale() -> bool {
    !is_utf8_locale()
}

// ------------------------------------------------------------------
// quotearg: faithful port of quotearg_buffer_restyled for the styles
// pathchk needs (shell_escape+colon, shell_escape_always, locale).
// ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum QStyle {
    /// Resolved shell_always_quoting_style (all shell styles resolve
    /// to this inside quotearg_buffer_restyled).
    ShellAlways,
    /// c_quoting_style (single-quote restyle).
    CQuote,
    /// locale_quoting_style.
    Locale,
}

struct QState {
    out: Vec<u8>,
    elide: bool,
    style: QStyle,
    escaping: bool,
    pending_shell_escape_end: bool,
    encountered_single_quote: bool,
    all_compat: bool,
    unibyte: bool,
    qtt_colon: bool,
}

impl QState {
    #[inline]
    fn store(&mut self, c: u8) {
        self.out.push(c);
    }

    /// START_ESC — Err means C `goto force_outer_quoting_style`.
    fn start_esc(&mut self) -> Result<(), ()> {
        if self.elide {
            return Err(());
        }
        self.escaping = true;
        if self.style == QStyle::ShellAlways && !self.pending_shell_escape_end {
            self.store(b'\'');
            self.store(b'$');
            self.store(b'\'');
            self.pending_shell_escape_end = true;
        }
        self.store(b'\\');
        Ok(())
    }

    /// END_ESC — runs before every store_c.
    fn end_esc(&mut self) {
        if self.pending_shell_escape_end && !self.escaping {
            self.store(b'\'');
            self.store(b'\'');
            self.pending_shell_escape_end = false;
        }
    }
}

/// UTF-8 quote marks for locale_quoting_style (gettext_quote fallback).
fn locale_quotes() -> (&'static [u8], &'static [u8]) {
    if is_utf8_locale() {
        ("\u{2018}".as_bytes(), "\u{2019}".as_bytes())
    } else {
        (b"'", b"'")
    }
}

/// scan one char / multibyte sequence: (length, printable)
fn scan_mb(arg: &[u8], i: usize, unibyte: bool) -> (usize, bool) {
    if unibyte {
        let c = arg[i];
        return (1, (0x20..=0x7e).contains(&c));
    }
    let rest = &arg[i..];
    match std::str::from_utf8(rest) {
        Ok(s) => {
            let ch = s.chars().next().unwrap();
            (ch.len_utf8(), is_c32print(ch))
        }
        Err(e) => {
            let v = e.valid_up_to();
            if v > 0 {
                let ch = std::str::from_utf8(&rest[..v])
                    .unwrap()
                    .chars()
                    .next()
                    .unwrap();
                (ch.len_utf8(), is_c32print(ch))
            } else {
                (1, false)
            }
        }
    }
}

extern "C" {
    /// POSIX iswprint(3); wint_t is u32 on Linux.
    fn iswprint(wc: u32) -> i32;
}

/// gnulib c32isprint on glibc/Linux resolves to the system iswprint(3)
/// under the (already set) locale.
fn is_c32print(ch: char) -> bool {
    // SAFETY: iswprint is always safe to call; the locale was set by
    // is_utf8_locale() before any multibyte scan.
    unsafe { iswprint(ch as u32) != 0 }
}

/// Result of one quotearg_buffer_restyled pass: output bytes plus the
/// state variables that persist across C's `goto process_input`
/// re-run (pending_shell_escape_end, encountered_single_quote,
/// all_c_and_shell_quote_compat are declared before the label in
/// coreutils 9.4's quotearg.c and therefore carry over).
#[derive(Default)]
pub struct QResult {
    out: Vec<u8>,
    pending_end: bool,
    all_compat: bool,
    encountered_sq: bool,
}

/// One pass of quotearg_buffer_restyled.
/// `pending0` seeds pending_shell_escape_end (nonzero only on the
/// C-faithful re-run after the single-quote scan pass).
/// Err(()) == C `goto force_outer_quoting_style`.
fn quotearg_pass(
    arg: &[u8],
    elide: bool,
    style: QStyle,
    qtt_colon: bool,
    pending0: bool,
) -> Result<QResult, ()> {
    let n = arg.len();
    let (left_quote, right_quote) = if style == QStyle::Locale {
        locale_quotes()
    } else {
        (&b"'"[..], &b"'"[..])
    };
    // quote_string: c/shell styles use "'" (shell) or "\"" (c);
    // locale uses right_quote.
    let quote_string: &[u8] = match style {
        QStyle::CQuote => b"\"",
        QStyle::Locale => right_quote,
        _ => b"'",
    };
    // is_shell: C `quoting_style == shell_always_quoting_style` after
    // style resolution — true for both ShellAlways and CQuote? No:
    // CQuote is the literal c_quoting_style, not shell_always.
    let is_shell = style == QStyle::ShellAlways;

    let mut q = QState {
        out: Vec::new(),
        elide,
        style,
        escaping: false,
        pending_shell_escape_end: pending0,
        encountered_single_quote: false,
        all_compat: true,
        unibyte: unibyte_locale(),
        qtt_colon,
    };

    // ---- style-resolution switch ----
    match style {
        QStyle::CQuote => {
            if !elide {
                q.store(b'"');
            }
        }
        QStyle::Locale => {
            if !elide {
                for &b in left_quote {
                    q.store(b);
                }
            }
        }
        QStyle::ShellAlways => {
            if !elide {
                q.store(b'\'');
            }
        }
    }

    let mut i = 0usize;
    while i < n {
        q.escaping = false;
        let mut is_right_quote = false;
        // backslash_escapes && style != shell_always && quote_string_len
        // && memeq(arg+i, quote_string)
        if style != QStyle::ShellAlways
            && !quote_string.is_empty()
            && arg[i..].starts_with(quote_string)
        {
            if elide {
                return Err(());
            }
            is_right_quote = true;
        }

        let c = arg[i];
        let mut compat = false;
        let mut esc: Option<u8> = None;
        let mut mb: Option<(usize, bool)> = None;
        let mut pre: Option<&'static [u8]> = None;

        match c {
            0 => {
                q.start_esc()?;
                if style != QStyle::ShellAlways && i + 1 < n && arg[i + 1].is_ascii_digit() {
                    q.store(b'0');
                    q.store(b'0');
                }
                // c = '0' → store_c stores '0' after the escape prefix
                q.end_esc();
                q.store(b'0');
                if !compat {
                    q.all_compat = false;
                }
                i += 1;
                continue;
            }
            b'?' => {
                // trigraph split only for c_quoting_style with
                // QA_SPLIT_TRIGRAPHS — never set for our callers.
                if is_shell && elide {
                    return Err(());
                }
            }
            0x07 => esc = Some(b'a'),
            0x08 => esc = Some(b'b'),
            0x0c => esc = Some(b'f'),
            b'\n' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'n');
            }
            b'\r' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b'r');
            }
            b'\t' => {
                if is_shell && elide {
                    return Err(());
                }
                esc = Some(b't');
            }
            0x0b => esc = Some(b'v'),
            b'\\' => {
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    // goto store_c: raw backslash
                } else {
                    esc = Some(b'\\');
                }
            }
            b'{' | b'}' => {
                if n == 1 {
                    // isolated → falls into #/~ group → i==0 →
                    // space/special group
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b'#' | b'~' => {
                if i == 0 {
                    compat = true;
                    if is_shell && elide {
                        return Err(());
                    }
                }
            }
            b' ' => {
                compat = true;
                if is_shell && elide {
                    return Err(());
                }
            }
            b'!' | b'"' | b'$' | b'&' | b'(' | b')' | b'*' | b';' | b'<' | b'=' | b'>' | b'['
            | b'^' | b'`' | b'|' => {
                if is_shell && elide {
                    return Err(());
                }
            }
            b'\'' => {
                q.encountered_single_quote = true;
                compat = true;
                if is_shell {
                    if elide {
                        return Err(());
                    }
                    pre = Some(b"'\\'");
                    q.pending_shell_escape_end = false;
                }
            }
            b'%'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b'0'..=b'9'
            | b'A'..=b'Z'
            | b']'
            | b'_'
            | b'a'..=b'z'
            | b':' => {
                compat = true;
            }
            _ => {
                mb = Some(scan_mb(arg, i, q.unibyte));
            }
        }

        if let Some((m, printable)) = mb {
            compat = printable;
            if 1 < m || (!printable) {
                // multibyte sequence or unprintable unibyte char
                let ilim = i + m;
                let mut j = i;
                let mut cc = arg[j];
                loop {
                    if !printable {
                        q.start_esc()?;
                        q.store(b'0' + (cc >> 6));
                        q.store(b'0' + ((cc >> 3) & 7));
                        cc = b'0' + (cc & 7);
                    } else if is_right_quote {
                        q.store(b'\\');
                        is_right_quote = false;
                    }
                    if ilim <= j + 1 {
                        break;
                    }
                    q.end_esc();
                    q.store(cc);
                    j += 1;
                    cc = arg[j];
                }
                q.end_esc();
                q.store(cc);
                if !compat {
                    q.all_compat = false;
                }
                i = j + 1;
                continue;
            }
        }

        // quote_these_too escape: consulted when
        // ((backslash_escapes && style != shell_always) || elide)
        // && quote_these_too && bit(c).  backslash_escapes and
        // quote_string_len are always true for our styles; only ':'
        // is ever flagged.
        if !is_right_quote && (!is_shell || elide) && q.qtt_colon && c == b':' {
            q.start_esc()?;
            q.end_esc();
            q.store(b':');
            if !compat {
                q.all_compat = false;
            }
            i += 1;
            continue;
        }

        if let Some(p) = pre {
            for &b in p {
                q.store(b);
            }
        }
        if esc.is_some() {
            q.start_esc()?;
        }
        q.end_esc();
        q.store(esc.unwrap_or(c));
        if !compat {
            q.all_compat = false;
        }
        i += 1;
    }

    if q.out.is_empty() && is_shell && elide {
        return Err(());
    }

    // closing quote_string
    if !elide {
        for &b in quote_string {
            q.store(b);
        }
    }
    Ok(QResult {
        out: q.out,
        pending_end: q.pending_shell_escape_end,
        all_compat: q.all_compat,
        encountered_sq: q.encountered_single_quote,
    })
}

/// Non-elide shell_always pass with the C-faithful single-quote
/// handling: a scan pass detects whether every character is compatible
/// with both C and shell quoting; if so the result is restyled to
/// c_quoting_style, otherwise the pass re-runs with
/// pending_shell_escape_end carried over from the scan.
fn quotearg_shell_full(arg: &[u8], qtt_colon: bool) -> Vec<u8> {
    let r = quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, false).unwrap_or_default();
    if !r.encountered_sq {
        return r.out;
    }
    if r.all_compat {
        return quotearg_pass(arg, false, QStyle::CQuote, qtt_colon, false)
            .map(|x| x.out)
            .unwrap_or_default();
    }
    quotearg_pass(arg, false, QStyle::ShellAlways, qtt_colon, r.pending_end)
        .map(|x| x.out)
        .unwrap_or_default()
}

/// quotef(): shell-escape quoting with ':' in quote_these_too.
/// Used for file-name diagnostics (coreutils quotef).
pub fn quotef(name: &[u8]) -> Vec<u8> {
    match quotearg_pass(name, true, QStyle::ShellAlways, true, false) {
        Ok(v) => v.out,
        Err(()) => quotearg_shell_full(name, false),
    }
}

/// quoteaf(): shell_escape_always_quoting_style — always '…' quoted,
/// restyled to "…" when a single quote is the only problem.
pub fn quoteaf(name: &[u8]) -> Vec<u8> {
    quotearg_shell_full(name, false)
}

/// quote(): locale_quoting_style — always quoted, C-style escapes.
pub fn quote_locale(name: &[u8]) -> Vec<u8> {
    quotearg_pass(name, false, QStyle::Locale, false, false)
        .map(|x| x.out)
        .unwrap_or_default()
}
/// Mirrors gnulib `emit_ancillary_info`: returns true when the
/// effective LC_MESSAGES locale name starts with "en_" (English
/// locales suppress the --help translation-bugs line). Applies
/// `setlocale(LC_ALL, "")` first, like `initialize_main`.
pub fn lc_messages_is_en() -> bool {
    // SAFETY: setlocale with valid category and ""/NULL pointers is
    // always safe; the returned pointer is a static C string.
    unsafe {
        libc::setlocale(libc::LC_ALL, c"".as_ptr());
        let p = libc::setlocale(libc::LC_MESSAGES, std::ptr::null());
        if p.is_null() {
            return false;
        }
        std::ffi::CStr::from_ptr(p).to_bytes().starts_with(b"en_")
    }
}

use std::ffi::CStr;
#[cfg(unix)]
#[allow(dead_code)]
fn errno() -> i32 {
    // SAFETY: __errno_location is always available on Linux/glibc.
    unsafe { *libc::__errno_location() }
}

/// strerror(3) text for `errno`, matching error(3) output.
pub fn errno_str(e: i32) -> Vec<u8> {
    // SAFETY: strerror returns a pointer to a static C string.
    unsafe {
        let p = libc::strerror(e);
        if p.is_null() {
            Vec::new()
        } else {
            CStr::from_ptr(p).to_bytes().to_vec()
        }
    }
}

#[allow(dead_code)]
fn c_str(bytes: &[u8]) -> std::ffi::CString {
    std::ffi::CString::new(bytes).expect("argv strings cannot contain NUL")
}

/// Copy a possibly-null C string into owned bytes.
#[allow(dead_code)]
unsafe fn cstr_bytes(p: *const libc::c_char) -> Option<Vec<u8>> {
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_bytes().to_vec())
    }
}

// ==================================================================
// cat.c engine — io_blksize, safe_read/full_write, simple_cat,
// copy_cat, the cat() format state machine, and main() flow.
// ==================================================================

use std::io::Write;

/// Exit statuses.
pub const EXIT_CANCELED: i32 = 125;

const IO_BUFSIZE: usize = 128 * 1024;
const LINE_COUNTER_BUF_LEN: usize = 20;

/// error(3)-style diagnostic: `prog: msg[: strerror]\n` on stderr.
pub fn error_line(prog: &[u8], errno_: i32, msg: &[u8]) {
    let mut out = prog.to_vec();
    out.extend_from_slice(b": ");
    out.extend_from_slice(msg);
    if errno_ != 0 {
        out.extend_from_slice(b": ");
        out.extend_from_slice(&errno_str(errno_));
    }
    out.push(b'\n');
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(&out);
    let _ = std::io::stderr().flush();
}

/// write_error(): error(EXIT_FAILURE, errno, "write error").
fn write_error(prog: &[u8]) -> ! {
    error_line(prog, errno(), b"write error");
    std::process::exit(1);
}

/// gnulib io_blksize() — optimal I/O size from stat fields.
pub fn io_blksize(mode: u32, blksize: i64) -> usize {
    // ST_BLKSIZE <= 0 -> IO_BUFSIZE
    let mut blocksize: i128 = if blksize <= 0 {
        IO_BUFSIZE as i128
    } else {
        blksize as i128
    };
    // round up to a multiple of IO_BUFSIZE
    blocksize += (IO_BUFSIZE as i128 - 1) - (IO_BUFSIZE as i128 - 1) % blocksize;
    // regular file with non-power-of-two blocksize -> next power of two
    let is_reg = (mode & libc::S_IFMT) == libc::S_IFREG;
    if is_reg && blocksize & (blocksize - 1) != 0 {
        // next power of two >= blocksize
        let mut p: i128 = 1;
        while p < blocksize {
            p <<= 1;
        }
        blocksize = p;
    }
    // cap: MIN(MIN(IDX_MAX, SIZE_MAX)/2 + 1, blocksize) — on 64-bit the
    // cap is enormous, so blocksize always wins for real values.
    blocksize.min(i64::MAX as i128 / 2 + 1) as usize
}

/// safe_read(2): read() with EINTR retry; Err(errno) on failure.
fn safe_read(fd: i32, buf: &mut [u8]) -> Result<usize, i32> {
    loop {
        // SAFETY: buf is a valid writable slice of the given length.
        let r = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if r >= 0 {
            return Ok(r as usize);
        }
        let e = errno();
        if e == libc::EINTR {
            continue;
        }
        return Err(e);
    }
}

/// safe_write(2): write() with EINTR retry; Err(errno) on failure.
fn safe_write(fd: i32, buf: &[u8]) -> Result<usize, i32> {
    loop {
        // SAFETY: buf is a valid readable slice.
        let r = unsafe { libc::write(fd, buf.as_ptr() as *const libc::c_void, buf.len()) };
        if r >= 0 {
            return Ok(r as usize);
        }
        let e = errno();
        if e == libc::EINTR {
            continue;
        }
        return Err(e);
    }
}

/// full_write(3): write all COUNT bytes, retrying partial writes.
/// Returns bytes written; on error errno is set and total < count.
fn full_write(fd: i32, mut buf: &[u8]) -> usize {
    let mut total = 0usize;
    while !buf.is_empty() {
        match safe_write(fd, buf) {
            Ok(0) => {
                // ZERO_BYTE_TRANSFER_ERRNO = ENOSPC for writers.
                unsafe { *libc::__errno_location() = libc::ENOSPC };
                break;
            }
            Ok(n) => {
                total += n;
                buf = &buf[n..];
            }
            Err(_) => break,
        }
    }
    total
}

/// write_pending — flush all pending output bytes.
fn write_pending(outbuf: &mut Vec<u8>, prog: &[u8]) {
    if !outbuf.is_empty() {
        if full_write(libc::STDOUT_FILENO, outbuf) != outbuf.len() {
            write_error(prog);
        }
        outbuf.clear();
    }
}

/// simple_cat — plain read/write loop for the no-format-options path.
fn simple_cat(fd: i32, buf: &mut [u8], infile: &[u8], prog: &[u8]) -> bool {
    loop {
        match safe_read(fd, buf) {
            Err(e) => {
                let mut m = quotef(infile);
                m.extend_from_slice(b": ");
                // error(0, errno, "%s", quotef(infile)) — quotef result is
                // the whole "%s" arg; errno suffix appended by error().
                error_line(prog, e, &m);
                return false;
            }
            Ok(0) => return true,
            Ok(n) => {
                if full_write(libc::STDOUT_FILENO, &buf[..n]) != n {
                    write_error(prog);
                }
            }
        }
    }
}

/// copy_cat — copy_file_range loop. Returns 1 on success, 0 when the
/// caller should fall back to read+write, -1 on diagnosed failure.
fn copy_cat(fd: i32, infile: &[u8], prog: &[u8]) -> i32 {
    // copy_max = MIN(SSIZE_MAX, SIZE_MAX) >> 30 << 30
    let copy_max: usize = ((i64::MAX as usize) >> 30) << 30;
    let mut some_copied = false;
    loop {
        // SAFETY: valid fds; NULL offsets; len within ssize_t range.
        let r = unsafe {
            libc::copy_file_range(
                fd,
                std::ptr::null_mut(),
                libc::STDOUT_FILENO,
                std::ptr::null_mut(),
                copy_max,
                0,
            )
        };
        if r == 0 {
            return if some_copied { 1 } else { 0 };
        }
        if r < 0 {
            let e = errno();
            if e == libc::ENOSYS
                || e == libc::ENOTSUP
                || e == libc::EINVAL
                || e == libc::EBADF
                || e == libc::EXDEV
                || e == libc::ETXTBSY
                || e == libc::EPERM
            {
                return 0;
            }
            let mut m = quotef(infile);
            m.extend_from_slice(b": ");
            error_line(prog, e, &m);
            return -1;
        }
        some_copied = true;
    }
}

/// next_line_num — increment the fixed-width line counter buffer.
struct LineNum {
    buf: [u8; LINE_COUNTER_BUF_LEN],
    print: usize,
    start: usize,
    end: usize,
}

impl LineNum {
    fn new() -> Self {
        let mut buf = [b' '; LINE_COUNTER_BUF_LEN];
        buf[LINE_COUNTER_BUF_LEN - 3] = b'0';
        buf[LINE_COUNTER_BUF_LEN - 2] = b'\t';
        buf[LINE_COUNTER_BUF_LEN - 1] = 0;
        Self {
            buf,
            print: LINE_COUNTER_BUF_LEN - 8,
            start: LINE_COUNTER_BUF_LEN - 3,
            end: LINE_COUNTER_BUF_LEN - 3,
        }
    }

    fn next(&mut self) {
        let buf_base = 0usize;
        let mut endp = self.end as isize;
        loop {
            let i = endp as usize;
            let old = self.buf[i];
            self.buf[i] = old.wrapping_add(1);
            if old < b'9' {
                return;
            }
            self.buf[i] = b'0';
            endp -= 1;
            if endp < self.start as isize {
                break;
            }
        }
        // endp < start
        if self.start > buf_base {
            self.start -= 1;
            self.buf[self.start] = b'1';
        } else {
            self.buf[0] = b'>';
        }
        if self.start < self.print {
            self.print -= 1;
        }
    }

    /// bytes stpcpy'd by `stpcpy(bpout, line_num_print)` — indices
    /// print..19 (digits + '\t', excluding the NUL at 19).
    fn rendered(&self) -> &[u8] {
        &self.buf[self.print..LINE_COUNTER_BUF_LEN - 1]
    }
}

/// FIONREAD = 0x541B on Linux.
const FIONREAD: libc::c_ulong = 0x541b;

/// The cat() format state machine. `inbuf` has insize+1 bytes with the
/// sentinel managed internally; `outbuf` accumulates pending output.
/// `newlines`/`pending_cr` persist across files like the C statics.
#[allow(clippy::too_many_arguments)]
fn cat_engine(
    fd: i32,
    inbuf: &mut [u8],
    insize: usize,
    outbuf: &mut Vec<u8>,
    outsize: usize,
    show_nonprinting: bool,
    show_tabs: bool,
    number: bool,
    number_nonblank: bool,
    show_ends: bool,
    squeeze_blank: bool,
    infile: &[u8],
    prog: &[u8],
    newlines: &mut i32,
    pending_cr: &mut bool,
    line_num: &mut LineNum,
) -> bool {
    let mut use_fionread = true;
    // bpin/eob as indices; sentinel at inbuf[eob].
    let mut eob = 0usize;
    let mut bpin = 1usize; // bpin > eob → read immediately
    let mut ch: u8;

    loop {
        loop {
            // Write if there are at least OUTSIZE bytes pending.
            if outbuf.len() >= outsize {
                let keep = outbuf.len() % outsize;
                let n = outbuf.len() - keep;
                if full_write(libc::STDOUT_FILENO, &outbuf[..n]) != n {
                    write_error(prog);
                }
                outbuf.drain(..n);
            }

            if bpin > eob {
                // Buffer empty: FIONREAD optimization, then refill.
                let mut input_pending = false;
                if use_fionread {
                    let mut n_to_read: libc::c_int = 0;
                    // SAFETY: ioctl on a valid fd with a valid int*.
                    let r = unsafe { libc::ioctl(fd, FIONREAD, &mut n_to_read) };
                    if r < 0 {
                        let e = errno();
                        if e == libc::EOPNOTSUPP
                            || e == libc::ENOTTY
                            || e == libc::EINVAL
                            || e == libc::ENODEV
                            || e == libc::ENOSYS
                        {
                            use_fionread = false;
                        } else {
                            let mut m = b"cannot do ioctl on ".to_vec();
                            m.extend_from_slice(&quoteaf(infile));
                            error_line(prog, e, &m);
                            return false;
                        }
                    }
                    if n_to_read != 0 {
                        input_pending = true;
                    }
                }
                if !input_pending {
                    write_pending(outbuf, prog);
                }
                match safe_read(fd, &mut inbuf[..insize]) {
                    Err(e) => {
                        let mut m = quotef(infile);
                        m.extend_from_slice(b": ");
                        error_line(prog, e, &m);
                        write_pending(outbuf, prog);
                        return false;
                    }
                    Ok(0) => {
                        write_pending(outbuf, prog);
                        return true;
                    }
                    Ok(n) => {
                        bpin = 0;
                        eob = n;
                        inbuf[eob] = b'\n'; // sentinel
                    }
                }
            } else {
                // It was a real (not a sentinel) newline.
                *newlines += 1;
                if *newlines > 0 {
                    if *newlines >= 2 {
                        *newlines = 2;
                        if squeeze_blank {
                            ch = inbuf[bpin];
                            bpin += 1;
                            // C `continue` re-tests ch=='\n': loop again
                            // for a newline, else fall to char handling.
                            if ch != b'\n' {
                                break;
                            }
                            continue;
                        }
                    }
                    if number && !number_nonblank {
                        line_num.next();
                        outbuf.extend_from_slice(line_num.rendered());
                    }
                }
                if show_ends {
                    if *pending_cr {
                        outbuf.push(b'^');
                        outbuf.push(b'M');
                        *pending_cr = false;
                    }
                    outbuf.push(b'$');
                }
                outbuf.push(b'\n');
            }
            ch = inbuf[bpin];
            bpin += 1;
            if ch != b'\n' {
                break;
            }
        }

        // Here CH cannot contain a newline character.
        if *pending_cr {
            outbuf.push(b'\r');
            *pending_cr = false;
        }

        // Beginning of line + numbering requested?
        if *newlines >= 0 && number {
            line_num.next();
            outbuf.extend_from_slice(line_num.rendered());
        }

        if show_nonprinting {
            loop {
                if ch >= 32 {
                    if ch < 127 {
                        outbuf.push(ch);
                    } else if ch == 127 {
                        outbuf.push(b'^');
                        outbuf.push(b'?');
                    } else {
                        outbuf.push(b'M');
                        outbuf.push(b'-');
                        if ch >= 128 + 32 {
                            if ch < 128 + 127 {
                                outbuf.push(ch - 128);
                            } else {
                                outbuf.push(b'^');
                                outbuf.push(b'?');
                            }
                        } else {
                            outbuf.push(b'^');
                            outbuf.push(ch - 128 + 64);
                        }
                    }
                } else if ch == b'\t' && !show_tabs {
                    outbuf.push(b'\t');
                } else if ch == b'\n' {
                    *newlines = -1;
                    break;
                } else {
                    outbuf.push(b'^');
                    outbuf.push(ch + 64);
                }
                ch = inbuf[bpin];
                bpin += 1;
            }
        } else {
            loop {
                if ch == b'\t' && show_tabs {
                    outbuf.push(b'^');
                    outbuf.push(ch + 64);
                } else if ch != b'\n' {
                    if ch == b'\r' && inbuf[bpin] == b'\n' && show_ends {
                        if bpin == eob {
                            *pending_cr = true;
                        } else {
                            outbuf.push(b'^');
                            outbuf.push(b'M');
                        }
                    } else {
                        outbuf.push(ch);
                    }
                } else {
                    *newlines = -1;
                    break;
                }
                ch = inbuf[bpin];
                bpin += 1;
            }
        }
    }
}

/// Options parsed by the CLI layer.
pub struct CatParams {
    /// argv[0] verbatim — diagnostic prefix
    pub prog: Vec<u8>,
    /// FILE operands; empty means read stdin once
    pub files: Vec<Vec<u8>>,
    /// -n
    pub number: bool,
    /// -b (implies number)
    pub number_nonblank: bool,
    /// -s
    pub squeeze_blank: bool,
    /// -E / -e / -A
    pub show_ends: bool,
    /// -v / -e / -t / -A
    pub show_nonprinting: bool,
    /// -T / -t / -A
    pub show_tabs: bool,
}

/// stat(2) fields needed from fstat, fetched via libc.
struct FStat {
    mode: u32,
    dev: u64,
    ino: u64,
    size: i64,
    blksize: i64,
}

fn fstat_fd(fd: i32) -> Result<FStat, i32> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: st is a valid writable stat buffer.
    let r = unsafe { libc::fstat(fd, &mut st) };
    if r < 0 {
        return Err(errno());
    }
    Ok(FStat {
        mode: st.st_mode,
        dev: st.st_dev,
        ino: st.st_ino,
        size: st.st_size,
        blksize: st.st_blksize,
    })
}

/// The cat.c main() flow. Returns the process exit status.
pub fn cat_run(p: &CatParams) -> i32 {
    let prog = &p.prog;

    // Get device, i-node number, and optimal blocksize of output.
    let out_st = match fstat_fd(libc::STDOUT_FILENO) {
        Ok(s) => s,
        Err(e) => {
            error_line(prog, e, b"standard output");
            std::process::exit(1);
        }
    };
    let outsize = io_blksize(out_st.mode, out_st.blksize);
    let out_dev = out_st.dev;
    let out_ino = out_st.ino;
    let out_isreg = (out_st.mode & libc::S_IFMT) == libc::S_IFREG;

    let format_opts =
        p.number || p.show_ends || p.show_nonprinting || p.show_tabs || p.squeeze_blank;

    // newlines2 / pending_cr / line_buf statics — persist across files.
    let mut newlines: i32 = 0;
    let mut pending_cr = false;
    let mut line_num = LineNum::new();
    let mut ok = true;
    let mut have_read_stdin = false;

    let operands: Vec<&[u8]> = if p.files.is_empty() {
        vec![b"-".as_slice()]
    } else {
        p.files.iter().map(|f| f.as_slice()).collect()
    };

    for infile in operands {
        let reading_stdin = infile == b"-";
        let input_desc: i32;
        if reading_stdin {
            have_read_stdin = true;
            input_desc = libc::STDIN_FILENO;
        } else {
            let cpath = c_str(infile);
            // SAFETY: O_RDONLY open of a valid path.
            let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY) };
            if fd < 0 {
                let mut m = quotef(infile);
                let _ = &mut m;
                error_line(prog, errno(), &quotef(infile));
                ok = false;
                continue;
            }
            input_desc = fd;
        }

        let st = match fstat_fd(input_desc) {
            Ok(s) => s,
            Err(e) => {
                error_line(prog, e, &quotef(infile));
                ok = false;
                if !reading_stdin {
                    unsafe { libc::close(input_desc) };
                }
                continue;
            }
        };

        let mut insize = io_blksize(st.mode, st.blksize);

        // Don't copy a nonempty regular file to itself.
        if out_isreg && st.dev == out_dev && st.ino == out_ino {
            // SAFETY: lseek on a valid fd.
            let cur = unsafe { libc::lseek(input_desc, 0, libc::SEEK_CUR) };
            if cur < st.size {
                let mut m = quotef(infile);
                m.extend_from_slice(b": input file is output file");
                error_line(prog, 0, &m);
                ok = false;
                if !reading_stdin {
                    unsafe { libc::close(input_desc) };
                }
                continue;
            }
        }

        if !format_opts {
            let mut copy_status = 0i32;
            if out_isreg && (st.mode & libc::S_IFMT) == libc::S_IFREG {
                copy_status = copy_cat(input_desc, infile, prog);
            }
            if copy_status != 0 {
                // ok &= 0 < copy_cat_status
                if copy_status < 0 {
                    ok = false;
                }
            } else {
                insize = insize.max(outsize);
                let mut buf = vec![0u8; insize];
                if !simple_cat(input_desc, &mut buf, infile, prog) {
                    ok = false;
                }
            }
        } else {
            // inbuf has insize+1 bytes (sentinel); outbuf capacity
            // outsize-1 + insize*4 + LINE_COUNTER_BUF_LEN.
            let mut inbuf = vec![0u8; insize + 1];
            let mut outbuf: Vec<u8> =
                Vec::with_capacity(outsize - 1 + insize * 4 + LINE_COUNTER_BUF_LEN);
            if !cat_engine(
                input_desc,
                &mut inbuf,
                insize,
                &mut outbuf,
                outsize,
                p.show_nonprinting,
                p.show_tabs,
                p.number,
                p.number_nonblank,
                p.show_ends,
                p.squeeze_blank,
                infile,
                prog,
                &mut newlines,
                &mut pending_cr,
                &mut line_num,
            ) {
                ok = false;
            }
        }

        if !reading_stdin && unsafe { libc::close(input_desc) } < 0 {
            error_line(prog, errno(), &quotef(infile));
            ok = false;
        }
    }

    if pending_cr && full_write(libc::STDOUT_FILENO, b"\r") != 1 {
        write_error(prog);
    }

    if have_read_stdin && unsafe { libc::close(libc::STDIN_FILENO) } < 0 {
        error_line(prog, errno(), b"closing standard input");
        std::process::exit(1);
    }

    if ok {
        0
    } else {
        1
    }
}
