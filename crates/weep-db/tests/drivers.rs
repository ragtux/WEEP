//! The sessions against the real engines: SQLite is compiled in, DuckDB with the `duckdb` feature,
//! so these always run. PostgreSQL's are in `postgres.rs`.

use std::path::Path;
use std::time::{Duration, Instant};
// `RoutineKind` is only DuckDB's tests'.
#[cfg_attr(not(feature = "duckdb"), allow(unused_imports))]
use weep_db::catalog::{Catalog, RoutineKind, Schema, Table, TableKind, EXPRESSION};
use weep_db::{
    Auth, Closed, Credentials, Driver, ErrorKind, Event, Open, Options, Origin, Outcome, ResultSet,
    Session, Target, Value, Worker,
};

/// The engines compiled in: DuckDB only with its feature.
fn drivers() -> Vec<Driver> {
    let mut drivers = vec![Driver::Sqlite];
    if cfg!(feature = "duckdb") {
        drivers.push(Driver::Duckdb);
    }
    drivers
}

fn open(driver: Driver, target: &Target, options: &Options) -> Session {
    Session::open(&driver, target, options, &Credentials::default()).unwrap()
}

fn rows(session: &mut Session, sql: &str) -> ResultSet {
    match session.run(sql, 500).unwrap() {
        Outcome::Rows(rows) => rows,
        other => panic!("{sql}: {other:?}"),
    }
}

fn texts(result: &ResultSet) -> Vec<Vec<String>> {
    result
        .rows
        .iter()
        .map(|row| row.iter().map(Value::to_string).collect())
        .collect()
}

fn shop(session: &mut Session) {
    for sql in [
        "create table customers (id integer primary key, name text not null, email varchar(80))",
        "create table orders (id integer primary key, customer_id integer, total decimal(10,2))",
        "insert into customers values (1, 'Ann', 'ann@example.com'), (2, 'Bob', null)",
        "insert into orders values (10, 1, 12.50), (11, 1, 3), (12, 2, 99.99)",
    ] {
        session.run(sql, 500).unwrap();
    }
}

fn origin(table: &str, column: &str) -> Option<Origin> {
    Some(Origin {
        schema: Some("main".to_string()),
        table: table.to_string(),
        column: column.to_string(),
    })
}

#[test]
fn sqlite_runs_statements_and_says_what_each_did() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop.db");
    let mut session = open(
        Driver::Sqlite,
        &Target::File(path.clone()),
        &Options::default(),
    );
    assert!(path.exists(), "the file is created, as SQLite does");
    let info = session.info().unwrap();
    assert_eq!(info.product, "SQLite");
    assert!(info.version.starts_with("3."), "{}", info.version);
    assert!(session.ping().unwrap() < Duration::from_secs(1));

    assert_eq!(
        session
            .run("create table t (a integer, b text)", 500)
            .unwrap(),
        Outcome::Done
    );
    assert_eq!(
        session
            .run("-- two rows\ninsert into t values (1, 'x'), (2, null)", 500)
            .unwrap(),
        Outcome::Changed(2)
    );
    assert_eq!(
        session
            .run("update t set b = 'y' where a > 5", 500)
            .unwrap(),
        Outcome::Changed(0)
    );
    let result = rows(
        &mut session,
        "select a, b, a * 1.5 as c, x'00ff' as d from t order by a",
    );
    assert_eq!(
        result.rows,
        [
            vec![
                Value::Int(1),
                Value::Text("x".to_string()),
                Value::Float(1.5),
                Value::Bytes(vec![0, 255])
            ],
            vec![
                Value::Int(2),
                Value::Null,
                Value::Float(3.0),
                Value::Bytes(vec![0, 255])
            ],
        ]
    );
    assert!(!result.more);
    let names: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c", "d"]);
    let types: Vec<&str> = result
        .columns
        .iter()
        .map(|c| c.type_name.as_str())
        .collect();
    assert_eq!(types, ["INTEGER", "TEXT", "", ""]);
}

#[test]
fn sqlite_says_which_table_each_column_is_from() {
    let mut session = open(Driver::Sqlite, &Target::Memory, &Options::default());
    shop(&mut session);
    session
        .run(
            "create view big as select id, total from orders where total > 10",
            500,
        )
        .unwrap();
    let result = rows(
        &mut session,
        "select c.name as who, o.total, o.total * 2 as twice, count(*) over () as n
         from customers c join orders o on o.customer_id = c.id",
    );
    let origins: Vec<Option<Origin>> = result.columns.iter().map(|c| c.origin.clone()).collect();
    assert_eq!(
        origins,
        [
            origin("customers", "name"),
            origin("orders", "total"),
            None,
            None
        ]
    );
    // Through a view and a subquery, to the table underneath.
    let result = rows(&mut session, "select total from big");
    assert_eq!(result.columns[0].origin, origin("orders", "total"));
    let result = rows(
        &mut session,
        "select x.email from (select * from customers) x",
    );
    assert_eq!(result.columns[0].origin, origin("customers", "email"));
    assert_eq!(result.columns[0].type_name, "varchar(80)");
}

#[test]
fn a_page_is_cut_and_says_there_is_more() {
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &Options::default());
        let sql = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 1000) \
                   select i from n";
        let Outcome::Rows(result) = session.run(sql, 10).unwrap() else {
            panic!("rows");
        };
        assert_eq!(result.rows.len(), 10, "{driver:?}");
        assert!(result.more, "{driver:?}");
        assert_eq!(result.rows[9], [Value::Int(10)]);
        let Outcome::Rows(result) = session.run(sql, 1000).unwrap() else {
            panic!("rows");
        };
        assert_eq!(result.rows.len(), 1000);
        assert!(!result.more, "exactly the limit is not more");
        // The session is usable after a cut result.
        assert_eq!(rows(&mut session, "select 7 as a").rows, [[Value::Int(7)]]);
    }
}

#[test]
fn sqlite_errors_come_in_its_own_words() {
    let mut session = open(Driver::Sqlite, &Target::Memory, &Options::default());
    let error = session.run("select * from nowhere", 500).unwrap_err();
    assert_eq!(error.message, "no such table: nowhere");
    assert_eq!(error.kind, ErrorKind::Other);
    let error = session.run("select 1 +* 2 frm t", 500).unwrap_err();
    assert!(error.message.contains("syntax error"), "{error}");
    let error = session.run("select 1; select 2", 500).unwrap_err();
    assert!(error.message.contains("ultiple statements"), "{error}");
    shop(&mut session);
    let error = session
        .run("insert into customers values (1, 'Again', null)", 500)
        .unwrap_err();
    assert!(
        error.message.contains("UNIQUE constraint failed"),
        "{error}"
    );
    assert_eq!(error.code.as_deref(), Some("ConstraintViolation"));
}

#[test]
fn a_read_only_connection_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let read_only = Options {
        read_only: true,
        ..Options::default()
    };
    for driver in drivers() {
        let file = if driver == Driver::Sqlite {
            "a.db"
        } else {
            "a.duckdb"
        };
        let path = dir.path().join(file);
        let target = Target::File(path.clone());
        // No file: a read-only connection does not make one.
        let missing = Session::open(&driver, &target, &read_only, &Credentials::default());
        assert!(missing.is_err(), "{driver:?}");
        assert!(!path.exists(), "{driver:?}");

        let mut session = open(driver.clone(), &target, &Options::default());
        session.run("create table t (a integer)", 500).unwrap();
        session.run("insert into t values (1)", 500).unwrap();
        drop(session);

        let mut session = open(driver.clone(), &target, &read_only);
        assert_eq!(
            rows(&mut session, "select a from t").rows,
            [[Value::Int(1)]]
        );
        for sql in [
            "insert into t values (2)",
            "create table u (a integer)",
            "drop table t",
        ] {
            assert!(session.run(sql, 500).is_err(), "{driver:?}: {sql}");
        }
        assert_eq!(
            rows(&mut session, "select count(*) from t").rows,
            [[Value::Int(1)]]
        );
    }
}

#[test]
fn a_file_that_is_no_database_fails_at_the_connect() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, "this is not a database, only some text\n".repeat(40)).unwrap();
    for driver in drivers() {
        let result = Session::open(
            &driver,
            &Target::File(path.clone()),
            &Options::default(),
            &Credentials::default(),
        );
        assert!(result.is_err(), "{driver:?}");
    }
    // And a file database is not reached as a server, nor the other way.
    let server = Target::Server(Box::default());
    for driver in drivers() {
        assert!(Session::open(
            &driver,
            &server,
            &Options::default(),
            &Credentials::default()
        )
        .is_err());
    }
    let result = Session::open(
        &Driver::Postgresql,
        &Target::Memory,
        &Options::default(),
        &Credentials::default(),
    );
    assert!(result.is_err());
    let result = Session::open(
        &Driver::Other("mysql".to_string()),
        &Target::Memory,
        &Options::default(),
        &Credentials::default(),
    );
    assert_eq!(
        result.err().unwrap().message,
        "WEEP has no driver for `mysql`"
    );
}

#[test]
fn the_startup_script_runs_on_the_new_session() {
    let options = Options {
        startup_script: Some(
            "create table seeded (a integer); insert into seeded values (42);".to_string(),
        ),
        ..Options::default()
    };
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &options);
        assert_eq!(
            rows(&mut session, "select a from seeded").rows,
            [[Value::Int(42)]],
            "{driver:?}"
        );
    }
    let broken = Options {
        startup_script: Some("select * from nowhere".to_string()),
        ..Options::default()
    };
    for driver in drivers() {
        let result = Session::open(&driver, &Target::Memory, &broken, &Credentials::default());
        assert!(result.is_err(), "{driver:?}");
    }
}

#[test]
fn a_running_statement_is_cancelled_from_another_thread() {
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &Options::default());
        let canceller = session.canceller();
        let started = Instant::now();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            canceller.cancel();
        });
        // Counts for far longer than the test may take.
        let endless = "with recursive n(i) as (select 1 union all select i + 1 from n) \
                       select count(*) from n";
        let error = session.run(endless, 500).unwrap_err();
        stopper.join().unwrap();
        assert_eq!(error.kind, ErrorKind::Cancelled, "{driver:?}: {error}");
        assert!(started.elapsed() < Duration::from_secs(20), "{driver:?}");
        // And the session goes on.
        assert_eq!(
            rows(&mut session, "select 1 as a").rows,
            [[Value::Int(1)]],
            "{driver:?}"
        );
    }
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_values_read_as_duckdb_writes_them() {
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    let info = session.info().unwrap();
    assert_eq!(info.product, "DuckDB");
    assert!(info.version.starts_with('v'), "{}", info.version);
    let result = rows(
        &mut session,
        "select true as b,
                42::tinyint as i8,
                -7::bigint as i64,
                18446744073709551615::ubigint as u64,
                170141183460469231731687303715884105727::hugeint as huge,
                0.1::float as f32,
                2.5::double as f64,
                12.50::decimal(10,2) as money,
                'text' as s,
                '\\x00\\xff'::blob as bytes,
                date '2026-12-03' as d,
                time '12:34:56.5' as t,
                timestamp '2026-12-03 12:34:56' as ts,
                interval '1 year 2 months 3 days 4 hours' as span,
                [1, 2, null] as list,
                {'a': 1, 'b': 'x'} as rec,
                map {'k': 1} as m,
                null as nothing",
    );
    let shown = texts(&result).remove(0);
    assert_eq!(
        shown,
        [
            "true",
            "42",
            "-7",
            "18446744073709551615",
            "170141183460469231731687303715884105727",
            "0.1",
            "2.5",
            "12.50",
            "text",
            "\\x00ff",
            "2026-12-03",
            "12:34:56.5",
            "2026-12-03 12:34:56",
            "1 year 2 mons 3 days 04:00:00",
            "[1, 2, NULL]",
            "{'a': 1, 'b': x}",
            "{k=1}",
            "",
        ]
    );
    assert_eq!(result.rows[0][0], Value::Bool(true));
    assert_eq!(result.rows[0][1], Value::Int(42));
    assert_eq!(result.rows[0][7], Value::Number("12.50".to_string()));
    assert_eq!(result.rows[0][17], Value::Null);
    let types: Vec<&str> = result
        .columns
        .iter()
        .map(|c| c.type_name.as_str())
        .collect();
    assert_eq!(
        types,
        [
            "BOOLEAN",
            "TINYINT",
            "BIGINT",
            "UBIGINT",
            "HUGEINT",
            "FLOAT",
            "DOUBLE",
            "DECIMAL(10,2)",
            "VARCHAR",
            "BLOB",
            "DATE",
            "TIME",
            "TIMESTAMP",
            "INTERVAL",
            "INTEGER[]",
            "STRUCT(a INTEGER, b VARCHAR)",
            "MAP",
            "NULL",
        ]
    );
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_runs_statements_and_says_what_each_did() {
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    assert_eq!(
        session
            .run("create table t (a integer, b varchar)", 500)
            .unwrap(),
        Outcome::Done
    );
    assert_eq!(
        session
            .run("insert into t values (1, 'x'), (2, null)", 500)
            .unwrap(),
        Outcome::Changed(2)
    );
    assert_eq!(
        session.run("delete from t where a = 2", 500).unwrap(),
        Outcome::Changed(1)
    );
    // RETURNING gives rows, not a count.
    let result = rows(&mut session, "insert into t values (3, 'z') returning a, b");
    assert_eq!(result.rows, [[Value::Int(3), Value::Text("z".to_string())]]);
    // A query's own `Count` column is rows all the same.
    let result = rows(
        &mut session,
        "select count(*) as \"Count\" from t where a > 100",
    );
    assert_eq!(result.rows, [[Value::Int(0)]]);
    let result = rows(&mut session, "select a as \"Count\" from t where a > 100");
    assert!(result.rows.is_empty());
    let error = session.run("select * from nowhere", 500).unwrap_err();
    assert!(error.message.contains("nowhere"), "{error}");
    let error = session.run("selec 1", 500).unwrap_err();
    assert!(
        error.message.to_lowercase().contains("syntax error"),
        "{error}"
    );
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_does_not_hold_a_whole_result_to_give_a_page() {
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    let started = Instant::now();
    // Two billion rows of text would not fit in memory, nor come in time.
    let Outcome::Rows(result) = session
        .run(
            "select i, repeat('x', 100) as pad from range(2000000000) t(i)",
            500,
        )
        .unwrap()
    else {
        panic!("rows");
    };
    assert_eq!(result.rows.len(), 500);
    assert!(result.more);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_reads_a_csv_file_and_its_own_parse_of_a_statement() {
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("people.csv");
    std::fs::write(&csv, "id,name,joined\n1,Ann,2026-01-05\n2,Bob,2026-02-11\n").unwrap();
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    let result = rows(
        &mut session,
        &format!("select * from read_csv('{}') order by id", csv.display()),
    );
    assert_eq!(
        texts(&result),
        [["1", "Ann", "2026-01-05"], ["2", "Bob", "2026-02-11"]]
    );
    let types: Vec<&str> = result
        .columns
        .iter()
        .map(|c| c.type_name.as_str())
        .collect();
    assert_eq!(types, ["BIGINT", "VARCHAR", "DATE"]);
    // The JSON functions are compiled in: what step 7's resolver reads.
    let result = rows(
        &mut session,
        "select json_serialize_sql('select a from t') as tree",
    );
    assert!(texts(&result)[0][0].contains("\"table_name\":\"t\""));
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_fetches_no_extension_by_itself() {
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    let result = rows(
        &mut session,
        "select current_setting('autoinstall_known_extensions') as auto",
    );
    assert_eq!(result.rows, [[Value::Bool(false)]]);
    // Nor a read-only one in memory, which DuckDB opens as any other.
    let read_only = Options {
        read_only: true,
        ..Options::default()
    };
    let mut session = open(Driver::Duckdb, &Target::Memory, &read_only);
    let result = rows(
        &mut session,
        "select current_setting('autoinstall_known_extensions') as auto",
    );
    assert_eq!(result.rows, [[Value::Bool(false)]]);
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_reads_a_relative_path_in_the_connections_folder() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("da'ta");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(data.join("people.csv"), "id,name\n1,Ann\n2,Bob\n").unwrap();
    {
        let mut other = open(
            Driver::Duckdb,
            &Target::File(data.join("other.duckdb")),
            &Options::default(),
        );
        other.run("create table things (id integer)", 500).unwrap();
        other.run("insert into things values (7)", 500).unwrap();
        let parquet = data.join("things.parquet");
        let copy = format!(
            "copy things to '{}' (format parquet)",
            parquet.display().to_string().replace('\'', "''")
        );
        other.run(&copy, 500).unwrap();
        other.close();
    }
    // Without the folder DuckDB looks in the one the tests run from.
    let mut alone = open(Driver::Duckdb, &Target::Memory, &Options::default());
    assert!(alone
        .run("select * from read_csv('people.csv')", 500)
        .is_err());
    let mut session = Session::open_in(
        &Driver::Duckdb,
        &Target::Memory,
        &Options::default(),
        &Credentials::default(),
        Some(&data),
    )
    .unwrap();
    let result = rows(
        &mut session,
        "select * from read_csv('people.csv') order by id",
    );
    assert_eq!(texts(&result), [["1", "Ann"], ["2", "Bob"]]);
    let result = rows(&mut session, "select * from 'things.parquet'");
    assert_eq!(texts(&result), [["7"]]);
    // An absolute path is read as before.
    let absolute = data.join("people.csv").display().to_string();
    let result = rows(
        &mut session,
        &format!(
            "select count(*) from read_csv('{}')",
            absolute.replace('\'', "''")
        ),
    );
    assert_eq!(texts(&result), [["2"]]);
}

#[cfg(feature = "duckdb")]
#[test]
fn two_sessions_on_one_duckdb_file_share_its_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop.duckdb");
    let options = Options::default();
    let mut first = open(Driver::Duckdb, &Target::File(path.clone()), &options);
    // The same file spelled another way.
    let again = dir.path().join(".").join("shop.duckdb");
    let mut second = open(Driver::Duckdb, &Target::File(again), &options);
    first.run("create table t (a integer)", 500).unwrap();
    first.run("insert into t values (1)", 500).unwrap();
    // What one wrote the other reads, and the other way round.
    assert_eq!(texts(&rows(&mut second, "select a from t")), [["1"]]);
    second.run("insert into t values (2)", 500).unwrap();
    assert_eq!(
        texts(&rows(&mut first, "select a from t order by a")),
        [["1"], ["2"]]
    );
    // Each has its own transaction.
    first.run("begin", 500).unwrap();
    first.run("insert into t values (3)", 500).unwrap();
    assert_eq!(texts(&rows(&mut second, "select count(*) from t")), [["2"]]);
    first.run("commit", 500).unwrap();
    assert_eq!(texts(&rows(&mut second, "select count(*) from t")), [["3"]]);
    // DuckDB opens a file one way at a time: said, not tried.
    let read_only = Options {
        read_only: true,
        ..Options::default()
    };
    let target = Target::File(path.clone());
    let error = Session::open(
        &Driver::Duckdb,
        &target,
        &read_only,
        &Credentials::default(),
    )
    .err()
    .expect("refused");
    assert!(
        error.message.contains("already open for writing"),
        "{error}"
    );
    // One going leaves the other its database; both gone, the file is free.
    first.close();
    assert_eq!(texts(&rows(&mut second, "select count(*) from t")), [["3"]]);
    second.close();
    let mut reader = open(Driver::Duckdb, &target, &read_only);
    assert_eq!(texts(&rows(&mut reader, "select count(*) from t")), [["3"]]);
    assert!(reader.run("insert into t values (4)", 500).is_err());
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_attaches_and_detaches_without_a_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.duckdb");
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    // DuckDB answers these with an empty `Success` column: no result to show.
    let attach = format!("attach '{}' as other", path.display());
    assert_eq!(session.run(&attach, 500).unwrap(), Outcome::Done);
    assert_eq!(
        session
            .run("create table other.t (a integer)", 500)
            .unwrap(),
        Outcome::Done
    );
    assert_eq!(session.run("use other", 500).unwrap(), Outcome::Done);
    assert_eq!(session.run("use memory", 500).unwrap(), Outcome::Done);
    assert_eq!(session.run("detach other", 500).unwrap(), Outcome::Done);
    // A query's own `Success` column is rows all the same.
    let result = rows(&mut session, "select true as \"Success\" where false");
    assert!(result.rows.is_empty());
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_bits_and_quoted_index_columns_read_as_written() {
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    let result = rows(
        &mut session,
        "select '101'::bit as a, '0000000011110000'::bit as b, null::bit as c",
    );
    assert_eq!(texts(&result), [["101", "0000000011110000", ""]]);
    assert_eq!(result.columns[0].type_name, "BIT");
    session
        .run(
            "create table t (\"name\" varchar, \"we ird\" integer, b integer)",
            500,
        )
        .unwrap();
    session
        .run("create index by_name on t (\"name\", b)", 500)
        .unwrap();
    session
        .run(
            "create index by_sum on t ((b + \"we ird\"), \"we ird\")",
            500,
        )
        .unwrap();
    let catalog = session.introspect(&[]).unwrap();
    let schema = catalog
        .schemas
        .iter()
        .find(|schema| schema.name == "main" && schema.loaded)
        .unwrap();
    let indexes = &table(schema, "t").indexes;
    assert_eq!(names(indexes, |index| &index.name), ["by_name", "by_sum"]);
    assert_eq!(indexes[0].columns, ["name", "b"]);
    assert_eq!(indexes[1].columns.len(), 2, "{:?}", indexes[1].columns);
    assert_eq!(indexes[1].columns[1], "we ird");
}

fn wait(worker: &mut Worker) -> Event {
    worker.wait(Duration::from_secs(30)).expect("an event")
}

fn memory(driver: Driver, options: Options) -> Open {
    Open {
        driver,
        target: Target::Memory,
        options,
        auth: Auth::default(),
        home: None,
        password: None,
    }
}

#[test]
fn a_worker_connects_runs_in_order_and_closes() {
    for driver in drivers() {
        let (woken, wakes) = std::sync::mpsc::channel();
        let mut worker = Worker::spawn(memory(driver.clone(), Options::default()), move || {
            let _ = woken.send(());
        });
        let Event::Opened(Ok((info, took))) = wait(&mut worker) else {
            panic!("opened");
        };
        assert_eq!(info.product, driver.name());
        assert!(took < Duration::from_secs(5));
        let first = worker.run("create table t (a integer)", 500);
        let second = worker.run("insert into t values (1), (2), (3)", 500);
        let third = worker.run("select a from t order by a", 2);
        let fourth = worker.run("select * from nowhere", 500);
        assert!(first < second && second < third && third < fourth);
        let Event::Ran { id, result, .. } = wait(&mut worker) else {
            panic!("ran");
        };
        assert_eq!((id, result), (first, Ok(Outcome::Done)));
        let Event::Ran { id, result, .. } = wait(&mut worker) else {
            panic!("ran");
        };
        assert_eq!((id, result), (second, Ok(Outcome::Changed(3))));
        let Event::Ran {
            id,
            result: Ok(Outcome::Rows(result)),
            ..
        } = wait(&mut worker)
        else {
            panic!("ran");
        };
        assert_eq!(id, third);
        assert_eq!(result.rows, [[Value::Int(1)], [Value::Int(2)]]);
        assert!(result.more);
        let Event::Ran {
            id, result: Err(_), ..
        } = wait(&mut worker)
        else {
            panic!("ran");
        };
        assert_eq!(id, fourth);
        worker.ping();
        assert!(matches!(wait(&mut worker), Event::Pinged(Ok(_))));
        worker.close();
        assert_eq!(wait(&mut worker), Event::Closed(Closed::Asked));
        // The worker wakes after it has sent, so the last event may be here
        // before its wake has run.
        let mut woken = 0;
        while woken < 7 && wakes.recv_timeout(Duration::from_secs(10)).is_ok() {
            woken += 1;
        }
        assert_eq!(woken + wakes.try_iter().count(), 7, "one wake an event");
        assert_eq!(worker.poll(), []);
    }
}

#[test]
fn a_worker_that_cannot_connect_says_so_and_ends() {
    let open = Open {
        driver: Driver::Sqlite,
        target: Target::File(Path::new("/nonexistent/folder/shop.db").to_path_buf()),
        options: Options::default(),
        auth: Auth::default(),
        password: None,
        home: None,
    };
    let mut worker = Worker::spawn(open, || {});
    let Event::Opened(Err(error)) = wait(&mut worker) else {
        panic!("a failure");
    };
    assert!(!error.message.is_empty());
    // Nothing more comes, and asking is harmless.
    worker.run("select 1", 500);
    worker.cancel();
    assert_eq!(worker.wait(Duration::from_millis(200)), None);
}

#[test]
fn a_worker_cancels_what_is_running_and_runs_what_is_queued() {
    for driver in drivers() {
        let mut worker = Worker::spawn(memory(driver.clone(), Options::default()), || {});
        assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
        let endless = worker.run(
            "with recursive n(i) as (select 1 union all select i + 1 from n) select count(*) from n",
            500,
        );
        let after = worker.run("select 5 as a", 500);
        std::thread::sleep(Duration::from_millis(300));
        worker.cancel();
        let Event::Ran {
            id,
            result: Err(error),
            ..
        } = wait(&mut worker)
        else {
            panic!("cancelled");
        };
        assert_eq!(id, endless);
        assert_eq!(error.kind, ErrorKind::Cancelled, "{driver:?}");
        let Event::Ran {
            id,
            result: Ok(Outcome::Rows(result)),
            ..
        } = wait(&mut worker)
        else {
            panic!("ran");
        };
        assert_eq!(id, after);
        assert_eq!(result.rows, [[Value::Int(5)]]);
    }
}

#[test]
fn an_idle_worker_disconnects_and_a_kept_alive_one_stays() {
    let idle = Options {
        auto_disconnect_seconds: Some(1),
        ..Options::default()
    };
    let mut worker = Worker::spawn(memory(Driver::Sqlite, idle), || {});
    assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
    let started = Instant::now();
    assert_eq!(wait(&mut worker), Event::Closed(Closed::Idle));
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(900) && waited < Duration::from_secs(5),
        "{waited:?}"
    );

    // A keep-alive query is no request: it does not put the disconnect off.
    let both = Options {
        keep_alive_seconds: Some(1),
        auto_disconnect_seconds: Some(3),
        ..Options::default()
    };
    let mut worker = Worker::spawn(memory(Driver::Sqlite, both), || {});
    assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
    let started = Instant::now();
    assert_eq!(wait(&mut worker), Event::Closed(Closed::Idle));
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(2900) && waited < Duration::from_secs(8),
        "{waited:?}"
    );

    // A dropped worker closes its connection: the thread ends by itself.
    let worker = Worker::spawn(memory(Driver::Sqlite, Options::default()), || {});
    drop(worker);
}

fn names<T>(items: &[T], name: impl Fn(&T) -> &str) -> Vec<&str> {
    items.iter().map(name).collect()
}

fn table<'a>(schema: &'a Schema, name: &str) -> &'a Table {
    schema
        .table(name)
        .unwrap_or_else(|| panic!("no table {name}"))
}

fn column_names(table: &Table) -> Vec<&str> {
    names(&table.columns, |column| &column.name)
}

#[test]
fn sqlite_says_what_it_holds() {
    let mut session = open(Driver::Sqlite, &Target::Memory, &Options::default());
    for sql in [
        "create table customers (id integer primary key autoincrement, name text not null, \
         email varchar(80) unique, tier text default 'free' check (tier in ('free', 'paid')), \
         shout text generated always as (upper(name)) virtual)",
        "create table orders (id integer primary key, \
         customer_id integer references customers on delete cascade, total decimal(10,2), \
         a int, b int, foreign key (a, b) references pairs (a, b) on update set null)",
        "create index orders_by_customer on orders (customer_id, total desc)",
        "create unique index orders_doubled on orders (total * 2)",
        "create table pairs (a int, b int, note text, primary key (b, a)) without rowid",
        "create table hides (rowid text, _rowid_ text, v int)",
        "create view big as select id, total as sum from orders where total > 10",
        "create trigger orders_touch after insert on orders begin select 1; end",
        "create virtual table docs using fts5(body)",
        "attach ':memory:' as extra",
        "create table extra.notes (id integer primary key, body)",
    ] {
        session.run(sql, 500).unwrap();
    }
    let catalog = session.introspect(&[]).unwrap();
    assert_eq!(
        names(&catalog.schemas, |schema| &schema.name),
        ["main", "extra"],
        "no `temp` while it is empty"
    );
    let main = catalog.schema("main").unwrap();
    assert!(main.current && main.loaded && !main.system);
    assert_eq!(main.database, None);

    let customers = table(main, "customers");
    assert_eq!(customers.kind, TableKind::Table);
    assert_eq!(
        column_names(customers),
        ["id", "name", "email", "tier", "shout"]
    );
    let name = customers.column("name").unwrap();
    assert!(name.not_null && !name.generated);
    assert_eq!(name.type_name, "TEXT");
    assert_eq!(customers.column("email").unwrap().type_name, "varchar(80)");
    assert_eq!(
        customers.column("tier").unwrap().default.as_deref(),
        Some("'free'")
    );
    assert!(customers.column("shout").unwrap().generated);
    let keys: Vec<(bool, &[String])> = customers
        .keys
        .iter()
        .map(|key| (key.primary, key.columns.as_slice()))
        .collect();
    assert_eq!(
        keys,
        [
            (true, &["id".to_string()][..]),
            (false, &["email".to_string()][..])
        ]
    );
    assert_eq!(customers.row_id.as_deref(), Some("rowid"));
    assert!(
        customers.source.as_deref().unwrap().contains("check (tier"),
        "the source has the check"
    );
    assert!(customers.indexes.is_empty(), "a key's own index is not one");

    let orders = table(main, "orders");
    assert_eq!(orders.foreign_keys.len(), 2);
    let to_customers = orders
        .foreign_keys
        .iter()
        .find(|key| key.table == "customers")
        .unwrap();
    assert_eq!(to_customers.columns, ["customer_id"]);
    assert!(
        to_customers.to.is_empty(),
        "the reference names no column: the primary key"
    );
    assert_eq!(to_customers.on_delete.as_deref(), Some("CASCADE"));
    assert_eq!(to_customers.on_update, None);
    let to_pairs = orders
        .foreign_keys
        .iter()
        .find(|key| key.table == "pairs")
        .unwrap();
    assert_eq!(to_pairs.columns, ["a", "b"]);
    assert_eq!(to_pairs.to, ["a", "b"]);
    assert_eq!(to_pairs.on_update.as_deref(), Some("SET NULL"));
    assert_eq!(
        names(&orders.indexes, |index| &index.name),
        ["orders_by_customer", "orders_doubled"]
    );
    assert_eq!(orders.indexes[0].columns, ["customer_id", "total"]);
    assert!(!orders.indexes[0].unique);
    assert_eq!(orders.indexes[1].columns, [EXPRESSION]);
    assert!(orders.indexes[1].unique);
    assert!(orders.indexes[1]
        .source
        .as_deref()
        .unwrap()
        .contains("total * 2"));
    assert_eq!(
        names(&orders.triggers, |trigger| &trigger.name),
        ["orders_touch"]
    );

    let pairs = table(main, "pairs");
    assert_eq!(
        pairs.primary_key().unwrap().columns,
        ["b", "a"],
        "in the key's order"
    );
    assert_eq!(pairs.row_id, None, "WITHOUT ROWID");
    assert_eq!(
        table(main, "hides").row_id.as_deref(),
        Some("oid"),
        "the alias no column hides"
    );

    let big = table(main, "big");
    assert_eq!(big.kind, TableKind::View);
    assert_eq!(column_names(big), ["id", "sum"]);
    assert_eq!(big.row_id, None);

    let docs = table(main, "docs");
    assert_eq!(docs.kind, TableKind::Virtual);
    assert_eq!(column_names(docs), ["body"], "without the hidden columns");
    assert!(!docs.system);
    assert!(table(main, "docs_data").system, "a shadow table");
    assert!(table(main, "sqlite_sequence").system);

    assert_eq!(
        names(&catalog.schema("extra").unwrap().tables, |table| &table
            .name),
        ["notes", "sqlite_schema"]
    );

    // Only what was chosen is loaded; the rest is named.
    session.run("create temp table scratch (x)", 500).unwrap();
    let part = session.introspect(&["extra".to_string()]).unwrap();
    let loaded: Vec<(&str, bool, usize)> = part
        .schemas
        .iter()
        .map(|schema| (schema.name.as_str(), schema.loaded, schema.tables.len()))
        .collect();
    assert_eq!(
        loaded,
        [("main", false, 0), ("temp", false, 0), ("extra", true, 2)]
    );
    let merged = catalog.refreshed(part);
    assert_eq!(
        merged.schema("main").unwrap().tables.len(),
        main.tables.len()
    );
    assert!(!merged.schema("temp").unwrap().loaded);
}

#[test]
fn sqlite_leaves_out_only_what_it_cannot_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.db");
    let mut session = open(
        Driver::Sqlite,
        &Target::File(path.clone()),
        &Options::default(),
    );
    for sql in [
        "create table t (a int, b int)",
        "create view v as select a, b from t",
        "alter table t rename to moved",
        "pragma writable_schema = on",
        "update sqlite_master set sql = 'CREATE VIEW v as select a, b from gone' where name = 'v'",
    ] {
        session.run(sql, 500).unwrap();
    }
    drop(session);
    let mut session = open(Driver::Sqlite, &Target::File(path), &Options::default());
    let catalog = session.introspect(&[]).unwrap();
    let main = catalog.schema("main").unwrap();
    assert_eq!(column_names(table(main, "moved")), ["a", "b"]);
    let broken = table(main, "v");
    assert_eq!(broken.kind, TableKind::View);
    assert!(broken.columns.is_empty(), "a view that no longer compiles");
    assert!(broken.source.is_some());
}

#[cfg(feature = "duckdb")]
#[test]
fn duckdb_says_what_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other.duckdb");
    let mut session = open(Driver::Duckdb, &Target::Memory, &Options::default());
    for sql in [
        "create schema app".to_string(),
        "create table app.customers (id integer primary key, name varchar not null, \
         email varchar unique, tier varchar default 'free' check (tier in ('free', 'paid')), \
         shout varchar generated always as (upper(name)))"
            .to_string(),
        "create table app.orders (id integer primary key, \
         customer_id integer references app.customers (id), total decimal(10,2), \
         tags varchar[])"
            .to_string(),
        "create index orders_by_customer on app.orders (customer_id, total)".to_string(),
        "create view app.big as select id, total from app.orders where total > 10".to_string(),
        "create sequence app.numbers".to_string(),
        "create macro app.twice(x) as x * 2".to_string(),
        "create macro app.firsts(n) as table select * from app.orders limit n".to_string(),
        "comment on table app.customers is 'people'".to_string(),
        "comment on column app.customers.name is 'as given'".to_string(),
        "create table loose (x int)".to_string(),
        format!("attach '{}' as other", other.display()),
        "create table other.main.far (id int)".to_string(),
    ] {
        session.run(&sql, 500).unwrap();
    }
    let catalog = session.introspect(&[]).unwrap();
    let keys: Vec<(String, bool, bool, bool)> = catalog
        .schemas
        .iter()
        .map(|schema| (schema.key(), schema.loaded, schema.system, schema.current))
        .collect();
    assert_eq!(
        keys,
        [
            ("memory:app".to_string(), true, false, false),
            ("memory:main".to_string(), true, false, true),
            ("other:main".to_string(), true, false, false),
            ("system:information_schema".to_string(), false, true, false),
            ("system:main".to_string(), false, true, false),
            ("system:pg_catalog".to_string(), false, true, false),
        ],
        "no `temp` while it is empty"
    );
    let app = catalog.schema("memory:app").unwrap();
    assert_eq!(
        names(&app.tables, |table| &table.name),
        ["big", "customers", "orders"]
    );

    let customers = table(app, "customers");
    assert_eq!(customers.comment.as_deref(), Some("people"));
    assert_eq!(
        column_names(customers),
        ["id", "name", "email", "tier", "shout"]
    );
    let name = customers.column("name").unwrap();
    assert!(name.not_null);
    assert_eq!(name.type_name, "VARCHAR");
    assert_eq!(name.comment.as_deref(), Some("as given"));
    assert!(customers.column("id").unwrap().not_null);
    assert_eq!(
        customers.column("tier").unwrap().default.as_deref(),
        Some("'free'")
    );
    let shout = customers.column("shout").unwrap();
    assert!(shout.generated);
    assert_eq!(shout.default, None);
    let keys: Vec<(bool, &[String])> = customers
        .keys
        .iter()
        .map(|key| (key.primary, key.columns.as_slice()))
        .collect();
    assert_eq!(
        keys,
        [
            (true, &["id".to_string()][..]),
            (false, &["email".to_string()][..])
        ]
    );
    assert_eq!(customers.checks.len(), 1);
    assert!(customers.checks[0].expression.contains("tier IN"));
    assert!(customers
        .source
        .as_deref()
        .unwrap()
        .starts_with("CREATE TABLE"));
    assert_eq!(customers.row_id, None);

    let orders = table(app, "orders");
    assert_eq!(orders.column("total").unwrap().type_name, "DECIMAL(10,2)");
    assert_eq!(orders.column("tags").unwrap().type_name, "VARCHAR[]");
    assert_eq!(orders.foreign_keys.len(), 1);
    assert_eq!(orders.foreign_keys[0].columns, ["customer_id"]);
    assert_eq!(orders.foreign_keys[0].table, "customers");
    assert_eq!(orders.foreign_keys[0].to, ["id"]);
    assert_eq!(orders.indexes.len(), 1);
    assert_eq!(orders.indexes[0].name, "orders_by_customer");
    assert_eq!(orders.indexes[0].columns, ["customer_id", "total"]);

    let big = table(app, "big");
    assert_eq!(big.kind, TableKind::View);
    assert_eq!(column_names(big), ["id", "total"]);
    assert!(big.source.as_deref().unwrap().contains("total > 10"));

    assert_eq!(app.sequences, ["numbers"]);
    let routines: Vec<(&str, RoutineKind, &str, Option<&str>)> = app
        .routines
        .iter()
        .map(|routine| {
            (
                routine.name.as_str(),
                routine.kind,
                routine.arguments.as_str(),
                routine.returns.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        routines,
        [
            ("firsts", RoutineKind::Macro, "n", Some("TABLE")),
            ("twice", RoutineKind::Macro, "x", None),
        ]
    );
    assert_eq!(
        names(&catalog.schema("other:main").unwrap().tables, |table| {
            &table.name
        }),
        ["far"]
    );

    // A system schema is read when it is asked for; `temp` shows once used.
    session
        .run("create temp table scratch (x int)", 500)
        .unwrap();
    let part = session
        .introspect(&["system:information_schema".to_string()])
        .unwrap();
    let information = part.schema("system:information_schema").unwrap();
    assert!(information.loaded);
    assert!(!table(information, "columns").columns.is_empty());
    assert!(!part.schema("memory:app").unwrap().loaded);
    assert!(part.schema("temp:main").is_some());
}

#[test]
fn a_worker_reads_the_catalog_between_statements() {
    let mut worker = Worker::spawn(
        Open {
            driver: Driver::Sqlite,
            target: Target::Memory,
            options: Options::default(),
            auth: Auth::None,
            password: None,
            home: None,
        },
        || {},
    );
    let wait = |worker: &mut Worker| worker.wait(Duration::from_secs(10)).expect("an event");
    assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
    worker.run("create table t (a integer primary key, b text)", 500);
    let asked = worker.introspect(&[]);
    worker.run("drop table t", 500);
    assert!(matches!(wait(&mut worker), Event::Ran { .. }));
    match wait(&mut worker) {
        Event::Introspected { id, result, .. } => {
            assert_eq!(id, asked);
            let catalog: Catalog = result.unwrap();
            let main = catalog.schema("main").unwrap();
            assert_eq!(column_names(table(main, "t")), ["a", "b"]);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(wait(&mut worker), Event::Ran { .. }));
    worker.close();
    assert_eq!(wait(&mut worker), Event::Closed(Closed::Asked));
}

fn manual() -> Options {
    Options {
        transactions: weep_db::Transactions::Manual,
        ..Options::default()
    }
}

fn count(session: &mut Session, sql: &str) -> String {
    texts(&rows(session, sql))[0][0].clone()
}

#[test]
fn manual_transactions_wait_for_a_commit() {
    use weep_db::{Ended, TransactionState as State, Transactions};
    for driver in drivers() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = open(
            driver.clone(),
            &Target::File(dir.path().join("t.db")),
            &manual(),
        );
        assert_eq!(session.transactions(), Transactions::Manual);
        assert_eq!(session.transaction(), State::Idle);
        assert_eq!(session.commit().unwrap(), Ended::Nothing, "{driver:?}");

        // The first statement opens one; a rollback takes it all back.
        session
            .run("create table t (a integer primary key)", 500)
            .unwrap();
        assert_eq!(session.transaction(), State::Open, "{driver:?}");
        session.run("insert into t values (1)", 500).unwrap();
        assert_eq!(session.rollback().unwrap(), Ended::RolledBack);
        assert_eq!(session.transaction(), State::Idle);
        assert!(session.run("select * from t", 500).is_err(), "{driver:?}");
        assert_eq!(session.rollback().unwrap(), Ended::RolledBack);

        // A commit keeps it.
        session
            .run("create table t (a integer primary key)", 500)
            .unwrap();
        session.run("insert into t values (1)", 500).unwrap();
        assert_eq!(session.commit().unwrap(), Ended::Committed);
        assert_eq!(session.transaction(), State::Idle);
        // The mode is not changed under an open transaction.
        session.run("insert into t values (2)", 500).unwrap();
        assert!(session.set_transactions(Transactions::Auto).is_err());
        assert_eq!(session.transactions(), Transactions::Manual);

        // A failing statement: SQLite takes back the statement alone,
        // DuckDB aborts the transaction, and a commit then rolls back.
        assert!(session.run("insert into t values (2)", 500).is_err());
        match driver {
            Driver::Sqlite => {
                assert_eq!(session.transaction(), State::Open);
                assert_eq!(session.commit().unwrap(), Ended::Committed);
                assert_eq!(count(&mut session, "select count(*) from t"), "2");
            }
            _ => {
                assert_eq!(session.transaction(), State::Failed);
                assert_eq!(session.commit().unwrap(), Ended::RolledBack);
                assert_eq!(count(&mut session, "select count(*) from t"), "1");
            }
        }
        session.rollback().unwrap();

        // A statement the database refuses inside a transaction opens none.
        if driver == Driver::Sqlite {
            session.run("vacuum", 500).unwrap();
            assert_eq!(session.transaction(), State::Idle);
        }

        // The user's own BEGIN and COMMIT, in manual mode too.
        session.run("begin", 500).unwrap();
        assert_eq!(session.transaction(), State::Open);
        session.run("insert into t values (3)", 500).unwrap();
        session.run("commit", 500).unwrap();
        assert_eq!(session.transaction(), State::Idle, "{driver:?}");
        session.set_transactions(Transactions::Auto).unwrap();
        let kept = if driver == Driver::Sqlite { "3" } else { "2" };
        assert_eq!(count(&mut session, "select count(*) from t"), kept);
        assert_eq!(session.transaction(), State::Idle);
    }
}

#[test]
fn a_users_own_transaction_works_in_auto_mode() {
    use weep_db::{Ended, TransactionState as State};
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &Options::default());
        session.run("create table t (a integer)", 500).unwrap();
        assert_eq!(session.transaction(), State::Idle);
        session.run("BEGIN TRANSACTION", 500).unwrap();
        assert_eq!(session.transaction(), State::Open, "{driver:?}");
        session.run("insert into t values (1)", 500).unwrap();
        session.run("rollback", 500).unwrap();
        assert_eq!(session.transaction(), State::Idle);
        assert_eq!(count(&mut session, "select count(*) from t"), "0");
        // One the user began is ended by the session's rollback too.
        session.run("begin", 500).unwrap();
        session.run("insert into t values (1)", 500).unwrap();
        assert_eq!(session.rollback().unwrap(), Ended::RolledBack);
        assert_eq!(count(&mut session, "select count(*) from t"), "0");
        // A BEGIN inside one fails: SQLite leaves the transaction open,
        // DuckDB aborts it.
        session.run("begin", 500).unwrap();
        assert!(session.run("begin", 500).is_err(), "{driver:?}");
        let state = if driver == Driver::Sqlite {
            State::Open
        } else {
            State::Failed
        };
        assert_eq!(session.transaction(), state, "{driver:?}");
        assert_eq!(session.rollback().unwrap(), Ended::RolledBack);
        assert_eq!(session.transaction(), State::Idle);
        assert_eq!(session.notices(), []);
    }
}

#[test]
fn a_worker_commits_rolls_back_and_says_where_the_transaction_is() {
    use weep_db::{Ended, TransactionState as State, Transactions};
    for driver in drivers() {
        let mut worker = Worker::spawn(memory(driver.clone(), manual()), || {});
        assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
        let first = worker.run("create table t (a integer)", 500);
        assert!(matches!(wait(&mut worker), Event::Ran { id, result: Ok(_), .. } if id == first));
        let open = |state| Event::Transaction {
            mode: Transactions::Manual,
            state,
        };
        assert_eq!(wait(&mut worker), open(State::Open));
        let commit = worker.commit();
        match wait(&mut worker) {
            Event::Ended { id, result, .. } => {
                assert_eq!((id, result), (commit, Ok(Ended::Committed)));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(wait(&mut worker), open(State::Idle));

        worker.set_transactions(Transactions::Auto);
        let auto = |state| Event::Transaction {
            mode: Transactions::Auto,
            state,
        };
        assert_eq!(wait(&mut worker), auto(State::Idle));
        worker.run("begin", 500);
        assert!(matches!(
            wait(&mut worker),
            Event::Ran { result: Ok(_), .. }
        ));
        assert_eq!(wait(&mut worker), auto(State::Open));
        // Refused while it is open: the mode stays.
        worker.set_transactions(Transactions::Manual);
        assert_eq!(wait(&mut worker), auto(State::Open));
        let rollback = worker.rollback();
        match wait(&mut worker) {
            Event::Ended { id, result, .. } => {
                assert_eq!((id, result), (rollback, Ok(Ended::RolledBack)));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(wait(&mut worker), auto(State::Idle));
        worker.close();
        assert_eq!(wait(&mut worker), Event::Closed(Closed::Asked));
    }
}

/// The console's way through a file: the statement at the caret, run, and
/// its error placed back in the file.
#[test]
fn a_console_runs_the_statement_at_the_caret() {
    use weep_db::log::{line_column, Log, Sent};
    use weep_db::script;
    let file =
        "create table t (a integer);\n\ninsert into t values (1), (2);\n\nselect a, nope from t;\n";
    let driver = Driver::Sqlite;
    let mut session = open(driver.clone(), &Target::Memory, &Options::default());
    let statements = script::split(file, &driver);
    let mut log = Log::default();
    for (id, statement) in statements.iter().enumerate() {
        let caret = statement.range.start + 2;
        let at = script::at_caret(file, &statements, caret).unwrap();
        assert_eq!(&statements[at], statement);
        let sql = statement.text(file);
        let started = Instant::now();
        let result = session.run(sql, 500);
        let sent = Sent {
            connection: "mem".to_string(),
            sql: sql.to_string(),
            start: Some(statement.range.start),
        };
        log.ran(
            id as u64,
            &sent,
            &result,
            started.elapsed(),
            std::time::SystemTime::now(),
        );
    }
    let entries: Vec<_> = log.entries().collect();
    assert_eq!(entries.len(), 3);
    assert!(entries[1]
        .words(Some(file))
        .starts_with("2 rows changed in "));
    let last = entries[2];
    assert!(last.failed());
    assert_eq!(
        last.heading().as_deref(),
        Some("mem> select a, nope from t")
    );
    let weep_db::log::What::Ran {
        result: Err(failure),
        ..
    } = &last.what
    else {
        panic!("{last:?}");
    };
    // SQLite places a missing column's error at nothing; where it does
    // place one, it is in the file's terms.
    if let Some(at) = failure.at {
        assert_eq!(line_column(file, at).0, 5);
    }
}

fn kept(session: &mut Session, key: u64, sql: &str, limit: usize) -> ResultSet {
    match session.run_kept(key, sql, limit).unwrap() {
        Outcome::Rows(rows) => rows,
        other => panic!("{sql}: {other:?}"),
    }
}

fn numbers(result: &ResultSet) -> Vec<i64> {
    result
        .rows
        .iter()
        .map(|row| match &row[0] {
            Value::Int(n) => *n,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_kept_result_gives_its_later_pages_without_running_again() {
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &Options::default());
        session.run("create table n (v integer)", 500).unwrap();
        session
            .run(
                "insert into n with recursive c(x) as \
                 (select 1 union all select x + 1 from c where x < 2500) select x from c",
                500,
            )
            .unwrap();
        // A volatile column: run again, the statement would give other values.
        let sql = "select v, random() as r from n order by v";
        let first = kept(&mut session, 1, sql, 1000);
        assert!(first.more, "{driver:?}");
        assert_eq!(numbers(&first)[..3], [1, 2, 3]);
        assert_eq!(session.kept(), [1]);
        let second = session.fetch(1, 1000, 1000).unwrap();
        assert_eq!(numbers(&second)[0], 1001, "{driver:?}");
        assert!(second.more);
        // An earlier page again: the same rows, the same random values.
        let again = session.fetch(1, 0, 1000).unwrap();
        assert_eq!(again.rows, first.rows, "{driver:?}");
        // A count reads it to its end; the last page follows.
        assert_eq!(session.count(1).unwrap(), 2500);
        let last = session.fetch(1, 2000, 1000).unwrap();
        assert_eq!(numbers(&last).len(), 500);
        assert!(!last.more);
        assert_eq!(numbers(&last)[499], 2500);
        // Another statement meanwhile leaves it as it was (DuckDB reads
        // it whole first: it runs nothing beside an open result).
        assert_eq!(count(&mut session, "select count(*) from n"), "2500");
        assert_eq!(session.fetch(1, 1000, 2).unwrap().rows, second.rows[..2]);
        // A result that fits its first page is not kept.
        kept(&mut session, 2, "select v from n where v < 10", 1000);
        assert_eq!(session.kept(), [1]);
        // Run again under its key: the old one is gone.
        let fresh = kept(&mut session, 1, "select v from n order by v desc", 10);
        assert_eq!(numbers(&fresh)[0], 2500);
        assert_eq!(numbers(&session.fetch(1, 10, 1).unwrap()), [2490]);
        session.discard(1);
        assert!(session.kept().is_empty());
        let closed = session.fetch(1, 0, 10).unwrap_err();
        assert_eq!(closed.message, weep_db::session::CLOSED_RESULT);
    }
}

#[test]
fn two_kept_results_and_a_write_that_gives_rows() {
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &Options::default());
        session
            .run("create table t (id integer primary key, v integer)", 500)
            .unwrap();
        let values: Vec<String> = (1..=30).map(|i| format!("({i}, {i})")).collect();
        // A write's every row is kept: it ran to its end at once.
        let written = kept(
            &mut session,
            7,
            &format!("insert into t values {} returning id", values.join(", ")),
            10,
        );
        assert_eq!(written.rows.len(), 10, "{driver:?}");
        assert!(written.more);
        assert_eq!(session.count(7).unwrap(), 30);
        assert_eq!(numbers(&session.fetch(7, 20, 10).unwrap()).len(), 10);
        // It committed (auto mode), and nothing is left open.
        assert_eq!(session.transaction(), weep_db::TransactionState::Idle);
        // Two tabs' results side by side.
        kept(&mut session, 1, "select id from t order by id", 5);
        kept(&mut session, 2, "select id from t order by id desc", 5);
        assert_eq!(numbers(&session.fetch(1, 5, 1).unwrap()), [6]);
        assert_eq!(numbers(&session.fetch(2, 5, 1).unwrap()), [25]);
        // A definition while one is open (SQLite would refuse to drop a
        // table a statement still reads): the open ones are read first.
        session.run("drop table t", 500).unwrap();
        assert_eq!(numbers(&session.fetch(1, 29, 5).unwrap()), [30]);
        assert_eq!(session.count(2).unwrap(), 30);
    }
}

#[test]
fn the_transaction_state_is_asked_of_the_database() {
    use weep_db::TransactionState as State;
    for driver in drivers() {
        let mut session = open(driver.clone(), &Target::Memory, &Options::default());
        session
            .run("create table t (a integer unique)", 500)
            .unwrap();
        // Where an error leaves a transaction is the database's to say:
        // SQLite's `OR ROLLBACK` ends it, DuckDB's error aborts it.
        session.run("begin", 500).unwrap();
        session.run("insert into t values (1)", 500).unwrap();
        let (sql, expected) = match driver {
            Driver::Sqlite => ("insert or rollback into t values (1)", State::Idle),
            _ => ("insert into t values (1)", State::Failed),
        };
        assert!(session.run(sql, 500).is_err(), "{driver:?}");
        assert_eq!(session.transaction(), expected, "{driver:?}");
        session.rollback().unwrap();
        assert_eq!(session.transaction(), State::Idle);
        // A kept result while a transaction is open keeps the state.
        session.run("begin", 500).unwrap();
        session
            .run("insert into t values (2), (3), (4)", 500)
            .unwrap();
        kept(&mut session, 1, "select a from t", 1);
        assert_eq!(session.transaction(), State::Open, "{driver:?}");
        assert_eq!(numbers(&session.fetch(1, 1, 5).unwrap()).len(), 2);
        session.commit().unwrap();
        assert_eq!(session.transaction(), State::Idle);
        // Closing with one open rolls it back, and says so.
        session.run("begin", 500).unwrap();
        assert!(session.close().is_some());
    }
}

#[test]
fn a_worker_pages_counts_and_says_a_transaction_was_rolled_back_at_the_close() {
    for driver in drivers() {
        let mut worker = Worker::spawn(memory(driver.clone(), Options::default()), || {});
        assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
        let ran = worker.run_kept(
            3,
            "with recursive c(x) as (select 1 union all select x + 1 from c where x < 1200) \
             select x from c",
            500,
        );
        let fetch = worker.fetch(3, 1000, 500);
        let count = worker.count(3);
        worker.discard(3);
        let gone = worker.fetch(3, 0, 1);
        let mut seen = Vec::new();
        while seen.len() < 4 {
            match wait(&mut worker) {
                Event::Ran { id, result, .. } => {
                    assert_eq!(id, ran);
                    let Ok(Outcome::Rows(page)) = result else {
                        panic!("{result:?}")
                    };
                    assert!(page.more);
                    seen.push("ran");
                }
                Event::Fetched { id, result, .. } if id == fetch => {
                    let page = result.unwrap();
                    assert_eq!(page.rows.len(), 200, "{driver:?}");
                    assert!(!page.more);
                    seen.push("fetched");
                }
                Event::Counted { id, result, .. } => {
                    assert_eq!((id, result), (count, Ok(1200)));
                    seen.push("counted");
                }
                Event::Fetched { id, result, .. } => {
                    assert_eq!(id, gone);
                    assert!(result.is_err());
                    seen.push("gone");
                }
                Event::Transaction { .. } | Event::Notice { .. } => {}
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(seen, ["ran", "fetched", "counted", "gone"]);
        worker.run("begin", 500);
        worker.close();
        let mut events = Vec::new();
        loop {
            let event = wait(&mut worker);
            let last = matches!(event, Event::Closed(_));
            events.push(event);
            if last {
                break;
            }
        }
        let n = events.len();
        assert!(matches!(events[n - 2], Event::RolledBack), "{events:?}");
        assert_eq!(events[n - 1], Event::Closed(Closed::Asked));
    }
}
