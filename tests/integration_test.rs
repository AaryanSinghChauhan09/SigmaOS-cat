use pretty_assertions::assert_eq;
use sigmaos_cat::{cat_reader, CatOpts};
use std::io::{BufReader, Cursor, Write};

fn run(data: &str, opts: &CatOpts) -> String {
    let mut out = Vec::new();
    let mut line_no = 0;
    let mut prev = false;
    cat_reader(
        BufReader::new(Cursor::new(data.as_bytes())),
        opts,
        &mut out,
        &mut line_no,
        &mut prev,
    )
    .unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn plain_passthrough() {
    let o = CatOpts::default();
    assert_eq!(run("a\nb\n", &o), "a\nb\n");
}

#[test]
fn number_all() {
    let o = CatOpts {
        number: true,
        ..Default::default()
    };
    assert_eq!(run("a\n\nb\n", &o), "     1\ta\n     2\t\n     3\tb\n");
}

#[test]
fn number_nonblank() {
    let o = CatOpts {
        number_nonblank: true,
        ..Default::default()
    };
    assert_eq!(run("a\n\nb\n", &o), "     1\ta\n\n     2\tb\n");
}

#[test]
fn show_ends_and_tabs() {
    let o = CatOpts {
        show_ends: true,
        show_tabs: true,
        ..Default::default()
    };
    assert_eq!(run("a\tb\n", &o), "a^Ib$\n");
}

#[test]
fn squeeze_blank() {
    let o = CatOpts {
        squeeze_blank: true,
        ..Default::default()
    };
    assert_eq!(run("a\n\n\n\nb\n", &o), "a\n\nb\n");
}

#[test]
fn show_nonprinting() {
    let o = CatOpts {
        show_nonprinting: true,
        ..Default::default()
    };
    let mut out = Vec::new();
    let mut line_no = 0;
    let mut prev = false;
    cat_reader(
        BufReader::new(Cursor::new(&b"a\x01\x7f\n"[..])),
        &o,
        &mut out,
        &mut line_no,
        &mut prev,
    )
    .unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "a^A^?\n");
}
