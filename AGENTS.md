# AGENTS.md — SigmaOS-cat

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Rules

- No unsafe code (`#![forbid(unsafe_code)]`).
- No hardcoded secrets — env vars or secret manager only.
- GPL-3.0-or-later. SigmaOS identity only; no upstream project references.
- Single `main` branch; feature branches only for work needing tests.
- Tests follow AAA pattern.
- Component manifest: `COMPONENT.toml`. Interconnect: `tools-sigmaos.sh`.
- NO DEMO & NO STUB — real working code only.
- Fidelity target: byte-identical observable behaviour vs the reference
  tool where applicable.

## Component notes

- cat(1)-compatible file concatenation
- Faithful port of GNU coreutils cat.c: getopt_long "benstuvAET"
  (permuting, unique-prefix long options), the cat() format state
  machine (persistent line-number buffer across files, squeeze-blank
  retest semantics, pending-CR flush, M-/^ nonprinting notation),
  simple_cat buffered copy, copy_cat via copy_file_range with the GNU
  fallback errno set (ENOSYS/ENOTSUP/EINVAL/EBADF/EXDEV/ETXTBSY/EPERM),
  io_blksize blocksize selection, same-dev+ino self-copy guard, and
  verbatim argv[0] diagnostics with GNU-exact help/version
  (UTF-8-locale-aware author name, translation-note splice).
- Differential contract: stdout/stderr/exit byte-identical to GNU
  cat 9.4 across option matrix, binary bytes, CR/LF edge cases,
  cross-file numbering, stdin "-" operands, and /dev/full write
  errors.
- `unsafe` is confined to FFI blocks in `src/lib.rs` (open/fstat/
  close/lseek/ioctl/fcntl, read/write, copy_file_range); `src/main.rs`
  stays `#![forbid(unsafe_code)]`.

## Repository Skill

- Read `.agents/skills/sigmaos-cat-maintenance/SKILL.md` before changing code, tests, manifests, or documentation.
- Also load `~/.agents/skills/sigmaos-universal-component-maintenance/SKILL.md` (universal rules for all SigmaOS repos).
- Also load `~/.agents/skills/sigmaos-engineering-principles-extended/SKILL.md` (domain-specific rules).
- Also load `.agents/skills/sigmaos-debian-mint-parity/SKILL.md`, `.agents/skills/sigmaos-testing-and-verification/SKILL.md`, and `.agents/skills/sigmaos-docs-wiki-and-security/SKILL.md`.
