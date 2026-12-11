//! Editing a result against the real engines (`weep_db::edit`): whether a
//! result is editable, the statements its changes become, and their submit
//! in either transaction mode. SQLite is compiled in, DuckDB with the `duckdb` feature; PostgreSQL
//! runs on a scratch cluster this test makes, skipped without `initdb` and
//! `postgres` on `PATH`
//! (`nix-shell -p postgresql --run 'target/debug/deps/edit-<hash>'`).

use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use weep_db::edit::{self, Changes, NewValue, Target as EditTarget, Verb};
use weep_db::{
    Auth, Credentials, Driver, Options, Outcome, ResultSet, ServerTarget, Session, Target,
    TransactionState, Transactions, Value,
};

fn rows(session: &mut Session, sql: &str) -> ResultSet {
    match session.run(sql, 500).unwrap() {
        Outcome::Rows(rows) => rows,
        other => panic!("{sql}: {other:?}"),
    }
}

fn texts(session: &mut Session, sql: &str) -> Vec<Vec<String>> {
    rows(session, sql)
        .rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|v| match v {
                    Value::Null => "NULL".to_string(),
                    v => v.to_string(),
                })
                .collect()
        })
        .collect()
}

fn setup(session: &mut Session, driver: &Driver) {
    let decimal = "decimal(10,2)";
    let statements = [
        format!(
            "create table items (id integer primary key, name text not null, \
             price {decimal} default 0, note text)"
        ),
        "create table nokey (a integer, b text)".to_string(),
        "create table pair (a integer not null, b integer not null, v text, unique (a, b))"
            .to_string(),
        "create table other (id integer primary key, item integer)".to_string(),
        "create view cheap as select * from items where price < 10".to_string(),
        "insert into items values (1, 'pen', 1.50, 'blue'), (2, 'ink', 7.00, null), \
         (3, 'pad', 12.00, 'a4')"
            .to_string(),
        "insert into nokey values (1, 'x'), (2, 'y')".to_string(),
        "insert into pair values (1, 1, 'one'), (1, 2, 'two')".to_string(),
        "insert into other values (1, 1)".to_string(),
    ];
    for sql in statements {
        session
            .run(&sql, 500)
            .unwrap_or_else(|e| panic!("{driver:?} {sql}: {e}"));
    }
}

fn target(
    session: &mut Session,
    driver: &Driver,
    sql: &str,
) -> (ResultSet, Result<EditTarget, String>) {
    let catalog = session.introspect(&[]).unwrap();
    let result = rows(session, sql);
    let target = edit::target(driver, sql, &result, Some(&catalog));
    (result, target)
}

fn read_only(session: &mut Session, driver: &Driver, sql: &str, words: &str) {
    let (_, target) = target(session, driver, sql);
    match target {
        Ok(t) => panic!("{driver:?}: {sql} is editable: {t:?}"),
        Err(e) => assert!(e.contains(words), "{driver:?}: {sql}: {e}"),
    }
}

/// What a result is editable as, and what is read-only, alike for the three.
fn what_is_editable(session: &mut Session, driver: &Driver) {
    let (_, items) = target(session, driver, "select * from items order by id");
    let items = items.unwrap_or_else(|e| panic!("{driver:?}: {e}"));
    assert_eq!(items.table, "items");
    assert_eq!(items.key, [0]);
    assert!((0..4).all(|col| items.editable(col)));

    // A computed column is the one read-only column.
    let (_, t) = target(
        session,
        driver,
        "select id, upper(name) as shout, note from items",
    );
    let t = t.unwrap_or_else(|e| panic!("{driver:?}: {e}"));
    assert!(t.editable(0) && !t.editable(1) && t.editable(2));
    assert!(t.why_not(1).unwrap().contains("computed"));

    // An alias renames a column, not what it is.
    let (_, t) = target(
        session,
        driver,
        "select i.id as k, i.name as n from items i",
    );
    assert_eq!(t.unwrap_or_else(|e| panic!("{driver:?}: {e}")).key, [0]);

    // A unique key of columns that are not null does as well.
    let (_, t) = target(session, driver, "select * from pair");
    assert_eq!(t.unwrap_or_else(|e| panic!("{driver:?}: {e}")).key, [0, 1]);

    read_only(
        session,
        driver,
        "select name, note from items",
        "key of items (id)",
    );
    read_only(session, driver, "select * from nokey", "no primary key");
    read_only(
        session,
        driver,
        "select items.id, items.name, other.id from items join other on other.item = items.id",
        "more than one table",
    );
    read_only(
        session,
        driver,
        "select id, name from items union select id, 'x' from other",
        "UNION",
    );
    read_only(session, driver, "select 1 as one", "computed");
    read_only(session, driver, "select count(*) from items", "computed");
    if *driver != Driver::Postgresql {
        // PostgreSQL gives a view's columns no origin: "computed" there.
        read_only(session, driver, "select * from cheap", "view");
    } else {
        read_only(session, driver, "select * from cheap", "computed");
    }
}

fn change(changes: &mut Changes, loaded: &ResultSet, row: usize, col: usize, value: NewValue) {
    changes.set(row, col, value, &loaded.rows[row][col]);
}

/// Changes become statements and are submitted in one transaction.
fn submits(session: &mut Session, driver: &Driver) {
    let sql = "select * from items order by id";
    let (mut loaded, t) = target(session, driver, sql);
    let t = t.unwrap();
    let mut changes = Changes::default();
    change(
        &mut changes,
        &loaded,
        0,
        1,
        NewValue::Value(Value::Text("pen's".into())),
    );
    change(&mut changes, &loaded, 0, 3, NewValue::Value(Value::Null));
    change(&mut changes, &loaded, 1, 2, NewValue::Default);
    changes.delete(2);
    // An added row, as the grid adds it: after the page's rows.
    loaded.rows.push(vec![Value::Null; 4]);
    changes.insert(3);
    let null = Value::Null;
    changes.set(3, 0, NewValue::Value(Value::Int(4)), &null);
    changes.set(3, 1, NewValue::Value(Value::Text("cap".into())), &null);
    assert_eq!(changes.count(), 4);
    let statements = edit::statements(&t, &changes, |row| loaded.rows.get(row).map(Vec::as_slice));
    let verbs: Vec<Verb> = statements.iter().map(|s| s.verb).collect();
    assert_eq!(
        verbs,
        [Verb::Update, Verb::Update, Verb::Delete, Verb::Insert]
    );
    assert!(
        statements[0].sql.contains("'pen''s'") && statements[0].sql.contains("WHERE \"id\" = 1"),
        "{}",
        statements[0].sql
    );
    let sql_texts: Vec<String> = statements.iter().map(|s| s.sql.clone()).collect();
    let applied = edit::submit(session, driver, &sql_texts)
        .unwrap_or_else(|e| panic!("{driver:?}: {e:?}\n{}", edit::preview(&statements)));
    assert!(applied.committed);
    assert_eq!(session.transaction(), TransactionState::Idle);
    // The rows as the database now holds them, the default filled in.
    let first = applied.rows[0].as_ref().unwrap();
    assert_eq!(first[1], Value::Text("pen's".into()));
    assert_eq!(first[3], Value::Null);
    let second = applied.rows[1].as_ref().unwrap();
    assert!(
        matches!(&second[2], Value::Number(n) if n.starts_with('0'))
            || second[2] == Value::Int(0)
            || second[2] == Value::Float(0.0),
        "{driver:?} {:?}",
        second[2]
    );
    assert!(applied.rows[2].is_none());
    assert_eq!(
        applied.rows[3].as_ref().unwrap()[1],
        Value::Text("cap".into())
    );
    assert_eq!(
        texts(session, "select id, name, note from items order by id"),
        [
            ["1", "pen's", "NULL"],
            ["2", "ink", "NULL"],
            ["4", "cap", "NULL"]
        ]
    );
}

/// A statement that fails, or changes no row, takes every one back, and
/// the changes stay pending.
fn fails_whole(session: &mut Session, driver: &Driver) {
    let before = texts(session, "select id, name from items order by id");
    let fine = "UPDATE items SET name = 'changed' WHERE id = 1".to_string();
    // Not null.
    let bad = "UPDATE items SET name = NULL WHERE id = 2".to_string();
    let failed = edit::submit(session, driver, &[fine.clone(), bad]).unwrap_err();
    assert_eq!(failed.statement, Some(1));
    assert_eq!(failed.kept, 0);
    assert_eq!(session.transaction(), TransactionState::Idle, "{driver:?}");
    assert_eq!(
        texts(session, "select id, name from items order by id"),
        before
    );
    // A row deleted since it was read.
    let gone = "DELETE FROM items WHERE id = 99".to_string();
    let failed = edit::submit(session, driver, &[fine, gone]).unwrap_err();
    assert_eq!(failed.statement, Some(1));
    assert!(
        failed.error.message.contains("changed no row"),
        "{}",
        failed.error
    );
    assert_eq!(
        texts(session, "select id, name from items order by id"),
        before
    );
}

/// In manual mode the transaction is left open for Commit or Roll back; a
/// failure inside one that was open takes back the submit's statements
/// alone (DuckDB, with no savepoint, says how many stay).
fn manual(session: &mut Session, driver: &Driver) {
    session.set_transactions(Transactions::Manual).unwrap();
    let update =
        |name: &str| format!("UPDATE items SET name = '{name}' WHERE id = 1 RETURNING id, name");
    let applied = edit::submit(session, driver, &[update("manual")]).unwrap();
    assert!(!applied.committed);
    assert_eq!(session.transaction(), TransactionState::Open);
    assert_eq!(
        texts(session, "select name from items where id = 1"),
        [["manual"]]
    );
    // Inside the open transaction now.
    let bad = "UPDATE items SET name = NULL WHERE id = 2".to_string();
    let failed = edit::submit(session, driver, &[update("again"), bad]).unwrap_err();
    assert_eq!(failed.statement, Some(1));
    match driver {
        Driver::Duckdb => {
            // DuckDB aborts the transaction on a failed statement; where it
            // did not, the first statement is still in it.
            if session.transaction() == TransactionState::Open {
                assert_eq!(failed.kept, 1);
            }
        }
        _ => {
            assert_eq!(failed.kept, 0);
            assert_eq!(session.transaction(), TransactionState::Open);
            assert_eq!(
                texts(session, "select name from items where id = 1"),
                [["manual"]]
            );
        }
    }
    session.rollback().unwrap();
    session.set_transactions(Transactions::Auto).unwrap();
    assert_eq!(
        texts(session, "select name from items where id = 1"),
        [["pen's"]]
    );
}

fn all(session: &mut Session, driver: &Driver) {
    setup(session, driver);
    what_is_editable(session, driver);
    submits(session, driver);
    fails_whole(session, driver);
    manual(session, driver);
}

#[test]
fn sqlite_edits() {
    let mut session = Session::open(
        &Driver::Sqlite,
        &Target::Memory,
        &Options::default(),
        &Credentials::default(),
    )
    .unwrap();
    all(&mut session, &Driver::Sqlite);
    // A table with no key is edited by its rowid, when it is selected.
    let (_, t) = target(&mut session, &Driver::Sqlite, "select rowid, * from nokey");
    let t = t.unwrap();
    assert_eq!(t.key, [0]);
    assert!(!t.editable(0) && t.editable(1));
    let changes = {
        let mut c = Changes::default();
        c.set(
            0,
            2,
            NewValue::Value(Value::Text("z".into())),
            &Value::Text("x".into()),
        );
        c
    };
    let loaded = rows(&mut session, "select rowid, * from nokey");
    let statements = edit::statements(&t, &changes, |row| loaded.rows.get(row).map(Vec::as_slice));
    assert_eq!(
        statements[0].sql,
        "UPDATE \"main\".\"nokey\" SET \"b\" = 'z' WHERE rowid = 1 RETURNING rowid, \"a\", \"b\""
    );
    let sql: Vec<String> = statements.into_iter().map(|s| s.sql).collect();
    edit::submit(&mut session, &Driver::Sqlite, &sql).unwrap();
    assert_eq!(
        texts(&mut session, "select b from nokey where a = 1"),
        [["z"]]
    );
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_edits() {
    let mut session = Session::open(
        &Driver::Duckdb,
        &Target::Memory,
        &Options::default(),
        &Credentials::default(),
    )
    .unwrap();
    all(&mut session, &Driver::Duckdb);
    // What WEEP's resolver of DuckDB's parse is not sure of stays read-only.
    read_only(
        &mut session,
        &Driver::Duckdb,
        "select * exclude (note) from items",
        "EXCLUDE",
    );
    read_only(
        &mut session,
        &Driver::Duckdb,
        "with x as (select * from items) select * from x",
        "WITH",
    );
    read_only(
        &mut session,
        &Driver::Duckdb,
        "select * from (select * from items)",
        "not read from a table",
    );
    read_only(
        &mut session,
        &Driver::Duckdb,
        "select name, count(*) from items group by name",
        "grouped",
    );
    // The Database tool's own statement, with its database and schema.
    let (_, t) = target(
        &mut session,
        &Driver::Duckdb,
        "SELECT * FROM \"memory\".\"main\".\"items\"",
    );
    let t = t.unwrap();
    assert_eq!(t.qualified, "\"memory\".\"main\".\"items\"");
    // Unquoted names in another case are the same names.
    let (_, t) = target(&mut session, &Driver::Duckdb, "select ID, Name from ITEMS");
    assert_eq!(t.unwrap().key, [0]);
}

// ---- PostgreSQL, on a scratch cluster ------------------------------------------------

struct Server {
    child: Child,
    port: u16,
    _dir: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

fn start() -> Option<Server> {
    if !on_path("initdb") || !on_path("postgres") {
        return None;
    }
    let holder = tempfile::tempdir().unwrap();
    let dir: PathBuf = holder.path().to_path_buf();
    let data = dir.join("data");
    let made = Command::new("initdb")
        .arg("-D")
        .arg(&data)
        .args([
            "-U",
            "weep",
            "--auth=trust",
            "-E",
            "UTF8",
            "--no-sync",
            "--locale=C",
        ])
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new("postgres")
        .arg("-D")
        .arg(&data)
        .args([
            "-p",
            &port.to_string(),
            "-c",
            "listen_addresses=127.0.0.1",
            "-c",
            "fsync=off",
        ])
        .arg("-c")
        .arg(format!("unix_socket_directories={}", dir.display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Some(Server {
        child,
        port,
        _dir: holder,
    })
}

#[test]
fn postgres_edits() {
    let Some(server) = start() else {
        eprintln!("skipped: no initdb and postgres on PATH");
        return;
    };
    let target = Target::Server(Box::new(ServerTarget {
        host: "127.0.0.1".to_string(),
        port: server.port,
        database: Some("postgres".to_string()),
        user: Some("weep".to_string()),
        ..ServerTarget::default()
    }));
    let credentials = Credentials {
        auth: Auth::None,
        password: None,
    };
    let started = Instant::now();
    let mut session = loop {
        match Session::open(
            &Driver::Postgresql,
            &target,
            &Options::default(),
            &credentials,
        ) {
            Ok(session) => break session,
            Err(e) if started.elapsed() > Duration::from_secs(30) => panic!("no server: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    all(&mut session, &Driver::Postgresql);
    // A backslash survives whatever `standard_conforming_strings` is.
    let (loaded, t) = self::target(
        &mut session,
        &Driver::Postgresql,
        "select * from items order by id",
    );
    let mut changes = Changes::default();
    changes.set(
        0,
        3,
        NewValue::Value(Value::Text("a\\b".into())),
        &loaded.rows[0][3],
    );
    let statements = edit::statements(&t.unwrap(), &changes, |row| {
        loaded.rows.get(row).map(Vec::as_slice)
    });
    let sql: Vec<String> = statements.into_iter().map(|s| s.sql).collect();
    edit::submit(&mut session, &Driver::Postgresql, &sql).unwrap();
    assert_eq!(
        texts(&mut session, "select note from items where id = 1"),
        [["a\\b"]]
    );
}
