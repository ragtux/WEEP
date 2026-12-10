//! M11: a language server that is not on this machine (rule 4 of
//! admission, `docs/roadmap.md`). WEEP downloads nothing unasked: it says
//! once what it looked for and where, with the line that installs it, in a
//! notification, Fleet's form for a server that did not start. Where the
//! row names a package manager that can install into a folder
//! (`weep_lang::Install::into_folder`) and that manager is on `PATH`, the
//! notification has a link that runs it into WEEP's own folder
//! (`servers/<id>` in WEEP's config folder), only on that click, once per
//! server, and nothing is ever updated there. The server then starts for
//! the files already open.
//!
//! The words are WEEP's own, estimates all (`docs/fleet-probe.md`, "M11").
//!
//! The web pack (`docs/web/markup.md`): a row may be optional
//! (`weep_lang::Server::optional`: the HTML, CSS and JSON servers, whose
//! files sit in projects of every language and are read well without).
//! Such a server that is missing is no error: the lightning stays as it
//! is, the notification is information, and it is shown once on this
//! machine for its package (a line in `servers/missing-said` in WEEP's
//! config folder), again only after Smart Mode was turned on by hand. So a
//! Rust user who opens one `.json` file is told once, ever, that a JSON
//! server could be had, and never while no such file is opened.

use super::*;
use weep_lsp::servers::Missing;

/// The notification's text: what was looked for and where, then the line
/// that installs it.
pub(super) fn missing_text(missing: &Missing) -> String {
    let mut text = missing.summary();
    if let Some(install) = &missing.server.install {
        text.push_str(&format!("\nInstall it with: {}", install.line));
    }
    text
}

/// The link's words, when WEEP can run the install into its own folder.
pub(super) const INSTALL_LINK: &str = "Install into WEEP's folder";

/// What an install that failed says: the command's last lines.
pub(super) fn failure_text(program: &str, status: Option<i32>, output: &str) -> String {
    let lines: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    let last = lines[lines.len().saturating_sub(4)..].join("\n");
    let how = match status {
        Some(code) => format!("{program} exited with code {code}"),
        None => format!("{program} did not finish"),
    };
    if last.is_empty() {
        how
    } else {
        format!("{how}\n{last}")
    }
}

/// The file that holds what was said of missing optional servers, a line
/// per package folder.
const SAID_FILE: &str = "missing-said";

/// Whether a missing optional server of the package folder `key` was said
/// before on this machine; it is written down as said now. `own` is WEEP's
/// servers folder. A folder that cannot be written says it every session.
pub(super) fn said_before(own: &Path, key: &str) -> bool {
    let file = own.join(SAID_FILE);
    let said = std::fs::read_to_string(&file).unwrap_or_default();
    if said.lines().any(|line| line == key) {
        return true;
    }
    let _ =
        std::fs::create_dir_all(own).and_then(|()| std::fs::write(&file, format!("{said}{key}\n")));
    false
}

/// Forgets what was said (Smart Mode turned on by hand).
pub(super) fn forget_said() {
    if let Some(own) = servers_dir() {
        let _ = std::fs::remove_file(own.join(SAID_FILE));
    }
}

impl Workspace {
    /// A server that is not on this machine: said once, and not looked for
    /// again until the mode is toggled or it is installed from the link.
    pub(super) fn server_missing(
        &mut self,
        missing: Missing,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let row = missing.server;
        let text = missing_text(&missing);
        eprintln!("weep: Smart Mode: {text}");
        let level = if row.optional {
            self.smart.absent.insert((row.id, root));
            let said = servers_dir().is_none_or(|own| said_before(&own, row.install_folder()));
            if said {
                return;
            }
            Level::Info
        } else {
            self.smart
                .failed
                .insert((row.id, root), "not installed".into());
            Level::Error
        };
        let offer = servers_dir()
            .and_then(|own| weep_lsp::servers::install_command(row, &own))
            .is_some();
        if !offer {
            self.notify(level, "Smart Mode", Some(text), cx);
            return;
        }
        let weak = cx.weak_entity();
        let install: crate::notifications::LinkFn = Rc::new(move |_, cx| {
            let _ = weak.update(cx, |this, cx| this.install_server(row, cx));
        });
        self.notifications.update(cx, |n, cx| {
            let link = (INSTALL_LINK.into(), install);
            n.push_linked(level, "Smart Mode", Some(text), link, cx)
        });
    }

    /// The link's click: the row's package manager installs the server
    /// into WEEP's own folder, off the main thread; then it is started for
    /// the open files.
    fn install_server(&mut self, row: &'static weep_lang::Server, cx: &mut Context<Self>) {
        let Some(own) = servers_dir() else { return };
        let Some((program, args)) = weep_lsp::servers::install_command(row, &own) else {
            return;
        };
        if !self.smart.installing.insert(row.id) {
            return;
        }
        let name = row.name;
        self.notify(Level::Info, format!("Installing {name}..."), None, cx);
        let folder = weep_lsp::servers::own_folder(&own, row);
        cx.spawn(async move |this, cx| {
            let shown = program.display().to_string();
            let done = cx
                .background_spawn(async move {
                    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                    let mut command = std::process::Command::new(&program);
                    command.args(&args).stdin(std::process::Stdio::null());
                    command.output().map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.smart.installing.remove(row.id);
                match done {
                    Ok(output) if output.status.success() => {
                        this.notify(Level::Success, format!("Installed {name}"), None, cx);
                        // Looked for again, and started for the open files:
                        // every server the install brought (the web pack's
                        // three come in ESLint's package).
                        let brought = |id: &str| {
                            weep_lang::server(id)
                                .is_some_and(|other| other.install_folder() == row.install_folder())
                        };
                        this.smart.failed.retain(|(id, _), _| !brought(id));
                        this.smart.absent.retain(|(id, _)| !brought(id));
                        if this.smart.enabled {
                            for doc in this.documents.clone() {
                                this.smart_document_opened(&doc, cx);
                            }
                            this.smart_refresh_editors(cx);
                        }
                    }
                    Ok(output) => {
                        let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
                        text.push_str(&String::from_utf8_lossy(&output.stdout));
                        let text = failure_text(&shown, output.status.code(), &text);
                        this.notify_error(&format!("{name} was not installed"), text, cx);
                    }
                    Err(e) => {
                        let text = format!("{shown}: {e}");
                        this.notify_error(&format!("{name} was not installed"), text, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_server_says_where_it_was_looked_for_and_how_to_get_it() {
        let missing = Missing {
            server: weep_lang::server("eslint").unwrap(),
            programs: vec!["vscode-eslint-language-server"],
            places: vec![
                weep_lsp::servers::IN_PROJECT,
                weep_lsp::servers::IN_OWN_FOLDER,
                weep_lsp::servers::ON_PATH,
            ],
        };
        assert_eq!(
            missing_text(&missing),
            "ESLint was not found: no vscode-eslint-language-server in the project's \
             node_modules/.bin, in WEEP's servers folder or on PATH\n\
             Install it with: npm install -g vscode-langservers-extracted"
        );
    }

    #[test]
    fn a_missing_optional_server_is_said_once_on_a_machine() {
        let dir = std::env::temp_dir().join(format!("weep-missing-said-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let own = dir.join("servers");
        // The three markup servers are one package: said once for all.
        let key = weep_lang::server("json").unwrap().install_folder();
        assert_eq!(key, weep_lang::server("html").unwrap().install_folder());
        assert!(!said_before(&own, key));
        assert!(said_before(&own, key));
        assert!(said_before(
            &own,
            weep_lang::server("css").unwrap().install_folder()
        ));
        // Another package's is its own matter.
        assert!(!said_before(&own, "other"));
        assert!(said_before(&own, "other") && said_before(&own, key));
        assert_eq!(
            std::fs::read_to_string(own.join(SAID_FILE)).unwrap(),
            format!("{key}\nother\n")
        );
        let _ = std::fs::remove_dir_all(&dir);
        // The three are optional, Tailwind's (it only joins other
        // languages' files) and clangd; the type server and the linter are not.
        for (id, optional) in [
            ("clangd", true),
            ("json", true),
            ("css", true),
            ("tailwind", true),
            ("typescript", false),
        ] {
            assert_eq!(weep_lang::server(id).unwrap().optional, optional, "{id}");
        }
    }

    #[test]
    fn a_failed_install_shows_the_commands_last_lines() {
        let output = "npm error code E404\n\nnpm error 404 Not Found\nnpm error a\nnpm error b\nnpm error c\n";
        assert_eq!(
            failure_text("npm", Some(1), output),
            "npm exited with code 1\nnpm error 404 Not Found\nnpm error a\nnpm error b\nnpm error c"
        );
        assert_eq!(failure_text("npm", None, " \n"), "npm did not finish");
    }
}
