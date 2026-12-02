//! Step filters: LLDB's `target.process.thread.step-avoid-regexp`. A step
//! into a function whose name the regex matches steps on out of it, back
//! to code that does not match; this holds for inlined frames too (checked
//! with lldb-dap 21.1.8: a step into `cell.borrow_mut()` lands on the next
//! line, not in the inlined `Cell::replace`). LLDB's default is `^std::`,
//! which lets a step into `Vec::push` (`alloc::`) or `RefCell` (`core::`)
//! code. Set and cleared through the command channel
//! ([`crate::Client::set_step_filter`]), so the app can switch it during a
//! session.
//!
//! LLDB names Rust functions three ways, and the regex takes all three: a
//! path (`alloc::vec::Vec<T>::push`, also what `breakpoint` prints), the
//! same with the legacy mangling's escapes left in when LLDB demangles only
//! partly (`alloc::vec::Vec$LT$T$C$A$GT$::push::h…`, `_$LT$alloc..string..
//! String$u20$as$u20$core..convert..From$LT$…`), and impl paths that start
//! with the self type (`<str>::as_bytes`, `<alloc::string::String as
//! core::convert::From<&str>>::from`).

/// The standard library's crates: what "Don't step into stdlib" names.
pub const STD_CRATES: &[&str] = &["std", "core", "alloc"];

/// The regex that keeps steps out of `crates` (crate names as in paths;
/// a `-` is read as `_`, other characters a crate name cannot hold are
/// dropped). It matches:
///
/// - a function in one of the crates, or a method of one of their types,
///   whatever wraps it: `alloc::vec::…`, `<alloc::string::String as …`,
///   `_$LT$alloc..string..String…`;
/// - a blanket impl of one of their traits, whose self type is a lone
///   generic parameter: `<I as core::iter::IntoIterator>::into_iter`
///   (a user type implementing a std trait is a path, `<app::Point as
///   core::fmt::Display>`, so it stays steppable);
/// - with `core` among the crates, the methods of primitive types, which
///   core defines: `<str>::as_bytes`, `<[T]>::iter`, `<u32>::max`.
///
/// `None` without crates.
pub fn step_avoid_regex(crates: &[&str]) -> Option<String> {
    let names: Vec<String> = crates
        .iter()
        .map(|c| {
            c.chars()
                .map(|ch| if ch == '-' { '_' } else { ch })
                .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect::<String>()
        })
        .filter(|c| !c.is_empty())
        .collect();
    if names.is_empty() {
        return None;
    }
    let crates = format!("({})", names.join("|"));
    // `<` or its legacy escape, any number of times.
    let open = r"(<|_\$LT\$|\$LT\$)";
    // `::` or its legacy form between path segments.
    let sep = r"(::|\.\.)";
    // A space or its legacy escape.
    let space = r"( |\$u20\$)";
    let mut alternatives = vec![
        format!("^{open}*{crates}{sep}"),
        format!("^{open}[A-Za-z_][A-Za-z0-9_]*{space}as{space}{crates}{sep}"),
    ];
    if names.iter().any(|c| c == "core") {
        // `&`, `*`, `[`, `(` (escaped: `$RF$`, `$BP$`, `$u5b$`, `$LP$`) or a
        // primitive's name, closed by `>` or a space.
        alternatives.push(format!(
            r"^{open}(&|\$RF\$|\*|\$BP\$|\[|\$u5b\$|\(|\$LP\$|(str|bool|char|[iuf](8|16|32|64|128|size))(>|\$GT\$|{space}))"
        ));
    }
    Some(alternatives.join("|"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny matcher for the regex's shapes is out of reach without a
    /// regex crate; the lldb tests check it against LLDB itself. Here: the
    /// text that goes to LLDB.
    #[test]
    fn the_regex_names_the_crates() {
        let re = step_avoid_regex(STD_CRATES).unwrap();
        assert!(re.starts_with(r"^(<|_\$LT\$|\$LT\$)*(std|core|alloc)(::|\.\.)|"));
        assert!(re.contains(r"as( |\$u20\$)(std|core|alloc)(::|\.\.)"));
        assert!(re.contains("str|bool|char"));
        // No quotes: `settings set` takes the rest of the line as the
        // value, quotes included (a quoted regex never matches).
        assert!(!re.contains('\''));
        assert!(!re.contains('"'));

        let deps = step_avoid_regex(&["serde", "serde-json", "bad name!"]).unwrap();
        assert!(deps.contains("(serde|serde_json|badname)"));
        // Without core, no primitive types.
        assert!(!deps.contains("str|bool"));
        assert_eq!(step_avoid_regex(&[]), None);
        assert_eq!(step_avoid_regex(&["!"]), None);
    }
}
