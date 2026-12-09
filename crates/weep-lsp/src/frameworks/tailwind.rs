//! Tailwind CSS (the Tailwind lane's; `docs/web/frameworks.md`):
//! `@tailwindcss/language-server` on a project of version 4 with nothing
//! installed (`@import "tailwindcss"` alone: the server's own Tailwind).
//!
//! Needs `tailwindcss-language-server` in `WEEP_TEST_NODE_MODULES` or on
//! `PATH` (`nix-shell -p tailwindcss-language-server`); skipped without.

use super::*;

const PAGE: &str = "<div class=\"bg-red-\"></div>\n";

#[test]
fn the_tailwind_server_completes_a_class() {
    let Some(server) = program("tailwindcss-language-server") else {
        eprintln!("skipped: no tailwindcss-language-server");
        return;
    };
    let (_dir, root) = project(&[
        ("app.css", "@import \"tailwindcss\";\n"),
        ("index.html", PAGE),
    ]);
    let mut h = start("tailwind", server, &root);
    let uri = open(&mut h, &root.join("index.html"), PAGE);
    let labels = labels(&mut h, &uri, after(PAGE, "bg-red-"), 60);
    assert!(
        labels.iter().any(|l| l == "bg-red-500"),
        "{} labels",
        labels.len()
    );
}
