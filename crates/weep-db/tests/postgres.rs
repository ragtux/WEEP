//! The PostgreSQL session against a real server: a scratch cluster this test
//! makes in a temporary folder and stops at its end. It needs `initdb` and
//! `postgres` on `PATH` and is skipped without them
//! (`nix-shell -p postgresql cargo rustc gcc --run 'cargo test -p weep-db --test postgres'`).

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use weep_db::catalog::{RoutineKind, TableKind};
use weep_db::{
    Auth, Closed, Connection, Credentials, Driver, ErrorKind, Event, Isolation, Local, Open,
    Options, Origin, Outcome, ResultSet, ServerTarget, Session, Ssl, Target, Value, Worker,
};

const PASSWORD: &str = "s3cret pass'word";

struct Server {
    child: Child,
    port: u16,
    _dir: tempfile::TempDir,
    dir: PathBuf,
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
    let dir = holder.path().to_path_buf();
    let data = dir.join("data");
    let pwfile = dir.join("pw");
    std::fs::write(&pwfile, format!("{PASSWORD}\n")).unwrap();
    let made = Command::new("initdb")
        .arg("-D")
        .arg(&data)
        .args([
            "-U",
            "weep",
            "--auth=scram-sha-256",
            "-E",
            "UTF8",
            "--no-sync",
            "--locale=C",
        ])
        .arg(format!("--pwfile={}", pwfile.display()))
        .env("TZ", "UTC")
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
        .args(["-p", &port.to_string()])
        .args([
            "-c",
            "listen_addresses=127.0.0.1",
            "-c",
            "fsync=off",
            "-c",
            "timezone=UTC",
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
        dir,
    })
}

fn target(server: &Server) -> Target {
    Target::Server(Box::new(ServerTarget {
        host: "127.0.0.1".to_string(),
        port: server.port,
        database: Some("postgres".to_string()),
        user: Some("weep".to_string()),
        ..ServerTarget::default()
    }))
}

fn password() -> Credentials<'static> {
    Credentials {
        auth: Auth::Password,
        password: Some(PASSWORD),
    }
}

fn open(server: &Server, options: &Options) -> Session {
    Session::open(&Driver::Postgresql, &target(server), options, &password()).unwrap()
}

/// The server takes a moment to accept connections.
fn wait_until_up(server: &Server) {
    let started = Instant::now();
    loop {
        match Session::open(
            &Driver::Postgresql,
            &target(server),
            &Options::default(),
            &password(),
        ) {
            Ok(_) => return,
            Err(e) if started.elapsed() > Duration::from_secs(30) => panic!("no server: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn rows(session: &mut Session, sql: &str) -> ResultSet {
    match session.run(sql, 500).unwrap() {
        Outcome::Rows(rows) => rows,
        other => panic!("{sql}: {other:?}"),
    }
}

fn one(session: &mut Session, sql: &str) -> String {
    rows(session, sql).rows[0][0].to_string()
}

fn origin(table: &str, column: &str) -> Option<Origin> {
    Some(Origin {
        schema: Some("app".to_string()),
        table: table.to_string(),
        column: column.to_string(),
    })
}

#[test]
fn postgres_sessions() {
    let Some(server) = start() else {
        eprintln!("skipped: no `initdb` and `postgres` on PATH");
        return;
    };
    wait_until_up(&server);
    connecting(&server);
    statements(&server);
    origins(&server);
    pages_and_cancel(&server);
    options(&server);
    pgpass(&server);
    from_a_connection_file(&server);
    worker(&server);
    catalog(&server);
    transactions(&server);
    notices(&server);
    kept_results(&server);
}

fn connecting(server: &Server) {
    let mut session = open(server, &Options::default());
    let info = session.info().unwrap();
    assert_eq!(info.product, "PostgreSQL");
    assert!(
        info.version
            .split('.')
            .all(|part| part.parse::<u32>().is_ok()),
        "{}",
        info.version
    );
    assert!(session.ping().unwrap() < Duration::from_secs(2));
    assert_eq!(
        one(&mut session, "select current_setting('application_name')"),
        "WEEP"
    );

    // A wrong password and a missing one are both the user's to put right.
    let wrong = Credentials {
        auth: Auth::Password,
        password: Some("wrong"),
    };
    let error = Session::open(
        &Driver::Postgresql,
        &target(server),
        &Options::default(),
        &wrong,
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, ErrorKind::Auth, "{error}");
    assert_eq!(error.code.as_deref(), Some("28P01"));
    for none in [
        Credentials::default(),
        Credentials {
            auth: Auth::None,
            password: Some(PASSWORD),
        },
    ] {
        let error = Session::open(
            &Driver::Postgresql,
            &target(server),
            &Options::default(),
            &none,
        )
        .err()
        .unwrap();
        assert_eq!(error.kind, ErrorKind::Auth, "{error}");
    }

    // Nobody listening: the cause is in the message.
    let dead = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let Target::Server(mut nowhere) = target(server) else {
        unreachable!()
    };
    nowhere.port = dead;
    let error = Session::open(
        &Driver::Postgresql,
        &Target::Server(nowhere),
        &Options::default(),
        &password(),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, ErrorKind::Other);
    assert!(error.message.to_lowercase().contains("refused"), "{error}");

    // What is not built says so instead of connecting in the clear.
    let Target::Server(mut encrypted) = target(server) else {
        unreachable!()
    };
    encrypted.ssl = Some(Ssl::default());
    let error = Session::open(
        &Driver::Postgresql,
        &Target::Server(encrypted),
        &Options::default(),
        &password(),
    )
    .err()
    .unwrap();
    assert!(error.message.contains("not built yet"), "{error}");

    // Through the socket's folder too.
    let Target::Server(mut socket) = target(server) else {
        unreachable!()
    };
    socket.host = server.dir.to_string_lossy().into_owned();
    let mut session = Session::open(
        &Driver::Postgresql,
        &Target::Server(socket),
        &Options::default(),
        &password(),
    )
    .unwrap();
    assert_eq!(one(&mut session, "select 1"), "1");
}

fn statements(server: &Server) {
    let mut session = open(server, &Options::default());
    for sql in [
        "create schema app",
        "create table app.customers (id integer primary key, name text not null, email varchar(80))",
        "create table app.orders (id integer primary key, customer_id integer references app.customers, total numeric(10,2))",
        "create view app.big as select id, total from app.orders where total > 10",
    ] {
        assert_eq!(session.run(sql, 500).unwrap(), Outcome::Done, "{sql}");
    }
    assert_eq!(
        session
            .run(
                "insert into app.customers values (1, 'Ann', 'ann@example.com'), (2, 'Bob', null)",
                500
            )
            .unwrap(),
        Outcome::Changed(2)
    );
    assert_eq!(
        session
            .run(
                "insert into app.orders values (10, 1, 12.50), (11, 1, 3), (12, 2, 99.99)",
                500
            )
            .unwrap(),
        Outcome::Changed(3)
    );
    assert_eq!(
        session
            .run("update app.orders set total = total where id > 100", 500)
            .unwrap(),
        Outcome::Changed(0)
    );

    let result = rows(
        &mut session,
        "select true as b, 7::int2 as i2, -7::int8 as i8, 1.5::float8 as f, 12.50::numeric(10,2) as n,
                'text'::text as t, 'ab'::varchar(20) as v, 'x'::char(3) as c, '\\x00ff'::bytea as bytes,
                date '2026-12-03' as d, timestamptz '2026-12-03 12:34:56+00' as ts,
                interval '1 year 2 months 3 days 4 hours' as span,
                '{\"a\": [1, 2]}'::jsonb as j, array[1, 2, null] as arr,
                '6f0c2a9e-1111-4222-8333-444455556666'::uuid as u, null::int4 as nothing",
    );
    assert_eq!(
        result.rows[0],
        [
            Value::Bool(true),
            Value::Int(7),
            Value::Int(-7),
            Value::Float(1.5),
            Value::Number("12.50".to_string()),
            Value::Text("text".to_string()),
            Value::Text("ab".to_string()),
            Value::Text("x  ".to_string()),
            Value::Bytes(vec![0, 255]),
            Value::Other("2026-12-03".to_string()),
            Value::Other("2026-12-03 12:34:56+00".to_string()),
            Value::Other("1 year 2 mons 3 days 04:00:00".to_string()),
            Value::Other("{\"a\": [1, 2]}".to_string()),
            Value::Other("{1,2,NULL}".to_string()),
            Value::Other("6f0c2a9e-1111-4222-8333-444455556666".to_string()),
            Value::Null,
        ]
    );
    let types: Vec<&str> = result
        .columns
        .iter()
        .map(|c| c.type_name.as_str())
        .collect();
    assert_eq!(
        types,
        [
            "bool",
            "int2",
            "int8",
            "float8",
            "numeric(10,2)",
            "text",
            "varchar(20)",
            "char(3)",
            "bytea",
            "date",
            "timestamptz",
            "interval",
            "jsonb",
            "int4[]",
            "uuid",
            "int4"
        ]
    );

    // An error has the server's code and the place in the statement.
    let sql = "select * from nowhere";
    let error = session.run(sql, 500).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("42P01"));
    assert_eq!(error.message, "relation \"nowhere\" does not exist");
    assert_eq!(error.position, Some(sql.find("nowhere").unwrap()));
    assert_eq!(
        error.to_string(),
        "[42P01] relation \"nowhere\" does not exist"
    );
    let error = session
        .run("insert into app.customers values (1, 'Again', null)", 500)
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("23505"));
    assert!(session.run("select 1; select 2", 500).is_err());
    // The session goes on after each.
    assert_eq!(one(&mut session, "select count(*) from app.customers"), "2");

    // A COPY through the client is refused before it is sent: the server
    // would turn to the copy protocol, wait for rows that never come (or
    // send rows nothing reads), and the connection would be of no more use.
    for sql in [
        "copy app.customers to stdout",
        "copy (select 1) to stdout with csv",
        "copy app.customers from stdin",
    ] {
        let error = session.run(sql, 500).unwrap_err();
        assert!(error.message.starts_with("COPY ... "), "{error}");
        assert_eq!(error.code, None);
        assert!(session.lost().is_none());
        assert_eq!(one(&mut session, "select count(*) from app.customers"), "2");
    }
    let error = session
        .run_kept(7, "copy app.customers to stdout", 500)
        .unwrap_err();
    assert!(error.message.starts_with("COPY ... TO STDOUT"), "{error}");
    assert_eq!(one(&mut session, "select count(*) from app.customers"), "2");
    // In a startup script too.
    let copying = Options {
        startup_script: Some("copy app.customers from stdin".to_string()),
        ..Options::default()
    };
    let error = Session::open(&Driver::Postgresql, &target(server), &copying, &password())
        .err()
        .expect("refused");
    assert!(error.message.starts_with("COPY ... FROM STDIN"), "{error}");
}

fn origins(server: &Server) {
    let mut session = open(server, &Options::default());
    let result = rows(
        &mut session,
        "select c.name as who, o.total, o.total * 2 as twice, count(*) over () as n
         from app.customers c join app.orders o on o.customer_id = c.id order by o.id",
    );
    let found: Vec<Option<Origin>> = result.columns.iter().map(|c| c.origin.clone()).collect();
    assert_eq!(
        found,
        [
            origin("customers", "name"),
            origin("orders", "total"),
            None,
            None
        ]
    );
    assert_eq!(result.rows.len(), 3);
    // A view's column is the view's: no table to write an edit to.
    let result = rows(&mut session, "select total from app.big");
    assert_eq!(result.columns[0].origin, None);
    // Through a subquery the server still names the table.
    let result = rows(
        &mut session,
        "select x.email from (select * from app.customers) x",
    );
    assert_eq!(result.columns[0].origin, origin("customers", "email"));
    // A rename is seen: the names are learnt again after a statement that may change them.
    session
        .run("alter table app.customers rename column email to mail", 500)
        .unwrap();
    let result = rows(&mut session, "select mail from app.customers");
    assert_eq!(result.columns[0].origin, origin("customers", "mail"));
    session
        .run("alter table app.customers rename column mail to email", 500)
        .unwrap();
}

fn pages_and_cancel(server: &Server) {
    let mut session = open(server, &Options::default());
    // A statement that only reads is stopped once the page is full.
    let started = Instant::now();
    let Outcome::Rows(result) = session
        .run(
            "select i, repeat('x', 200) from generate_series(1, 200000000) i",
            10,
        )
        .unwrap()
    else {
        panic!("rows");
    };
    assert_eq!(result.rows.len(), 10);
    assert!(result.more);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(one(&mut session, "select 7"), "7");
    let Outcome::Rows(result) = session.run("select generate_series(1, 10)", 10).unwrap() else {
        panic!("rows");
    };
    assert!(!result.more, "exactly the limit is not more");

    // One that writes runs to its end whatever the page: nothing is undone.
    session
        .run("create table app.log (n integer)", 500)
        .unwrap();
    let Outcome::Rows(result) = session
        .run(
            "insert into app.log select generate_series(1, 5000) returning n",
            3,
        )
        .unwrap()
    else {
        panic!("rows");
    };
    assert_eq!(result.rows.len(), 3);
    assert!(result.more);
    assert_eq!(one(&mut session, "select count(*) from app.log"), "5000");

    // Cancelled from another thread.
    let canceller = session.canceller();
    let started = Instant::now();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        canceller.cancel();
    });
    let error = session.run("select pg_sleep(30)", 500).unwrap_err();
    stopper.join().unwrap();
    assert_eq!(error.kind, ErrorKind::Cancelled, "{error}");
    assert_eq!(error.code.as_deref(), Some("57014"));
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(one(&mut session, "select 8"), "8");
}

fn options(server: &Server) {
    let options = Options {
        read_only: true,
        isolation: Isolation::Serializable,
        time_zone: Some("Asia/Tokyo".to_string()),
        startup_script: Some("set search_path = app; set statement_timeout = 60000".to_string()),
        ..Options::default()
    };
    let mut session = open(server, &options);
    assert_eq!(one(&mut session, "show timezone"), "Asia/Tokyo");
    assert_eq!(
        one(&mut session, "show transaction_isolation"),
        "serializable"
    );
    assert_eq!(one(&mut session, "show search_path"), "app");
    assert_eq!(one(&mut session, "select count(*) from customers"), "2");
    let error = session
        .run("insert into customers values (3, 'Cy', null)", 500)
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("25006"), "{error}");
    assert_eq!(
        one(&mut session, "select timestamptz '2026-12-03 12:00:00+00'"),
        "2026-12-03 21:00:00+09"
    );
    // A startup script that fails fails the connect.
    let broken = Options {
        startup_script: Some("select * from nowhere".to_string()),
        ..Options::default()
    };
    assert!(Session::open(&Driver::Postgresql, &target(server), &broken, &password()).is_err());
    // The connection's own parameters reach the server; an unknown one is an error.
    let Target::Server(mut named) = target(server) else {
        unreachable!()
    };
    named
        .params
        .insert("application_name".to_string(), "it's mine".to_string());
    named.params.insert(
        "options".to_string(),
        "-c statement_timeout=1234".to_string(),
    );
    let mut session = Session::open(
        &Driver::Postgresql,
        &Target::Server(named.clone()),
        &Options::default(),
        &password(),
    )
    .unwrap();
    assert_eq!(
        one(&mut session, "select current_setting('application_name')"),
        "it's mine"
    );
    assert_eq!(one(&mut session, "show statement_timeout"), "1234ms");
    named
        .params
        .insert("no_such_keyword".to_string(), "1".to_string());
    assert!(Session::open(
        &Driver::Postgresql,
        &Target::Server(named),
        &Options::default(),
        &password()
    )
    .is_err());
}

fn write_private(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn pgpass(server: &Server) {
    let file = server.dir.join("pgpass");
    // This test is the file's only one, so the variable is its own.
    std::env::set_var("PGPASSFILE", &file);
    let from_file = Credentials {
        auth: Auth::Pgpass,
        password: None,
    };
    let escaped = PASSWORD.replace('\\', "\\\\").replace(':', "\\:");
    write_private(
        &file,
        &format!("127.0.0.1:{}:postgres:weep:{escaped}\n", server.port),
    );
    let mut session = Session::open(
        &Driver::Postgresql,
        &target(server),
        &Options::default(),
        &from_file,
    )
    .unwrap();
    assert_eq!(one(&mut session, "select current_user"), "weep");
    // No line for this server: no password, and the user is asked.
    write_private(&file, "elsewhere:5432:*:*:nothing\n");
    let error = Session::open(
        &Driver::Postgresql,
        &target(server),
        &Options::default(),
        &from_file,
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, ErrorKind::Auth);
    std::env::remove_var("PGPASSFILE");
}

fn from_a_connection_file(server: &Server) {
    // A password in the URL is reported, never handed to the driver by the
    // file: it comes from the keyring.
    let connection: Connection = serde_json::from_str(&format!(
        r#"{{"name": "scratch", "driver": "postgresql",
            "url": "postgresql://ignored:in-the-file@127.0.0.1:{}/postgres?application_name=from-url",
            "options": {{"readOnly": true}}}}"#,
        server.port
    ))
    .unwrap();
    assert_eq!(connection.leaks().len(), 1);
    let local = Local {
        user: Some("weep".to_string()),
        ..Local::default()
    };
    let target = connection
        .target(Path::new("/nowhere"), Some(&local))
        .unwrap();
    let mut session = Session::open(
        &connection.driver,
        &target,
        &connection.options,
        &password(),
    )
    .unwrap();
    assert_eq!(one(&mut session, "select current_user"), "weep");
    assert_eq!(
        one(&mut session, "select current_setting('application_name')"),
        "from-url"
    );
    assert!(session
        .run("create table app.nope (a integer)", 500)
        .is_err());
}

fn wait(worker: &mut Worker) -> Event {
    worker.wait(Duration::from_secs(40)).expect("an event")
}

fn worker(server: &Server) {
    let open = Open {
        driver: Driver::Postgresql,
        target: target(server),
        options: Options {
            keep_alive_seconds: Some(1),
            ..Options::default()
        },
        auth: Auth::Password,
        password: Some(PASSWORD.to_string()),
        home: None,
    };
    let mut worker = Worker::spawn(open.clone(), || {});
    let Event::Opened(Ok((info, _))) = wait(&mut worker) else {
        panic!("opened");
    };
    assert_eq!(info.product, "PostgreSQL");
    let slow = worker.run("select pg_sleep(30)", 500);
    let after = worker.run("select count(*) from app.orders", 500);
    std::thread::sleep(Duration::from_millis(400));
    worker.cancel();
    let Event::Ran {
        id,
        result: Err(error),
        ..
    } = wait(&mut worker)
    else {
        panic!("cancelled");
    };
    assert_eq!((id, error.kind), (slow, ErrorKind::Cancelled));
    let Event::Ran {
        id,
        result: Ok(Outcome::Rows(result)),
        ..
    } = wait(&mut worker)
    else {
        panic!("ran");
    };
    assert_eq!((id, result.rows), (after, vec![vec![Value::Int(3)]]));
    // Idle past the keep-alive interval, the connection is still there.
    std::thread::sleep(Duration::from_millis(2300));
    assert_eq!(worker.poll(), []);
    worker.close();
    assert_eq!(wait(&mut worker), Event::Closed(Closed::Asked));

    // A connection the server ends is found lost by the request that meets
    // it, not only by the keep-alive query: the worker ends, so the next
    // request connects anew instead of failing on the dead session for ever.
    let quiet = Open {
        options: Options::default(),
        ..open.clone()
    };
    let mut worker = Worker::spawn(quiet, || {});
    assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
    worker.run("select pg_backend_pid()", 500);
    let Event::Ran {
        result: Ok(Outcome::Rows(result)),
        ..
    } = wait(&mut worker)
    else {
        panic!("its pid");
    };
    let Value::Int(pid) = result.rows[0][0] else {
        panic!("a pid");
    };
    let mut other = self::open(server, &Options::default());
    assert_eq!(
        one(&mut other, &format!("select pg_terminate_backend({pid})")),
        "true"
    );
    let started = std::time::Instant::now();
    let asked = worker.run_kept(3, "select 1", 500);
    let Event::Ran {
        id, result: Err(_), ..
    } = wait(&mut worker)
    else {
        panic!("failed");
    };
    assert_eq!(id, asked);
    let Event::Closed(Closed::Lost(error)) = wait(&mut worker) else {
        panic!("lost");
    };
    assert!(!error.message.is_empty());
    // Nothing waited for an answer the dead connection would never give.
    assert!(started.elapsed() < Duration::from_secs(3), "{error}");

    // A wrong password ends the worker with the reason.
    let mut worker = Worker::spawn(
        Open {
            password: Some("wrong".to_string()),
            home: None,
            ..open
        },
        || {},
    );
    let Event::Opened(Err(error)) = wait(&mut worker) else {
        panic!("refused");
    };
    assert_eq!(error.kind, ErrorKind::Auth);
}

fn catalog(server: &Server) {
    let mut session = open(server, &Options::default());
    for sql in [
        "create schema shop",
        "create schema far",
        "create table far.regions (id int primary key, name text)",
        "create table shop.customers (id int generated always as identity primary key, \
         name text not null, email varchar(80) unique, \
         tier text default 'free' constraint tier_known check (tier in ('free', 'paid')), \
         shout text generated always as (upper(name)) stored, \
         region int references far.regions on delete set null)",
        "create table shop.pairs (a int, b int, primary key (b, a))",
        "create table shop.orders (id int primary key, \
         customer_id int references shop.customers (id) on delete cascade, \
         total numeric(10,2), a int, b int, \
         constraint orders_pair foreign key (b, a) references shop.pairs (b, a) \
         on update restrict, \
         constraint orders_sane check (true))",
        "create index orders_by_customer on shop.orders (customer_id, (total * 2))",
        "create view shop.big as select id, total from shop.orders where total > 10",
        "create materialized view shop.totals as select count(*) as n from shop.orders",
        "create sequence shop.numbers",
        "create function shop.twice(x int) returns int language sql as 'select x * 2'",
        "create procedure shop.touch() language sql as 'select 1'",
        "create function shop.stamp() returns trigger language plpgsql as \
         'begin return new; end'",
        "create trigger orders_touch before insert on shop.orders \
         for each row execute function shop.stamp()",
        "comment on table shop.customers is 'people'",
        "comment on column shop.customers.name is 'as given'",
        "comment on function shop.twice(int) is 'two of it'",
    ] {
        session.run(sql, 500).unwrap();
    }

    // With nothing chosen: what the search path holds. A search path of the
    // user's own changes what that is, never how the catalog is read.
    let default = session.introspect(&[]).unwrap();
    let public = default.schema("postgres:public").unwrap();
    assert!(public.loaded && public.current && !public.system);
    assert!(!default.schema("postgres:shop").unwrap().loaded);
    let system = default.schema("postgres:pg_catalog").unwrap();
    assert!(system.system && !system.loaded);
    assert!(
        default
            .schema("postgres:information_schema")
            .unwrap()
            .system
    );
    assert!(
        default
            .schemas
            .iter()
            .all(|s| !s.name.starts_with("pg_toast")),
        "no schema nobody can use"
    );

    session.run("set search_path = far, pg_temp", 500).unwrap();
    let chosen = ["postgres:shop".to_string()];
    let catalog = session.introspect(&chosen).unwrap();
    assert!(!catalog.schema("postgres:public").unwrap().loaded);
    assert!(catalog.schema("postgres:far").unwrap().current);
    let shop = catalog.schema("postgres:shop").unwrap();
    assert!(shop.loaded && !shop.current);
    let kinds: Vec<(&str, TableKind)> = shop
        .tables
        .iter()
        .map(|table| (table.name.as_str(), table.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("big", TableKind::View),
            ("customers", TableKind::Table),
            ("orders", TableKind::Table),
            ("pairs", TableKind::Table),
            ("totals", TableKind::MaterializedView),
        ]
    );

    let customers = shop.table("customers").unwrap();
    assert_eq!(customers.comment.as_deref(), Some("people"));
    let columns: Vec<&str> = customers.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(columns, ["id", "name", "email", "tier", "shout", "region"]);
    let name = customers.column("name").unwrap();
    assert!(name.not_null && !name.generated);
    assert_eq!(name.type_name, "text");
    assert_eq!(name.comment.as_deref(), Some("as given"));
    assert_eq!(
        customers.column("email").unwrap().type_name,
        "character varying(80)"
    );
    assert_eq!(
        customers.column("tier").unwrap().default.as_deref(),
        Some("'free'::text")
    );
    let shout = customers.column("shout").unwrap();
    assert!(shout.generated);
    assert_eq!(shout.default, None);
    let keys: Vec<(Option<&str>, bool, &[String])> = customers
        .keys
        .iter()
        .map(|key| (key.name.as_deref(), key.primary, key.columns.as_slice()))
        .collect();
    assert_eq!(
        keys,
        [
            (Some("customers_pkey"), true, &["id".to_string()][..]),
            (
                Some("customers_email_key"),
                false,
                &["email".to_string()][..]
            ),
        ]
    );
    assert_eq!(customers.checks.len(), 1);
    assert_eq!(customers.checks[0].name.as_deref(), Some("tier_known"));
    assert!(customers.checks[0].expression.contains("tier = ANY"));
    assert_eq!(customers.foreign_keys.len(), 1);
    let region = &customers.foreign_keys[0];
    assert_eq!(region.schema.as_deref(), Some("far"), "another schema's");
    assert_eq!(region.table, "regions");
    assert_eq!(region.to, ["id"]);
    assert_eq!(region.on_delete.as_deref(), Some("SET NULL"));
    assert!(customers.indexes.is_empty(), "a key's own index is not one");
    assert_eq!(customers.row_id, None);

    assert_eq!(
        shop.table("pairs").unwrap().primary_key().unwrap().columns,
        ["b", "a"],
        "in the key's order"
    );

    let orders = shop.table("orders").unwrap();
    assert_eq!(orders.column("total").unwrap().type_name, "numeric(10,2)");
    let pair = orders
        .foreign_keys
        .iter()
        .find(|key| key.name.as_deref() == Some("orders_pair"))
        .unwrap();
    assert_eq!(pair.columns, ["b", "a"]);
    assert_eq!(pair.to, ["b", "a"]);
    assert_eq!(pair.schema, None);
    assert_eq!(pair.table, "pairs");
    assert_eq!(pair.on_update.as_deref(), Some("RESTRICT"));
    assert_eq!(pair.on_delete, None);
    let customer = orders
        .foreign_keys
        .iter()
        .find(|key| key.table == "customers")
        .unwrap();
    assert_eq!(customer.on_delete.as_deref(), Some("CASCADE"));
    assert_eq!(
        orders
            .checks
            .iter()
            .map(|c| c.name.as_deref())
            .collect::<Vec<_>>(),
        [Some("orders_sane")],
        "a check that names no column"
    );
    assert_eq!(orders.indexes.len(), 1);
    let index = &orders.indexes[0];
    assert_eq!(index.name, "orders_by_customer");
    assert!(!index.unique);
    assert_eq!(index.columns.len(), 2);
    assert_eq!(index.columns[0], "customer_id");
    assert!(
        index.columns[1].contains("total * 2"),
        "{:?}",
        index.columns
    );
    assert!(index.source.as_deref().unwrap().starts_with("CREATE INDEX"));
    assert_eq!(orders.triggers.len(), 1);
    assert_eq!(orders.triggers[0].name, "orders_touch");
    assert!(orders.triggers[0]
        .source
        .as_deref()
        .unwrap()
        .contains("BEFORE INSERT"));

    let big = shop.table("big").unwrap();
    assert!(big.source.as_deref().unwrap().contains("total > 10"));
    assert_eq!(big.columns.len(), 2);
    assert_eq!(shop.table("totals").unwrap().columns[0].name, "n");

    assert_eq!(shop.sequences, ["customers_id_seq", "numbers"]);
    let routines: Vec<(&str, RoutineKind, &str, Option<&str>)> = shop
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
            ("stamp", RoutineKind::Function, "", Some("trigger")),
            ("touch", RoutineKind::Procedure, "", None),
            ("twice", RoutineKind::Function, "x integer", Some("integer")),
        ]
    );
    let twice = &shop.routines[2];
    assert_eq!(twice.comment.as_deref(), Some("two of it"));
    assert!(twice.source.as_deref().unwrap().contains("select x * 2"));

    // A system schema is read when it is asked for, aggregates and all.
    let system = session
        .introspect(&["postgres:pg_catalog".to_string()])
        .unwrap();
    let pg_catalog = system.schema("postgres:pg_catalog").unwrap();
    assert!(pg_catalog
        .table("pg_class")
        .unwrap()
        .column("relname")
        .is_some());
    assert!(pg_catalog
        .routines
        .iter()
        .any(|routine| routine.name == "sum" && routine.kind == RoutineKind::Aggregate));

    // One schema read again leaves the others as they were known.
    session.run("drop view shop.big", 500).unwrap();
    let both = catalog.refreshed(session.introspect(&["postgres:far".to_string()]).unwrap());
    assert!(both.schema("postgres:shop").unwrap().table("big").is_some());
    assert!(both
        .schema("postgres:far")
        .unwrap()
        .table("regions")
        .is_some());
    let again = both.refreshed(session.introspect(&chosen).unwrap());
    assert!(again
        .schema("postgres:shop")
        .unwrap()
        .table("big")
        .is_none());
    assert!(again.schema("postgres:far").unwrap().loaded);
}

fn transactions(server: &Server) {
    use weep_db::{Ended, TransactionState as State, Transactions};
    let manual = Options {
        transactions: Transactions::Manual,
        ..Options::default()
    };
    let mut session = open(server, &manual);
    let mut other = open(server, &Options::default());
    let seen = |other: &mut Session| {
        one(
            other,
            "select count(*) from pg_catalog.pg_tables where tablename = 'tx'",
        )
    };
    session
        .run("create table tx (id int primary key)", 500)
        .unwrap();
    assert_eq!(session.transaction(), State::Open);
    assert_eq!(seen(&mut other), "0", "not committed yet");
    session.run("insert into tx values (1)", 500).unwrap();
    // A failing statement is rolled back to its savepoint alone.
    let error = session.run("insert into tx values (1)", 500).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("23505"));
    assert_eq!(session.transaction(), State::Open);
    // So is one that does not parse.
    assert!(session.run("selec 1", 500).is_err());
    assert_eq!(session.transaction(), State::Open);
    assert_eq!(one(&mut session, "select count(*) from tx"), "1");
    assert_eq!(session.commit().unwrap(), Ended::Committed);
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(seen(&mut other), "1");

    // A read cut at a full page leaves the transaction as it was.
    let page = rows_limited(
        &mut session,
        "select g from generate_series(1, 100000) g",
        10,
    );
    assert!(page.more);
    assert_eq!(session.transaction(), State::Open);
    session.run("insert into tx values (2)", 500).unwrap();
    assert_eq!(session.rollback().unwrap(), Ended::RolledBack);
    assert_eq!(one(&mut session, "select count(*) from tx"), "1");
    session.rollback().unwrap();
    // A statement that cannot run in a transaction opens none.
    session.run("vacuum tx", 500).unwrap();
    assert_eq!(session.transaction(), State::Idle);

    // Auto mode: the user's own BEGIN is followed, a read inside it is not
    // cut by a cancel, and an error leaves it failed.
    let mut session = open(server, &Options::default());
    session.run("begin", 500).unwrap();
    assert_eq!(session.transaction(), State::Open);
    let page = rows_limited(
        &mut session,
        "select g from generate_series(1, 100000) g",
        10,
    );
    assert!(page.more);
    assert_eq!(session.transaction(), State::Open);
    session.run("insert into tx values (3)", 500).unwrap();
    assert!(session.run("insert into tx values (1)", 500).is_err());
    assert_eq!(session.transaction(), State::Failed);
    let error = session.run("select 1", 500).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("25P02"));
    // The keep-alive query still finds the server there.
    assert!(session.ping().is_ok());
    assert!(session.set_transactions(Transactions::Manual).is_err());
    // A commit of a failed transaction rolls it back.
    assert_eq!(session.commit().unwrap(), Ended::RolledBack);
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(one(&mut session, "select count(*) from tx"), "1");
    // ROLLBACK TO a savepoint of the user's mends a failed one.
    session.run("begin", 500).unwrap();
    session.run("savepoint s", 500).unwrap();
    assert!(session.run("insert into tx values (1)", 500).is_err());
    assert_eq!(session.transaction(), State::Failed);
    session.run("rollback to savepoint s", 500).unwrap();
    assert_eq!(session.transaction(), State::Open);
    session.run("insert into tx values (4)", 500).unwrap();
    session.run("commit", 500).unwrap();
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(one(&mut session, "select count(*) from tx"), "2");
}

fn rows_limited(session: &mut Session, sql: &str, limit: usize) -> ResultSet {
    match session.run(sql, limit).unwrap() {
        Outcome::Rows(rows) => rows,
        other => panic!("{sql}: {other:?}"),
    }
}

fn notices(server: &Server) {
    let mut session = open(server, &Options::default());
    session.notices();
    session
        .run("drop table if exists nothing_here", 500)
        .unwrap();
    let notices = session.notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].severity, "NOTICE");
    assert!(notices[0].message.contains("does not exist, skipping"));
    session
        .run(
            "do $$ begin raise notice 'one'; raise warning 'two' using hint = 'three'; end $$",
            500,
        )
        .unwrap();
    let notices = session.notices();
    let said: Vec<(&str, &str)> = notices
        .iter()
        .map(|n| (n.severity.as_str(), n.message.as_str()))
        .collect();
    assert_eq!(said, [("NOTICE", "one"), ("WARNING", "two")]);
    assert_eq!(notices[1].hint.as_deref(), Some("three"));
    assert_eq!(session.notices(), []);

    // A worker sends them before the result they came with.
    let mut worker = Worker::spawn(
        Open {
            driver: Driver::Postgresql,
            target: target(server),
            options: Options::default(),
            auth: Auth::Password,
            password: Some(PASSWORD.to_string()),
            home: None,
        },
        || {},
    );
    assert!(matches!(wait(&mut worker), Event::Opened(Ok(_))));
    let id = worker.run("do $$ begin raise notice 'here'; end $$", 500);
    match wait(&mut worker) {
        Event::Notice { id: of, notice } => {
            assert_eq!((of, notice.message.as_str()), (id, "here"));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(wait(&mut worker), Event::Ran { id: of, .. } if of == id));
    worker.close();
    assert_eq!(wait(&mut worker), Event::Closed(Closed::Asked));
}

fn kept(session: &mut Session, key: u64, sql: &str, limit: usize) -> ResultSet {
    match session.run_kept(key, sql, limit).unwrap() {
        Outcome::Rows(rows) => rows,
        other => panic!("{sql}: {other:?}"),
    }
}

fn firsts(result: &ResultSet) -> Vec<String> {
    result.rows.iter().map(|row| row[0].to_string()).collect()
}

/// A result kept on a cursor: later pages read from it, not run again; the
/// transaction round it in each mode; the state asked of the server.
fn kept_results(server: &Server) {
    use weep_db::{Ended, TransactionState as State, Transactions};
    let mut session = open(server, &Options::default());
    let mut other = open(server, &Options::default());
    session
        .run("create table kept (n int primary key, r float8)", 500)
        .unwrap();
    session
        .run(
            "insert into kept select g, random() from generate_series(1, 2500) g",
            500,
        )
        .unwrap();
    // Auto mode: the cursor's transaction is the session's, not the user's.
    let sql = "select n, random() as r from kept order by n";
    let first = kept(&mut session, 1, sql, 1000);
    assert!(first.more);
    assert_eq!(firsts(&first)[..2], ["1", "2"]);
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(session.kept(), [1]);
    let second = session.fetch(1, 1000, 1000).unwrap();
    assert_eq!(firsts(&second)[0], "1001");
    // An earlier page again: the same random values, so not run again.
    assert_eq!(session.fetch(1, 0, 1000).unwrap().rows, first.rows);
    // The server counts; the last page follows.
    assert_eq!(session.count(1).unwrap(), 2500);
    let last = session.fetch(1, 2000, 1000).unwrap();
    assert_eq!(last.rows.len(), 500);
    assert!(!last.more);
    // Another tab's result beside it, in the same transaction.
    kept(&mut session, 2, "select n from kept order by n desc", 10);
    assert_eq!(firsts(&session.fetch(2, 10, 1).unwrap()), ["2490"]);
    // Another statement commits that transaction first; the server keeps
    // both results (WITH HOLD), and the write is seen by others at once.
    session
        .run("insert into kept values (2501, 0)", 500)
        .unwrap();
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(one(&mut other, "select count(*) from kept"), "2501");
    assert_eq!(session.fetch(1, 1000, 1000).unwrap().rows, second.rows);
    assert_eq!(firsts(&session.fetch(2, 0, 1).unwrap()), ["2500"]);
    // Errors keep their place in the statement, not in the DECLARE.
    let error = session
        .run_kept(3, "select n from nowhere", 10)
        .unwrap_err();
    assert_eq!(error.position, Some(14));
    // A query a cursor cannot hold runs to its end and is kept whole.
    let with_write = kept(
        &mut session,
        4,
        "with d as (delete from kept where n > 2490 returning n) select n from d order by n",
        5,
    );
    assert_eq!(
        firsts(&with_write),
        ["2491", "2492", "2493", "2494", "2495"]
    );
    assert_eq!(session.count(4).unwrap(), 11);
    // So is a write that gives rows.
    let returned = kept(
        &mut session,
        5,
        "update kept set r = 1 where n <= 30 returning n",
        10,
    );
    assert!(returned.more);
    assert_eq!(session.count(5).unwrap(), 30);
    assert_eq!(session.fetch(5, 20, 10).unwrap().rows.len(), 10);
    assert_eq!(
        one(&mut other, "select count(*) from kept where r = 1"),
        "30"
    );
    // A failing page closes its result alone.
    kept(
        &mut session,
        6,
        "select 1 / (n - 1500) from kept order by n",
        10,
    );
    assert!(session.fetch(6, 1000, 1000).is_err());
    assert_eq!(session.transaction(), State::Idle);
    assert!(session.fetch(6, 0, 1).is_err());
    assert_eq!(firsts(&session.fetch(2, 0, 1).unwrap()), ["2500"]);
    for key in session.kept() {
        session.discard(key);
    }
    assert!(session.kept().is_empty());

    // The user's own transaction: the cursor lives in it, outlives its
    // commit and not its rollback.
    session.run("begin", 500).unwrap();
    assert_eq!(session.transaction(), State::Open);
    kept(&mut session, 1, "select n from kept order by n", 10);
    session
        .run("insert into kept values (9001, 0)", 500)
        .unwrap();
    assert_eq!(session.commit().unwrap(), Ended::Committed);
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(firsts(&session.fetch(1, 10, 1).unwrap()), ["11"]);
    session.run("begin", 500).unwrap();
    kept(&mut session, 2, "select n from kept order by n", 10);
    assert_eq!(session.rollback().unwrap(), Ended::RolledBack);
    assert_eq!(session.kept(), [1]);
    assert!(session.fetch(2, 10, 1).is_err());
    // A statement that ends the transaction although its words do not say
    // so: a failed PREPARE TRANSACTION becomes a rollback (prepared
    // transactions are off by default). Counting the statements run would
    // call the transaction failed; the server says it is over.
    session.run("begin", 500).unwrap();
    session
        .run("insert into kept values (9003, 0)", 500)
        .unwrap();
    assert!(session.run("prepare transaction 'weep'", 500).is_err());
    assert_eq!(session.transaction(), State::Idle);
    assert_eq!(
        one(&mut other, "select count(*) from kept where n = 9003"),
        "0"
    );

    // Manual mode: the cursor is declared in the user's transaction.
    let manual = Options {
        transactions: Transactions::Manual,
        ..Options::default()
    };
    let mut session = open(server, &manual);
    kept(&mut session, 1, "select n from kept order by n", 10);
    assert_eq!(session.transaction(), State::Open);
    // A failing page leaves the transaction as it was.
    kept(
        &mut session,
        2,
        "select 1 / (n - 50) from kept order by n",
        10,
    );
    assert!(session.fetch(2, 10, 100).is_err());
    assert_eq!(session.transaction(), State::Open);
    assert_eq!(firsts(&session.fetch(1, 10, 1).unwrap()), ["11"]);
    assert_eq!(session.commit().unwrap(), Ended::Committed);
    assert_eq!(firsts(&session.fetch(1, 20, 1).unwrap()), ["21"]);
    // Closing with the user's transaction open rolls it back and says so.
    session
        .run("insert into kept values (9002, 0)", 500)
        .unwrap();
    assert_eq!(session.transaction(), State::Open);
    assert_eq!(session.close(), Some(Ok(())));
    assert_eq!(
        one(&mut other, "select count(*) from kept where n = 9002"),
        "0"
    );
}
