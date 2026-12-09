//! A source file's run icons (M7): the language server's runnables
//! (`weep_lsp::runnables`) as the rows they are drawn on and as the run
//! configurations they start. A configuration is made in memory, never
//! written to `.fleet/run.json`. The gutter, the menu and the clicks are
//! the run.json icons' own (`editor.rs`, `workspace/runs.rs`);
//! `workspace/smart/runnables.rs` asks the server.
//!
//! The web pack: where no server names a file's tests, the syntax tree
//! does (`weep_syntax::testcalls`), and the test runner that claims the
//! file (`weep_run::testing::Runner::claims_source`, by the language
//! table's order) makes the rows ([`source_owner`], [`source_rows`],
//! [`RunIcons::from_source`]). `workspace/test_icons.rs` keeps them up.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use weep_lsp::edits::LineIndex;
use weep_lsp::runnables::{Runnable, RunnableCommand};
use weep_lsp::Encoding;
use weep_run::testing::{Runner, SourceFile, SourceTest, SourceTitle};
use weep_run::RunConfig;
use weep_syntax::testcalls::{titles, TestCall};
use weep_text::{Buffer, Edit};

/// What holds an icon to its row while the text changes, in char offsets.
#[derive(Clone, Debug, PartialEq)]
enum Anchor {
    /// The function's or module's name. An edit that touches it hides the
    /// icon until the server answers again: its filter names what was.
    Name(Range<usize>),
    /// The start of a runnable without a name of its own (a whole file, a
    /// doctest); deleting the char there hides the icon.
    Start(usize),
}

impl Anchor {
    /// Where it is after `edits`, unless one of them took it.
    fn moved(&self, edits: &[Edit]) -> Option<usize> {
        match self {
            Anchor::Name(name) => {
                let mut name = name.clone();
                for e in edits {
                    if e.offset <= name.end && e.offset + e.old_len >= name.start {
                        return None;
                    }
                    name = e.adjust(name.start)..e.adjust(name.end);
                }
                Some(name.start)
            }
            Anchor::Start(start) => {
                let mut at = *start;
                for e in edits {
                    if (e.offset..e.offset + e.old_len).contains(&at) {
                        return None;
                    }
                    // Text put right before it moves it, except at the
                    // file's start, where a whole file's stays.
                    at = if e.offset == at && at > 0 {
                        at + e.new_len
                    } else {
                        e.adjust(at)
                    };
                }
                Some(at)
            }
        }
    }
}

/// A configuration a run icon starts, and whether WEEP can debug it.
#[derive(Clone, Debug, PartialEq)]
pub struct Generated {
    pub config: RunConfig,
    pub debug: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Icon {
    anchor: Anchor,
    /// The lower wins a row several icons share (`rank`).
    rank: usize,
    generated: Generated,
}

/// The run icons of the file at `path`, for its text at `version`.
#[derive(Clone, Debug, PartialEq)]
pub struct RunIcons {
    path: PathBuf,
    version: u64,
    icons: Vec<Icon>,
}

impl RunIcons {
    /// `found`'s icons in the file at `path`, whose `text` the server has
    /// as buffer `version`. A runnable of no file or of another is left out.
    pub fn new(
        path: &Path,
        version: u64,
        text: &str,
        found: &[Runnable],
        encoding: Encoding,
    ) -> RunIcons {
        let index = LineIndex::new(text);
        let icons = found
            .iter()
            .filter_map(|runnable| {
                let location = runnable.location.as_ref()?;
                if weep_lsp::path(&location.uri)? != path {
                    return None;
                }
                let range = index.range(location.range, encoding);
                let one_line = location.range.start.line == location.range.end.line;
                let anchor = if one_line && !range.is_empty() {
                    Anchor::Name(range)
                } else {
                    Anchor::Start(range.start)
                };
                Some(Icon {
                    anchor,
                    rank: rank(&runnable.label),
                    generated: generated(runnable, path),
                })
            })
            .collect();
        RunIcons {
            path: path.to_path_buf(),
            version,
            icons,
        }
    }

    /// The icons of tests the syntax tree found in the file at `path`,
    /// whose text is buffer `version`: each on the chars of its function's
    /// name, a test before the group that starts on its row.
    pub fn from_source(
        path: &Path,
        version: u64,
        rows: Vec<(Range<usize>, bool, Generated)>,
    ) -> RunIcons {
        let icons = rows
            .into_iter()
            .map(|(name, group, generated)| Icon {
                anchor: Anchor::Name(name),
                rank: usize::from(group),
                generated,
            })
            .collect();
        RunIcons {
            path: path.to_path_buf(),
            version,
            icons,
        }
    }

    /// The icons of places in the file's own text (the web pack: a build
    /// tool's manifest names what it starts, `weep_cargo::build::Place`;
    /// a `package.json`'s scripts): each on the row of its name, which it
    /// follows through edits as a runnable's does, and gone once an edit
    /// touches the name, until the text is read again. No server is
    /// asked.
    pub fn of_places(
        path: &Path,
        version: u64,
        places: Vec<(Range<usize>, Generated)>,
    ) -> RunIcons {
        RunIcons {
            path: path.to_path_buf(),
            version,
            icons: places
                .into_iter()
                .map(|(name, generated)| Icon {
                    anchor: if name.is_empty() {
                        Anchor::Start(name.start)
                    } else {
                        Anchor::Name(name)
                    },
                    rank: 0,
                    generated,
                })
                .collect(),
        }
    }

    /// The rows with an icon in `buffer`, the current text of the file at
    /// `path`, each with its icon's index; none for a file that has moved,
    /// or once the edit log no longer reaches back to the icons' text.
    pub fn rows(&self, path: Option<&Path>, buffer: &Buffer) -> Vec<(usize, usize)> {
        if path != Some(self.path.as_path()) {
            return Vec::new();
        }
        let Some(edits) = buffer.edits_since(self.version) else {
            return Vec::new();
        };
        let len = buffer.len_chars();
        let mut rows: Vec<(usize, usize)> = self
            .icons
            .iter()
            .enumerate()
            .filter_map(|(ix, icon)| {
                let at = icon.anchor.moved(&edits)?.min(len);
                Some((buffer.offset_to_point(at).row, ix))
            })
            .collect();
        rows.sort_by_key(|(row, ix)| (*row, self.icons[*ix].rank, *ix));
        rows.dedup_by_key(|(row, _)| *row);
        rows
    }

    /// What icon `ix` starts.
    pub fn get(&self, ix: usize) -> Option<&Generated> {
        self.icons.get(ix).map(|icon| &icon.generated)
    }
}

/// A manifest's places (`weep_cargo::build::Place`) as
/// [`RunIcons::of_places`] takes them: each name's chars with the
/// in-memory configuration it starts. A row that is no configuration is
/// left out. Debugged only where the build tool says the row launches
/// what it runs and WEEP has an adapter for its type.
pub fn place_icons(places: Vec<weep_cargo::build::Place>) -> Vec<(Range<usize>, Generated)> {
    places
        .into_iter()
        .filter_map(|place| {
            let config: RunConfig = serde_json::from_value(place.launch.row).ok()?;
            let debug = place.launch.debug && crate::pack::debuggable(&config.kind);
            Some((place.name, Generated { config, debug }))
        })
        .collect()
}

/// Which of several runnables on one row gets its icon, the lowest: the
/// program before its tests, a test before its module (estimate: Fleet's
/// choice is unprobed). By rust-analyzer's labels.
fn rank(label: &str) -> usize {
    const ORDER: [&str; 5] = ["run", "test", "bench", "doctest", "test-mod"];
    let word = label.split_whitespace().next().unwrap_or("");
    ORDER.iter().position(|w| *w == word).unwrap_or(ORDER.len())
}

/// The configuration's name: the server's label ("run debuggee", as Fleet
/// names its own; the other labels are an estimate). A whole file's tests
/// ("test-mod ") get the file's name, which tells their tabs apart.
fn name(label: &str, path: &Path) -> String {
    let label = label.trim();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    match label {
        "" => format!("run {stem}"),
        "test-mod" => format!("test-mod {stem}"),
        _ => label.to_string(),
    }
}

/// The configuration a runnable of the file at `path` runs as. Every
/// argument stays one; only `rust-analyzer.runnables.command`, which is
/// text ("wrapper cargo"), is split into words. Only cargo's own rows can
/// be debugged, those that leave their one executable to launch: what
/// another program builds or runs is unknown.
pub fn generated(runnable: &Runnable, path: &Path) -> Generated {
    let mut config = RunConfig {
        name: name(&runnable.label, path),
        kind: "command".into(),
        program: None,
        args: Vec::new(),
        cargo_args: Vec::new(),
        working_dir: runnable.cwd.clone(),
        environment: BTreeMap::from_iter(runnable.environment.iter().cloned()),
        environment_file: None,
        depends_on: Vec::new(),
        allow_parallel_run: false,
        rest: Default::default(),
        line: None,
    };
    let mut debug = false;
    match &runnable.command {
        RunnableCommand::Shell { program, args } => {
            config.program = Some(program.clone());
            config.args = args.clone();
        }
        RunnableCommand::Cargo {
            cargo_args,
            executable_args,
            override_cargo,
        } => {
            let mut args = cargo_args.clone();
            // rust-analyzer runs a bench's own `main` (`harness = false`)
            // with `cargo run --bench`, which cargo does not take.
            if args.first().is_some_and(|a| a == "run") && args.iter().any(|a| a == "--bench") {
                args[0] = "bench".into();
            }
            if !executable_args.is_empty() {
                args.push("--".into());
                args.extend(executable_args.iter().cloned());
            }
            let mut words = override_cargo.iter().flat_map(|c| c.split_whitespace());
            match words.next() {
                Some(program) => {
                    config.program = Some(program.to_string());
                    config.args = words.map(str::to_string).chain(args).collect();
                }
                None => {
                    config.kind = "cargo".into();
                    debug = weep_run::cargo::debugs_its_target(&args);
                    config.cargo_args = args;
                }
            }
        }
    }
    Generated { config, debug }
}

/// The test runner whose tests a source file's are, with the folder of
/// the file's project.
#[derive(Clone, Debug)]
pub struct SourceOwner {
    pub runner: &'static Runner,
    pub dir: PathBuf,
}

/// The first of `runners` (a language's, in its row's order) that claims
/// the tests in `file`. Reads the project's files.
pub fn source_owner(
    runners: impl IntoIterator<Item = &'static Runner>,
    file: &SourceFile,
) -> Option<SourceOwner> {
    runners.into_iter().find_map(|runner| {
        let dir = (runner.claims_source)(file)?;
        Some(SourceOwner { runner, dir })
    })
}

/// The test calls of a file as `owner`'s rows: each with the chars of its
/// function's name in `buffer` (the text the calls were read from) and
/// whether it is a group. A row can be debugged where its type can.
pub fn source_rows(
    owner: &SourceOwner,
    file: &SourceFile,
    calls: &[TestCall],
    buffer: &Buffer,
) -> Vec<(Range<usize>, bool, Generated)> {
    let tests: Vec<SourceTest> = (0..calls.len())
        .map(|ix| SourceTest {
            group: calls[ix].group,
            titles: titles(calls, ix)
                .into_iter()
                .map(|(text, pattern)| SourceTitle {
                    text: text.to_string(),
                    pattern: pattern.map(str::to_string),
                })
                .collect(),
        })
        .collect();
    let configs = (owner.runner.from_source)(file, &owner.dir, &tests);
    calls
        .iter()
        .zip(configs)
        .filter_map(|(call, config)| {
            let config = config?;
            let name = buffer.byte_to_char(call.name_range.start)
                ..buffer.byte_to_char(call.name_range.end);
            // The runners' types are the web languages', debugged as the
            // row's command line under js-debug (`js_debug::start`).
            let debug = crate::run_popup::debuggable(&config.kind);
            Some((name, call.group, Generated { config, debug }))
        })
        .collect()
}

/// The last request about each file, so that only its answer is shown: an
/// older one may come late, from before an edit or from before the
/// server's workspace had loaded. The numbers never start again, so a file
/// closed and opened again is not given an answer from before.
#[derive(Default)]
pub struct Requests {
    next: u64,
    last: HashMap<PathBuf, u64>,
}

impl Requests {
    /// A new request about `path`, which every earlier one gives way to.
    pub fn begin(&mut self, path: &Path) -> u64 {
        self.next += 1;
        self.last.insert(path.to_path_buf(), self.next);
        self.next
    }

    pub fn is_last(&self, path: &Path, number: u64) -> bool {
        self.last.get(path) == Some(&number)
    }

    /// The file closed: no request about it counts.
    pub fn forget(&mut self, path: &Path) {
        self.last.remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use weep_lsp::lsp_types::{Location, Position, Range as LspRange};
    use weep_text::Cursor;

    const TEXT: &str = "fn main() {}\n\n#[test]\nfn adds() {}\n";

    /// The platform's own absolute path: a file URI needs one.
    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn cargo(label: &str, cargo_args: &[&str], executable_args: &[&str]) -> Runnable {
        Runnable {
            label: label.into(),
            location: None,
            cwd: Some("/w".into()),
            environment: vec![("A".into(), "1".into())],
            command: RunnableCommand::Cargo {
                cargo_args: strings(cargo_args),
                executable_args: strings(executable_args),
                override_cargo: None,
            },
        }
    }

    /// A runnable of `path` whose name spans these (line, column)s.
    fn at(path: &Path, label: &str, start: (u32, u32), end: (u32, u32)) -> Runnable {
        Runnable {
            location: Some(Location::new(
                weep_lsp::uri(path).unwrap(),
                LspRange::new(Position::new(start.0, start.1), Position::new(end.0, end.1)),
            )),
            ..cargo(label, &["test"], &[])
        }
    }

    /// `main`, the test and the whole file, in rust-analyzer's order.
    fn icons(path: &Path, version: u64) -> RunIcons {
        let found = [
            at(path, "test-mod ", (0, 0), (4, 0)),
            at(path, "run x", (0, 3), (0, 7)),
            at(path, "test adds", (3, 3), (3, 7)),
        ];
        RunIcons::new(path, version, TEXT, &found, Encoding::Utf32)
    }

    /// The rows after replacing `old` chars at `offset` with `new`.
    fn rows_after(offset: usize, old: usize, new: &str) -> Vec<(usize, usize)> {
        let path = file("main.rs");
        let mut buffer = Buffer::new(TEXT);
        let icons = icons(&path, buffer.version());
        let mut cursor = Cursor::new(&buffer);
        cursor.replace_range(&mut buffer, offset..offset + old, new);
        icons.rows(Some(&path), &buffer)
    }

    #[test]
    fn a_row_has_one_icon_on_its_name() {
        let path = file("main.rs");
        let buffer = Buffer::new(TEXT);
        let icons = icons(&path, buffer.version());
        // The program's, not the whole file's; the test's on its name, not
        // its attribute.
        assert_eq!(icons.rows(Some(&path), &buffer), vec![(0, 1), (3, 2)]);
        assert_eq!(icons.get(1).unwrap().config.name, "run x");
        assert_eq!(icons.get(3), None);
        // A renamed file waits for its own answer.
        assert!(icons.rows(Some(&file("lib.rs")), &buffer).is_empty());
        assert!(icons.rows(None, &buffer).is_empty());
    }

    /// The web pack: a manifest's own places (a `package.json`'s
    /// scripts) are icons on their names' rows, followed like the rest.
    #[test]
    fn places_in_the_text_are_icons_on_their_rows() {
        let text =
            "{\n  \"scripts\": {\n    \"dev\": \"node x\",\n    \"build\": \"tsc\"\n  }\n}\n";
        let path = file("package.json");
        let root = path.parent().unwrap();
        let places = (weep_npm::NPM.places.unwrap())(&path, root, text);
        let icons = RunIcons::of_places(&path, 0, place_icons(places));
        let mut buffer = Buffer::new(text);
        assert_eq!(icons.rows(Some(&path), &buffer), vec![(2, 0), (3, 1)]);
        let dev = icons.get(0).unwrap();
        assert_eq!(
            (dev.config.kind.as_str(), dev.config.name.as_str()),
            ("npm", "dev")
        );
        // Debugged as the command line it runs (`js_debug`).
        assert!(dev.debug);
        let command = dev.config.command(root, None).unwrap();
        assert_eq!(command.display, "npm run dev");
        // A line put above moves both; a name edited loses its icon until
        // the text is read again.
        let mut cursor = Cursor::new(&buffer);
        cursor.replace_range(&mut buffer, 0..0, "\n");
        assert_eq!(icons.rows(Some(&path), &buffer), vec![(3, 0), (4, 1)]);
        let at = buffer.text().find("dev").unwrap();
        cursor.replace_range(&mut buffer, at..at + 1, "D");
        assert_eq!(icons.rows(Some(&path), &buffer), vec![(4, 1)]);
        // Another file's are not this one's.
        assert!(icons.rows(Some(&file("other.json")), &buffer).is_empty());
    }

    #[test]
    fn runnables_elsewhere_have_no_icon() {
        let path = file("main.rs");
        let found = [
            cargo("cargo check --workspace", &["check"], &[]),
            at(&file("other.rs"), "test other", (0, 0), (0, 1)),
        ];
        let icons = RunIcons::new(&path, 0, TEXT, &found, Encoding::Utf32);
        assert!(icons.icons.is_empty());
    }

    #[test]
    fn rows_count_in_the_servers_columns() {
        let path = file("main.rs");
        let text = "/* 😀 */ fn main() {}\n";
        let found = [at(&path, "run x", (0, 12), (0, 16))];
        let icons = RunIcons::new(&path, 0, text, &found, Encoding::Utf16);
        let start = text.chars().position(|c| c == 'm').unwrap();
        assert_eq!(icons.icons[0].anchor, Anchor::Name(start..start + 4));
    }

    #[test]
    fn icons_follow_edits_and_leave_with_their_name() {
        // A line added between the two, and inside `main`'s body.
        assert_eq!(rows_after(13, 0, "\n"), vec![(0, 1), (4, 2)]);
        assert_eq!(rows_after(11, 0, "\n\n"), vec![(0, 1), (5, 2)]);
        // A line added above everything: the file's own icon stays up.
        assert_eq!(rows_after(0, 0, "\n"), vec![(0, 0), (1, 1), (4, 2)]);
        // The test's name lengthened at its end, changed, or deleted with
        // its line: its icon goes until the next answer.
        let name = TEXT.find("adds").unwrap();
        assert_eq!(rows_after(name + 4, 0, "2"), vec![(0, 1)]);
        assert_eq!(rows_after(name + 1, 1, "x"), vec![(0, 1)]);
        assert_eq!(rows_after(name - 3, 13, ""), vec![(0, 1)]);
        // The whole text replaced: every icon does.
        assert!(rows_after(0, TEXT.chars().count(), "fn main() {}").is_empty());
    }

    #[test]
    fn a_start_moves_with_its_line() {
        let edit = |offset, old_len, new_len| Edit {
            version: 1,
            offset,
            old_len,
            new_len,
        };
        let doctest = Anchor::Start(10);
        assert_eq!(doctest.moved(&[edit(10, 0, 1)]), Some(11));
        assert_eq!(doctest.moved(&[edit(12, 3, 0)]), Some(10));
        assert_eq!(doctest.moved(&[edit(2, 3, 0)]), Some(7));
        assert_eq!(doctest.moved(&[edit(8, 3, 1)]), None);
        assert_eq!(Anchor::Start(0).moved(&[edit(0, 0, 5)]), Some(0));
    }

    #[test]
    fn names_are_the_servers_labels() {
        let path = Path::new("tests/it.rs");
        assert_eq!(name("run debuggee", path), "run debuggee");
        assert_eq!(name("test tests::adds", path), "test tests::adds");
        assert_eq!(name("test-mod tests", path), "test-mod tests");
        assert_eq!(name("test-mod ", path), "test-mod it");
        assert_eq!(name("", path), "run it");
    }

    #[test]
    fn arguments_stay_separate() {
        let path = Path::new("src/lib.rs");
        let root = Path::new("/root");
        let filter = ["", "a b", "$(x);", "--exact"];
        let g = generated(&cargo("test-mod ", &["test", "--lib"], &filter), path);
        assert!(g.debug);
        assert_eq!(g.config.kind, "cargo");
        let command = g.config.command(root, None).unwrap();
        assert_eq!(command.program, "cargo");
        let all = ["test", "--lib", "--", "", "a b", "$(x);", "--exact"];
        assert_eq!(command.args, all);
        assert_eq!(command.cwd, Path::new("/w"));
        assert_eq!(command.env, vec![("A".to_string(), "1".to_string())]);

        let shell = Runnable {
            command: RunnableCommand::Shell {
                program: "my runner".into(),
                args: strings(&filter),
            },
            cwd: None,
            ..cargo("test x", &[], &[])
        };
        let g = generated(&shell, path);
        assert!(!g.debug);
        let command = g.config.command(root, None).unwrap();
        assert_eq!(command.program, "my runner");
        assert_eq!(command.args, filter);
        assert_eq!(command.cwd, root);
    }

    #[test]
    fn debug_is_offered_where_it_debugs_the_same() {
        let path = Path::new("src/lib.rs");
        let debugs = |args: &[&str]| generated(&cargo("x", args, &["t"]), path).debug;
        assert!(debugs(&["run", "--package", "a", "--bin", "a"]));
        assert!(debugs(&["test", "--package", "a", "--test", "it"]));
        assert!(!debugs(&["test", "--doc", "--package", "a"]));
        assert!(!debugs(&["bench", "--package", "a", "--bench", "b"]));

        let mut wrapped = cargo("run a", &["run", "--bin", "a"], &["x y"]);
        if let RunnableCommand::Cargo { override_cargo, .. } = &mut wrapped.command {
            *override_cargo = Some("wrap  cargo".into());
        }
        let g = generated(&wrapped, path);
        assert!(!g.debug);
        assert_eq!(g.config.program.as_deref(), Some("wrap"));
        let all = ["cargo", "run", "--bin", "a", "--", "x y"];
        assert_eq!(g.config.args, all);
    }

    #[test]
    fn a_bench_with_its_own_main_runs_as_a_bench() {
        let row = cargo("run cb", &["run", "--package", "a", "--bench", "cb"], &[]);
        let g = generated(&row, Path::new("benches/cb.rs"));
        assert_eq!(
            g.config.cargo_args,
            ["bench", "--package", "a", "--bench", "cb"]
        );
        assert!(!g.debug);
    }

    /// A scratch folder under the system's temporary one, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("weep-run-icons-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SPEC: &str = "import { describe, it } from 'vitest'\n\ndescribe('math', () => {\n  it('adds', () => {})\n  it.each([1, 2])('takes %i', () => {})\n})\n";

    /// The run icons of `SPEC` as the file `name` in a project whose
    /// manifest is `manifest`, with the buffer they were read from.
    fn spec_icons(root: &Path, name: &str, manifest: &str) -> (PathBuf, Buffer, Option<RunIcons>) {
        std::fs::create_dir_all(root.join("app/test")).unwrap();
        std::fs::write(root.join("app/package.json"), manifest).unwrap();
        let path = root.join("app/test").join(name);
        let buffer = Buffer::new(SPEC);
        let language = weep_syntax::Language::from_path(&path).unwrap();
        let tree = weep_syntax::SyntaxTree::parse(language, SPEC).unwrap();
        let calls = tree.test_calls(SPEC);
        let imports = tree.imports(SPEC);
        let file = SourceFile {
            path: &path,
            root,
            imports: &imports,
        };
        let row = weep_lang::of_path(&path).unwrap();
        let icons = source_owner(crate::pack::test_runners(row), &file).map(|owner| {
            let rows = source_rows(&owner, &file, &calls, &buffer);
            RunIcons::from_source(&path, buffer.version(), rows)
        });
        (path, buffer, icons)
    }

    #[test]
    fn test_calls_get_icons_from_the_projects_runner() {
        let dir = Scratch::new("calls");
        let root = dir.0.as_path();
        // The file imports Vitest: its runner, whatever the manifest says.
        let (path, mut buffer, icons) = spec_icons(root, "math.test.ts", "{}");
        let icons = icons.unwrap();
        assert_eq!(icons.rows(Some(&path), &buffer), [(2, 0), (3, 1), (4, 2)]);
        let group = icons.get(0).unwrap();
        assert_eq!(group.config.kind, "vitest");
        assert_eq!(group.config.name, "math");
        // The web languages' adapter debugs the type.
        assert!(group.debug);
        let command = group.config.command(root, None);
        // The project's own runner is not installed in the scratch folder.
        assert!(command.unwrap_err().contains("vitest is not installed in"));
        let test = &icons.get(1).unwrap().config;
        assert_eq!(test.name, "adds");
        assert_eq!(
            test.rest["vitestOptions"],
            serde_json::json!(["--testNamePattern=^ ?math(?: > | )adds$"])
        );
        assert_eq!(test.rest["file"], serde_json::json!(path.to_str().unwrap()));
        assert_eq!(test.working_dir.as_deref(), root.join("app").to_str());
        // A table's rows run by a pattern over its placeholders.
        assert_eq!(
            icons.get(2).unwrap().config.rest["vitestOptions"],
            serde_json::json!(["--testNamePattern=^ ?math(?: > | )takes .*$"])
        );
        // The icons follow an edit above them; one whose name is edited
        // goes until the calls are read again.
        let mut cursor = Cursor::new(&buffer);
        cursor.replace_range(&mut buffer, 0..0, "// a line\n");
        assert_eq!(icons.rows(Some(&path), &buffer), [(3, 0), (4, 1), (5, 2)]);
        let at = buffer.text().find("describe('math'").unwrap();
        let at = buffer.byte_to_char(at);
        cursor.replace_range(&mut buffer, at..at + 1, "D");
        assert_eq!(icons.rows(Some(&path), &buffer), [(4, 1), (5, 2)]);
    }

    #[test]
    fn a_file_no_runner_claims_gets_no_icons() {
        let dir = Scratch::new("none");
        let root = dir.0.as_path();
        // The same calls in a JavaScript file of a project that names Jest.
        let jest = r#"{"devDependencies":{"jest":"^30"}}"#;
        let (_, _, icons) = spec_icons(root, "math.test.js", jest);
        // (The import of Vitest still wins.)
        assert_eq!(icons.unwrap().get(0).unwrap().config.kind, "vitest");
        // Rust's runner leaves the gutter to its server.
        let rust = weep_lang::language("rust").unwrap();
        let file = SourceFile {
            path: &root.join("src/lib.rs"),
            root,
            imports: &[],
        };
        assert!(source_owner(crate::pack::test_runners(rust), &file).is_none());
        // A project that names no runner, and a file that imports none.
        let bare = Scratch::new("bare");
        let path = bare.0.join("a.test.js");
        let file = SourceFile {
            path: &path,
            root: &bare.0,
            imports: &[],
        };
        let row = weep_lang::of_path(&path).unwrap();
        assert!(source_owner(crate::pack::test_runners(row), &file).is_none());
    }

    #[test]
    fn only_the_last_request_counts() {
        let (a, b) = (Path::new("a.rs"), Path::new("b.rs"));
        let mut requests = Requests::default();
        let old = requests.begin(a);
        let other = requests.begin(b);
        let new = requests.begin(a);
        assert!(!requests.is_last(a, old));
        assert!(requests.is_last(a, new) && requests.is_last(b, other));
        // Closed and opened again.
        requests.forget(a);
        assert!(!requests.is_last(a, new));
        requests.begin(a);
        assert!(!requests.is_last(a, old) && !requests.is_last(a, new));
    }
}
