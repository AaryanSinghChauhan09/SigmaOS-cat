use pretty_assertions::assert_eq;
use std::fs;
use std::process::Command;

fn run(exe: &str, args: &[&str], input: Option<&[u8]>) -> (i32, Vec<u8>, Vec<u8>) {
    let mut c = Command::new(exe);
    c.args(args);
    if let Some(data) = input {
        use std::io::Write;
        use std::process::Stdio;
        c.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let out = child.wait_with_output().unwrap();
        return (out.status.code().unwrap_or(-1), out.stdout, out.stderr);
    }
    let out = c.output().unwrap();
    (out.status.code().unwrap_or(-1), out.stdout, out.stderr)
}

fn so() -> String {
    env!("CARGO_BIN_EXE_cat").to_string()
}

#[test]
fn plain_concat() {
    let dir = std::env::temp_dir().join(format!("sigcat-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a"), b"hello\n").unwrap();
    fs::write(dir.join("b"), b"world\n").unwrap();
    let a = dir.join("a").to_str().unwrap().to_string();
    let b = dir.join("b").to_str().unwrap().to_string();
    let (rc, out, _) = run(&so(), &[&a, &b], None);
    assert_eq!(rc, 0);
    assert_eq!(out, b"hello\nworld\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn number_persists_across_files() {
    let dir = std::env::temp_dir().join(format!("sigcat-n-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("a"), b"x\n").unwrap();
    fs::write(dir.join("b"), b"y\n").unwrap();
    let a = dir.join("a").to_str().unwrap().to_string();
    let b = dir.join("b").to_str().unwrap().to_string();
    let (rc, out, _) = run(&so(), &["-n", &a, &b], None);
    assert_eq!(rc, 0);
    assert_eq!(out, b"     1\tx\n     2\ty\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn number_nonblank_skips_empty() {
    let dir = std::env::temp_dir().join(format!("sigcat-b-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("f").to_str().unwrap().to_string();
    fs::write(&f, b"a\n\n\nb\n").unwrap();
    let (rc, out, _) = run(&so(), &["-b", &f], None);
    assert_eq!(rc, 0);
    assert_eq!(out, b"     1\ta\n\n\n     2\tb\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn show_all_expands_control_chars() {
    let dir = std::env::temp_dir().join(format!("sigcat-A-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("f").to_str().unwrap().to_string();
    fs::write(&f, b"a\tb\x01\x7f\n").unwrap();
    let (rc, out, _) = run(&so(), &["-A", &f], None);
    assert_eq!(rc, 0);
    assert_eq!(out, b"a^Ib^A^?$\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn squeeze_blank_collapses_runs() {
    let dir = std::env::temp_dir().join(format!("sigcat-s-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let f = dir.join("f").to_str().unwrap().to_string();
    fs::write(&f, b"a\n\n\n\nb\n").unwrap();
    let (rc, out, _) = run(&so(), &["-s", &f], None);
    assert_eq!(rc, 0);
    assert_eq!(out, b"a\n\nb\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_file_exit_1() {
    let dir = std::env::temp_dir().join(format!("sigcat-m-{}", std::process::id()));
    let missing = dir.join("nope").to_str().unwrap().to_string();
    let (rc, _, err) = run(&so(), &[&missing], None);
    assert_eq!(rc, 1);
    assert!(String::from_utf8_lossy(&err).contains("No such file or directory"));
}

#[test]
fn stdin_dash_operand() {
    let (rc, out, _) = run(&so(), &["-"], Some(b"stdin-data\n"));
    assert_eq!(rc, 0);
    assert_eq!(out, b"stdin-data\n");
}

#[test]
fn binary_differential_matrix() {
    let gn = std::env::temp_dir().join("sigcat-gn");
    let so_dir = std::env::temp_dir().join("sigcat-so");
    for d in [&gn, &so_dir] {
        let _ = fs::remove_dir_all(d);
        fs::create_dir_all(d).unwrap();
    }
    // fixture files shared by both runs (same dir so operands are identical)
    let fix = std::env::temp_dir().join("sigcat-fix");
    let _ = fs::remove_dir_all(&fix);
    fs::create_dir_all(&fix).unwrap();
    fs::write(fix.join("f1"), b"a\n\nb\tc\x01\n\n\n").unwrap();
    fs::write(fix.join("f2"), b"d\re\nf").unwrap();
    fs::write(fix.join("empty"), b"").unwrap();
    fs::write(fix.join("bin"), [0u8, 1, 2, 0x7f, 0xff, b'\n']).unwrap();
    let f1 = fix.join("f1").to_str().unwrap().to_string();
    let f2 = fix.join("f2").to_str().unwrap().to_string();
    let empty = fix.join("empty").to_str().unwrap().to_string();
    let bin = fix.join("bin").to_str().unwrap().to_string();
    let missing = fix.join("missing").to_str().unwrap().to_string();

    #[cfg(unix)]
    {
        let gnu = ["/opt/gnu94/usr/bin/cat", "/usr/bin/cat"]
            .iter()
            .find(|p| std::path::Path::new(p).exists())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "cat".to_string());
        std::os::unix::fs::symlink(&gnu, gn.join("cat")).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_cat"), so_dir.join("cat")).unwrap();
    }
    #[cfg(not(unix))]
    return;

    let cases: Vec<Vec<String>> = vec![
        vec![f1.clone()],
        vec!["-n".into(), f1.clone()],
        vec!["-b".into(), f1.clone()],
        vec!["-s".into(), f1.clone()],
        vec!["-E".into(), f1.clone()],
        vec!["-T".into(), f1.clone()],
        vec!["-v".into(), f1.clone()],
        vec!["-A".into(), f1.clone()],
        vec!["-e".into(), f1.clone()],
        vec!["-t".into(), f1.clone()],
        vec!["-n".into(), f1.clone(), f2.clone()],
        vec!["-b".into(), f1.clone(), f2.clone()],
        vec!["-s".into(), f1.clone(), f2.clone()],
        vec!["-ns".into(), f1.clone()],
        vec!["-bn".into(), f1.clone()],
        vec!["-vvv".into(), f1.clone()],
        vec![empty.clone()],
        vec![bin.clone()],
        vec!["-v".into(), bin.clone()],
        vec!["-A".into(), bin.clone()],
        vec![missing.clone()],
        vec![f1.clone(), missing.clone(), f2.clone()],
        vec!["--number".into(), f1.clone()],
        vec!["--number-nonblank".into(), f1.clone()],
        vec!["--squeeze-blank".into(), f1.clone()],
        vec!["--show-ends".into(), f1.clone()],
        vec!["--show-tabs".into(), f1.clone()],
        vec!["--show-nonprinting".into(), f1.clone()],
        vec!["--show-all".into(), f1.clone()],
        vec!["--help".into()],
        vec!["--version".into()],
        vec!["--bogus".into()],
        vec!["-z".into()],
        vec!["--".into(), f1.clone()],
        vec!["-".into()],
    ];
    for args in cases {
        let argrefs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let input: Option<&[u8]> = if args.len() == 1 && args[0] == "-" {
            Some(b"stdin\n")
        } else {
            None
        };
        let mut gc = Command::new("cat");
        gc.args(&argrefs)
            .env("PATH", format!("{}:/usr/bin", gn.display()));
        let mut sc = Command::new("cat");
        sc.args(&argrefs)
            .env("PATH", format!("{}:/usr/bin", so_dir.display()));
        let (g, s) = if let Some(data) = input {
            use std::io::Write;
            use std::process::Stdio;
            gc.stdin(Stdio::piped());
            sc.stdin(Stdio::piped());
            let mut gp = gc.spawn().unwrap();
            let mut sp = sc.spawn().unwrap();
            gp.stdin.take().unwrap().write_all(data).unwrap();
            sp.stdin.take().unwrap().write_all(data).unwrap();
            let go = gp.wait_with_output().unwrap();
            let so2 = sp.wait_with_output().unwrap();
            (go, so2)
        } else {
            (gc.output().unwrap(), sc.output().unwrap())
        };
        assert_eq!(g.status.code(), s.status.code(), "rc {:?}", args);
        let norm = |b: &[u8]| -> Vec<u8> {
            let mut v = b.to_vec();
            for pat in [
                b"/tmp/sigcat-gn/cat".as_slice(),
                b"/tmp/sigcat-so/cat".as_slice(),
            ] {
                if let Some(i) = v.windows(pat.len()).position(|w| w == pat) {
                    v.splice(i..i + pat.len(), b"cat".iter().copied());
                }
            }
            v
        };
        assert_eq!(norm(&g.stdout), norm(&s.stdout), "stdout {:?}", args);
        assert_eq!(norm(&g.stderr), norm(&s.stderr), "stderr {:?}", args);
    }
    let _ = fs::remove_dir_all(&gn);
    let _ = fs::remove_dir_all(&so_dir);
    let _ = fs::remove_dir_all(&fix);
}
