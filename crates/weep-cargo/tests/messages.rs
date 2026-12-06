//! Compiler messages from real cargo builds, and their fixes applied until
//! the warnings are gone, on files with non-ASCII text, CRLF endings and a
//! BOM.

mod common;

use common::{strings, Fixture};
use weep_cargo::messages::{apply, strip_ansi, Applicability, BuildLog, FixError, Level, Message};

/// The fixture's files as rustc names them: with the platform's separator.
const LIB_RS: &str = if cfg!(windows) {
    "src\\lib.rs"
} else {
    "src/lib.rs"
};
const CRLF_RS: &str = if cfg!(windows) {
    "src\\crlf.rs"
} else {
    "src/crlf.rs"
};

/// `lib.rs` with LF, `crlf.rs` with CRLF and a BOM; warnings with
/// machine-applicable fixes on lines with multi-byte chars.

fn fixture() -> Fixture {
    Fixture::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"msgs\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        ),
        (
            "src/lib.rs",
            "pub mod crlf;\n\npub fn f() -> usize {\n    let s = \"héllo wörld 😀\"; let mut unused_é = 1;\n    s.len()\n}\n",
        ),
        (
            "src/crlf.rs",
            "\u{feff}pub fn g() -> u32 {\r\n    let mut x_é = 2; // é😀\r\n    let mut y = 3;\r\n    y\r\n}\r\n",
        ),
    ])
}

fn check(fx: &Fixture, format: &str) -> BuildLog {
    let out = fx.cargo(&strings(&["check", &format!("--message-format={format}")]));
    let mut log = BuildLog::default();
    for line in out.stdout.lines() {
        log.push(line);
    }
    log
}

#[test]
fn both_formats_parse_alike() {
    let fx = fixture();
    let plain = check(&fx, "json");
    // Force a rebuild so the second format reports too.
    std::fs::write(
        fx.path("src/lib.rs"),
        std::fs::read(fx.path("src/lib.rs")).unwrap(),
    )
    .unwrap();
    let ansi = check(&fx, "json-diagnostic-rendered-ansi");
    assert_eq!(plain.success, Some(true));
    assert_eq!(ansi.success, Some(true));
    assert_eq!(plain.errors, 0);
    assert!(plain.warnings >= 4, "{}", plain.warnings);
    assert_eq!(plain.warnings, ansi.warnings);
    for (p, a) in plain.diagnostics.iter().zip(&ansi.diagnostics) {
        let (p, a) = (&p.diagnostic, &a.diagnostic);
        assert_eq!(p.message, a.message);
        assert_eq!(p.spans, a.spans);
        let rendered = a.rendered.as_deref().unwrap();
        assert!(rendered.contains('\u{1b}'));
        assert_eq!(strip_ansi(rendered), p.rendered.clone().unwrap());
    }

    let unused_mut = plain
        .diagnostics
        .iter()
        .map(|m| &m.diagnostic)
        .find(|d| d.code.as_deref() == Some("unused_mut") && d.spans[0].file_name == LIB_RS)
        .unwrap();
    assert_eq!(unused_mut.level, Level::Warning);
    assert_eq!(unused_mut.title(), "Variable does not need to be mutable");
    let span = unused_mut.primary_span().unwrap();
    // `mut` after "héllo wörld 😀": 1-based char column 34, bytes 4 further.
    assert_eq!((span.line_start, span.column_start), (4, 34));
    let fix = &unused_mut.fixes()[0];
    assert_eq!(fix.applicability, Applicability::MachineApplicable);
    assert_eq!(fix.message, "remove this `mut`");
    assert_eq!(fix.replacements[0].text, "");
    assert_eq!(unused_mut.machine_applicable_fixes().len(), 1);

    let grouped = plain.grouped();
    assert_eq!(grouped.len(), 1);
    let files: Vec<&str> = grouped[0].1.iter().map(|(f, _)| *f).collect();
    assert!(
        files.contains(&LIB_RS) && files.contains(&CRLF_RS),
        "{files:?}"
    );
}

#[test]
fn machine_applicable_fixes_clear_the_warnings() {
    let fx = fixture();
    let root = fx.root();
    let crlf_before = std::fs::read_to_string(fx.path("src/crlf.rs")).unwrap();
    let mut applied = 0;
    loop {
        let log = check(&fx, "json-diagnostic-rendered-ansi");
        assert_eq!(log.success, Some(true));
        // The first fix of each round (they may overlap one another; the
        // next build reports what is left).
        let Some(fix) = log
            .diagnostics
            .iter()
            .flat_map(|m| m.diagnostic.machine_applicable_fixes())
            .next()
        else {
            assert_eq!(log.warnings, 0, "{:?}", log.diagnostics);
            break;
        };
        // On an open document's text (LF, BOM gone) the fix lands on the
        // same chars as on the file, but for the BOM.
        let file = fix.files()[0].to_string();
        let disk = std::fs::read_to_string(root.join(&file)).unwrap();
        let buffer = disk
            .replace("\r\n", "\n")
            .trim_start_matches('\u{feff}')
            .to_string();
        let in_buffer = apply(&buffer, &fix.changes_in(&file, &buffer).unwrap());

        let written = fix.apply_to_files(&root).unwrap();
        assert_eq!(written, [root.join(&file)]);
        let after = std::fs::read_to_string(root.join(&file)).unwrap();
        assert_eq!(
            after.replace("\r\n", "\n").trim_start_matches('\u{feff}'),
            in_buffer
        );
        applied += 1;
        assert!(applied < 20, "fixes do not converge");
    }
    assert!(applied >= 3, "{applied}");
    let lib = std::fs::read_to_string(fx.path("src/lib.rs")).unwrap();
    assert!(lib.contains("let _unused_é = 1;"), "{lib}");
    let crlf = std::fs::read_to_string(fx.path("src/crlf.rs")).unwrap();
    // CRLF and the BOM survive; only the fixed words changed.
    assert!(crlf.starts_with('\u{feff}'));
    assert_eq!(
        crlf.matches("\r\n").count(),
        crlf_before.matches("\r\n").count()
    );
    assert!(crlf.contains("let _x_é = 2; // é😀\r\n"), "{crlf:?}");
    assert!(crlf.contains("let y = 3;\r\n"), "{crlf:?}");
}

#[test]
fn a_fix_on_a_file_changed_since_is_refused() {
    let fx = fixture();
    let log = check(&fx, "json");
    let fix = log
        .diagnostics
        .iter()
        .flat_map(|m| m.diagnostic.machine_applicable_fixes())
        .find(|f| f.files() == [LIB_RS])
        .unwrap();
    let path = fx.path("src/lib.rs");
    let text = std::fs::read_to_string(&path).unwrap();
    // A line above, edited: the lines rustc read moved.
    std::fs::write(&path, format!("// new\n{text}")).unwrap();
    let err = fix.apply_to_files(&fx.root()).unwrap_err();
    assert!(matches!(err, FixError::Stale { line: 4, .. }), "{err:?}");
    assert!(err
        .to_string()
        .contains(&format!("{LIB_RS} changed at line 4")));
    // The same line with other text.
    let edited = text.replace("unused_é = 1", "unused_é = 22");
    std::fs::write(&path, &edited).unwrap();
    assert!(fix.apply_to_files(&fx.root()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    // Same lines, but the bytes before them changed in length: the byte
    // offsets no longer agree.
    let shifted = text.replacen("pub mod crlf;", "pub mod crlf; ", 1);
    std::fs::write(&path, &shifted).unwrap();
    assert!(fix.changes_in(LIB_RS, &shifted).is_ok());
    assert!(fix.apply_to_files(&fx.root()).is_err());
    // A file that is gone.
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(
        fix.apply_to_files(&fx.root()),
        Err(FixError::Io(_))
    ));
}

#[test]
fn an_error_build_reports_errors_and_artifacts() {
    let fx = Fixture::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"bad\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        ),
        ("src/main.rs", "fn main() {\n    let x: u32 = \"no\";\n}\n"),
    ]);
    let out = fx.cargo(&strings(&[
        "build",
        "--message-format=json-diagnostic-rendered-ansi",
    ]));
    assert!(!out.success);
    let mut log = BuildLog::default();
    let mut kinds = Vec::new();
    for line in out.stdout.lines() {
        kinds.push(match log.push(line) {
            Message::Compiler(_) => "compiler",
            Message::Finished { .. } => "finished",
            Message::Artifact(_) => "artifact",
            _ => "other",
        });
    }
    assert_eq!(log.success, Some(false));
    assert_eq!(log.errors, 1);
    assert_eq!(kinds.last(), Some(&"finished"));
    let d = &log.diagnostics[0].diagnostic;
    assert_eq!(d.code.as_deref(), Some("E0308"));
    assert!(d.level.is_error());
    assert_eq!(log.diagnostics[0].target_name, "bad");
}
