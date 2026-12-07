//! The first inspections of a `.sql` file (the databases pack, step 8):
//! only what the lexer, the scope [`crate::complete`] reads and the catalog
//! can be sure of. Each is silent wherever a table's columns are not all
//! known, a schema it could be in was not read, or the script itself makes
//! or attaches what it names: a false problem is worse than none.
//!
//! - [`Inspection::UnknownTable`]: a table no schema it could be in has,
//!   every one of them read.
//! - [`Inspection::UnknownColumn`]: `t.c` where `t` is a table, CTE or
//!   subquery of the statement whose columns are all known, and none is `c`.
//! - [`Inspection::AmbiguousColumn`]: an unqualified column that two or
//!   more tables of its query level have, every one of them known.
//! - [`Inspection::WithoutWhere`]: an `UPDATE` or `DELETE` of every row, a
//!   weak warning.
//!
//! DataGrip's names are its own; these words are WEEP's.

use crate::catalog::Catalog;
use crate::complete::{self, ends_operand, is_name, Ident, Lex, Resolved, Stmt, Token};
use crate::connections::Driver;
use crate::script;
use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inspection {
    UnknownTable,
    UnknownColumn,
    AmbiguousColumn,
    WithoutWhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    /// A weak warning.
    Weak,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub inspection: Inspection,
    /// Chars of the text.
    pub range: Range<usize>,
    pub message: String,
    pub severity: Severity,
}

/// The findings in a whole text, in order. With no catalog only
/// [`Inspection::WithoutWhere`] is looked for.
pub fn inspect(text: &str, driver: &Driver, catalog: Option<&Catalog>) -> Vec<Finding> {
    let chars: Vec<char> = text.chars().collect();
    let all = complete::tokens(&chars, driver);
    let made = made_here(&all);
    let mut out = Vec::new();
    for st in script::split(text, driver) {
        let ts: Vec<Token> = all
            .iter()
            .filter(|t| {
                t.lex != Lex::Comment
                    && t.range.start >= st.range.start
                    && t.range.end <= st.range.end
            })
            .cloned()
            .collect();
        if ts.is_empty() {
            continue;
        }
        let stmt = Stmt::new(ts, driver);
        statement(&stmt, catalog, &made, &mut out);
    }
    out.sort_by_key(|f| (f.range.start, f.range.end));
    out
}

/// What the script makes or brings in itself, so is no unknown table:
/// the names after `CREATE ... TABLE|VIEW` and `RENAME TO` (lower case);
/// `None` where it attaches a database, whose tables cannot be known.
fn made_here(all: &[Token]) -> Option<HashSet<String>> {
    let ts: Vec<&Token> = all.iter().filter(|t| t.lex != Lex::Comment).collect();
    let mut made = HashSet::new();
    let name_at = |mut j: usize| {
        let mut last = None;
        while let Some(ident) = ts
            .get(j)
            .filter(|t| is_name(t))
            .and_then(|t| t.ident.as_ref())
        {
            last = Some(ident.name.to_lowercase());
            if ts.get(j + 1).is_some_and(|t| t.is(".")) {
                j += 2;
            } else {
                break;
            }
        }
        last
    };
    for (i, t) in ts.iter().enumerate() {
        if t.is("ATTACH") {
            return None;
        }
        if t.is("CREATE") {
            let mut j = i + 1;
            while ts.get(j).is_some_and(|t| {
                t.lex == Lex::Word
                    && matches!(
                        t.up.as_str(),
                        "OR" | "REPLACE"
                            | "TEMP"
                            | "TEMPORARY"
                            | "UNLOGGED"
                            | "MATERIALIZED"
                            | "VIRTUAL"
                            | "GLOBAL"
                            | "LOCAL"
                            | "RECURSIVE"
                            | "FOREIGN"
                    )
            }) {
                j += 1;
            }
            if !ts.get(j).is_some_and(|t| t.is("TABLE") || t.is("VIEW")) {
                continue;
            }
            j += 1;
            if ts.get(j).is_some_and(|t| t.is("IF")) {
                j += 3;
            }
            made.extend(name_at(j));
        }
        if t.is("RENAME") && ts.get(i + 1).is_some_and(|t| t.is("TO")) {
            made.extend(name_at(i + 2));
        }
        // PostgreSQL's `SELECT ... INTO new_table`.
        if t.is("INTO")
            && !ts.get(i.wrapping_sub(1)).is_some_and(|p| {
                p.lex == Lex::Word
                    && matches!(
                        p.up.as_str(),
                        "INSERT" | "REPLACE" | "IGNORE" | "ABORT" | "FAIL" | "ROLLBACK" | "MERGE"
                    )
            })
        {
            made.extend(name_at(i + 1));
        }
    }
    Some(made)
}

/// The first word of a statement's own verb: past a `WITH`'s CTEs.
fn verb(stmt: &Stmt) -> Option<usize> {
    let lv = stmt.level(None);
    let first = *lv.first()?;
    if !stmt.ts[first].is("WITH") {
        return Some(first);
    }
    lv.into_iter().find(|i| {
        let t = &stmt.ts[*i];
        t.lex == Lex::Word
            && matches!(
                t.up.as_str(),
                "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "VALUES" | "MERGE"
            )
    })
}

fn word_range(stmt: &Stmt, i: usize) -> Range<usize> {
    stmt.ts[i].range.clone()
}

fn shown(ident: &Ident) -> String {
    ident.name.clone()
}

fn statement(
    stmt: &Stmt,
    catalog: Option<&Catalog>,
    made: &Option<HashSet<String>>,
    out: &mut Vec<Finding>,
) {
    let Some(v) = verb(stmt) else { return };
    let verb_word = stmt.ts[v].up.clone();
    if !matches!(
        verb_word.as_str(),
        "SELECT" | "INSERT" | "REPLACE" | "UPDATE" | "DELETE" | "VALUES" | "FROM" | "TABLE"
    ) {
        return;
    }
    if matches!(verb_word.as_str(), "UPDATE" | "DELETE")
        && !stmt.level(None).iter().any(|i| stmt.ts[*i].is("WHERE"))
    {
        out.push(Finding {
            inspection: Inspection::WithoutWhere,
            range: word_range(stmt, v),
            message: format!("{verb_word} without WHERE changes every row"),
            severity: Severity::Weak,
        });
    }
    let Some(catalog) = catalog else { return };

    // Every query level's sources, for unknown tables and to know which
    // tokens are tables' names.
    let mut groups = vec![None];
    groups.extend(
        (0..stmt.ts.len())
            .filter(|i| stmt.ts[*i].is("(") && stmt.is_query(Some(*i)))
            .map(Some),
    );
    let mut name_tokens: Vec<Range<usize>> = Vec::new();
    for group in groups {
        let lv = stmt.level(group);
        let mut start = 0;
        while start <= lv.len() {
            let end = (start..lv.len())
                .find(|k| {
                    let t = &stmt.ts[lv[*k]];
                    t.lex == Lex::Word && complete::SET_OPERATORS.contains(&t.up.as_str())
                })
                .unwrap_or(lv.len());
            for source in stmt.sources_in(&lv, start..end) {
                name_tokens.push(source.name_tokens.clone());
                if source.function || source.derived.is_some() || source.parts.is_empty() {
                    continue;
                }
                // `sales.` is a name half typed, not a table called `sales`.
                if stmt.ts[source.name_tokens.end - 1].is(".") {
                    continue;
                }
                let pos = stmt.ts[source.at].range.start;
                let ctes = stmt.ctes_at(pos);
                let resolved = stmt.resolve(&source, &ctes, Some(catalog), 0);
                let last = source.parts.last().expect("a name");
                let made_here = match made {
                    Some(made) => made.contains(&last.name.to_lowercase()),
                    None => true,
                };
                if matches!(resolved, Resolved::Missing) && !made_here {
                    let first = &stmt.ts[source.name_tokens.start];
                    let end_t = &stmt.ts[source.name_tokens.end - 1];
                    let name: Vec<String> = source.parts.iter().map(shown).collect();
                    out.push(Finding {
                        inspection: Inspection::UnknownTable,
                        range: first.range.start..end_t.range.end,
                        message: format!("No table or view named {}", name.join(".")),
                        severity: Severity::Error,
                    });
                }
            }
            start = end + 1;
        }
    }
    let in_name = |i: usize| name_tokens.iter().any(|r| r.contains(&i));
    // DuckDB's lambdas (`x -> x + 1`) name parameters, not columns.
    let lambdas = (1..stmt.ts.len()).any(|i| stmt.ts[i - 1].is("-") && stmt.ts[i].is(">"));

    for i in 0..stmt.ts.len() {
        if in_name(i) || stmt.ident(i).is_none() {
            continue;
        }
        let prev = i.checked_sub(1).map(|p| &stmt.ts[p]);
        let next = stmt.ts.get(i + 1);
        if prev.is_some_and(|p| p.is(".")) {
            continue;
        }
        if next.is_some_and(|n| n.is(".")) {
            qualified(stmt, catalog, i, out);
            continue;
        }
        if !lambdas {
            ambiguous(stmt, catalog, i, out);
        }
    }
}

/// The columns PostgreSQL, SQLite and DuckDB give every table besides its
/// own.
fn system_column(name: &str, driver: &Driver) -> bool {
    let lower = name.to_lowercase();
    match driver {
        Driver::Sqlite => matches!(lower.as_str(), "rowid" | "oid" | "_rowid_"),
        Driver::Postgresql => {
            matches!(
                lower.as_str(),
                "ctid" | "xmin" | "xmax" | "cmin" | "cmax" | "tableoid" | "oid"
            )
        }
        Driver::Duckdb => lower == "rowid",
        Driver::Other(_) => true,
    }
}

/// Whether the source's columns are all known and there are some (a view
/// that no longer compiles was read without them).
fn known(resolved: &Resolved) -> bool {
    match resolved {
        Resolved::Table(_, t) => !t.columns.is_empty(),
        other => other.complete(),
    }
}

/// `q.c` at token `i` (`q`).
fn qualified(stmt: &Stmt, catalog: &Catalog, i: usize, out: &mut Vec<Finding>) {
    let driver = stmt.driver;
    let (Some(q), Some(c)) = (stmt.ident(i), stmt.ident(i + 2)) else {
        return;
    };
    let after = stmt.ts.get(i + 3);
    if after.is_some_and(|t| t.is(".") || t.is("(")) {
        return;
    }
    let pos = stmt.ts[i].range.start;
    let scope = stmt.scope(pos, Some(catalog));
    let Some(s) = scope.iter().find(|s| {
        s.source
            .called()
            .is_some_and(|n| complete::name_eq(n, q, driver))
    }) else {
        return;
    };
    if !known(&s.resolved) || system_column(&c.name, driver) {
        return;
    }
    let found = s
        .resolved
        .columns()
        .iter()
        .any(|col| c.names(&col.name, driver));
    if !found {
        let table = match &s.resolved {
            Resolved::Table(_, t) => t.name.clone(),
            _ => q.name.clone(),
        };
        out.push(Finding {
            inspection: Inspection::UnknownColumn,
            range: stmt.ts[i + 2].range.clone(),
            message: format!("No column {} in {table}", c.name),
            severity: Severity::Error,
        });
    }
}

/// The clause token `i` is in, walking out of brackets that are no query.
fn clause_of(stmt: &Stmt, i: usize) -> Option<String> {
    let mut at = i;
    let mut group = stmt.parent_of(i);
    loop {
        let mut k = at;
        while k > 0 {
            k -= 1;
            if Some(k) == group {
                break;
            }
            if stmt.parent_of(k) != group {
                continue;
            }
            let t = &stmt.ts[k];
            if t.lex == Lex::Word && complete::CLAUSES.contains(&t.up.as_str()) {
                return Some(t.up.clone());
            }
        }
        let open = group?;
        if stmt.is_query(Some(open)) {
            return None;
        }
        at = open;
        group = stmt.parent_of(open);
    }
}

/// An unqualified name at token `i` that two tables of its level have.
fn ambiguous(stmt: &Stmt, catalog: &Catalog, i: usize, out: &mut Vec<Finding>) {
    let driver = stmt.driver;
    let t = &stmt.ts[i];
    let Some(name) = stmt.ident(i) else { return };
    let prev = i.checked_sub(1).map(|p| &stmt.ts[p]);
    let next = stmt.ts.get(i + 1);
    // An alias (`AS x`, `expr x`), a call, a typed literal.
    if prev.is_some_and(|p| p.is("AS") || ends_operand(p))
        || next.is_some_and(|n| n.is("(") || n.lex == Lex::Str)
    {
        return;
    }
    let _ = t;
    if !matches!(
        clause_of(stmt, i).as_deref(),
        Some("SELECT" | "WHERE" | "ON" | "BY" | "HAVING" | "QUALIFY")
    ) {
        return;
    }
    let pos = stmt.ts[i].range.start;
    let scope = stmt.scope(pos, Some(catalog));
    let own: Vec<_> = scope.iter().filter(|s| s.own && !s.source.into).collect();
    if own.len() < 2 || !own.iter().all(|s| known(&s.resolved)) {
        return;
    }
    // A level joined `USING (...)` or `NATURAL`ly merges its columns, and
    // an output column's alias may be what is named.
    let group = stmt.group_at(pos);
    let lv = stmt.level(group);
    let seg = stmt.segment(&lv, pos);
    let level = &lv[seg];
    if level
        .iter()
        .any(|k| stmt.ts[*k].is("USING") || stmt.ts[*k].is("NATURAL"))
    {
        return;
    }
    let aliased = level.iter().any(|k| {
        stmt.ts[*k].is("AS")
            && stmt
                .ident(k + 1)
                .is_some_and(|a| complete::name_eq(a, name, driver))
    });
    if aliased {
        return;
    }
    let having: Vec<String> = own
        .iter()
        .filter(|s| {
            s.resolved
                .columns()
                .iter()
                .any(|c| name.names(&c.name, driver))
        })
        .filter_map(|s| s.source.called().map(|c| c.name.clone()))
        .collect();
    if having.len() >= 2 {
        out.push(Finding {
            inspection: Inspection::AmbiguousColumn,
            range: stmt.ts[i].range.clone(),
            message: format!(
                "Column {} is in both {} and {}: qualify it",
                name.name, having[0], having[1]
            ),
            severity: Severity::Error,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{Column, Schema, Table};

    fn table(name: &str, columns: &[&str]) -> Table {
        Table {
            name: name.into(),
            columns: columns
                .iter()
                .map(|c| Column {
                    name: c.to_string(),
                    ..Column::default()
                })
                .collect(),
            ..Table::default()
        }
    }

    fn shop() -> Catalog {
        Catalog {
            schemas: vec![Schema {
                name: "main".into(),
                current: true,
                loaded: true,
                tables: vec![
                    table("customers", &["id", "name", "email"]),
                    table("orders", &["id", "customer_id", "total"]),
                    table("broken_view", &[]),
                ],
                ..Schema::default()
            }],
        }
    }

    fn found(text: &str, driver: &Driver, catalog: Option<&Catalog>) -> Vec<(Inspection, String)> {
        inspect(text, driver, catalog)
            .into_iter()
            .map(|f| {
                let word: String = text
                    .chars()
                    .skip(f.range.start)
                    .take(f.range.len())
                    .collect();
                (f.inspection, word)
            })
            .collect()
    }

    const SQLITE: Driver = Driver::Sqlite;

    #[test]
    fn an_unknown_table_only_where_every_schema_was_read() {
        let cat = shop();
        assert_eq!(
            found(
                "select * from custmers c join orders o on o.customer_id = c.id",
                &SQLITE,
                Some(&cat)
            ),
            [(Inspection::UnknownTable, "custmers".to_string())]
        );
        assert_eq!(
            found("select * from main.nope", &SQLITE, Some(&cat)),
            [(Inspection::UnknownTable, "main.nope".to_string())]
        );
        // Known: the database's own, a CTE, a table function, what the
        // script makes, a subquery.
        for text in [
            "select * from sqlite_master",
            "with nope as (select 1 as a) select a from nope",
            "select * from generate_series(1, 3)",
            "create table fresh (a int); insert into fresh values (1); select * from fresh",
            "select * from (select 1 as a) s",
            "select a is distinct from b from customers",
            "select * from customers for update of customers",
        ] {
            assert_eq!(found(text, &SQLITE, Some(&cat)), [], "{text}");
        }
        // Attached database, a schema only named, an unknown schema, no
        // catalog: silent.
        assert_eq!(
            found("attach 'x.db' as x; select * from t", &SQLITE, Some(&cat)),
            []
        );
        let mut partial = shop();
        partial.schemas.push(Schema {
            name: "other".into(),
            ..Schema::default()
        });
        assert_eq!(found("select * from nope", &SQLITE, Some(&partial)), []);
        assert_eq!(
            found("select * from other.nope", &SQLITE, Some(&partial)),
            []
        );
        assert_eq!(
            found("select * from elsewhere.nope", &SQLITE, Some(&cat)),
            []
        );
        assert_eq!(found("select * from nope", &SQLITE, None), []);
        // A name half typed: its schema and the dot.
        for text in [
            "select * from main.",
            "select * from customers c join main.",
            "select * from nope.;",
        ] {
            assert_eq!(found(text, &SQLITE, Some(&cat)), [], "{text}");
        }
        // Only queries and changes are inspected.
        assert_eq!(found("drop table nope", &SQLITE, Some(&cat)), []);
    }

    #[test]
    fn an_unknown_column_of_a_known_table() {
        let cat = shop();
        assert_eq!(
            found(
                "select o.totl, c.name from orders o, customers c",
                &SQLITE,
                Some(&cat)
            ),
            [(Inspection::UnknownColumn, "totl".to_string())]
        );
        assert_eq!(
            found(
                "with t as (select id, total as amount from orders) select t.total from t",
                &SQLITE,
                Some(&cat)
            ),
            [(Inspection::UnknownColumn, "total".to_string())]
        );
        for text in [
            // A system column, a view without its columns, a schema's
            // table, an unknown qualifier, a CTE with an unnamed column.
            "select o.rowid from orders o",
            "select b.anything from broken_view b",
            "select main.orders.id from main.orders",
            "select x.id from orders o",
            "with t as (select id, count(*) from orders group by id) select t.whatever from t",
            "select s.x from (select * from generate_series(1, 2)) s",
            "select o.ID from orders o",
        ] {
            assert_eq!(found(text, &SQLITE, Some(&cat)), [], "{text}");
        }
        // PostgreSQL folds an unquoted name, compares a quoted one exactly.
        let mut pg = shop();
        pg.schemas[0].name = "public".into();
        assert_eq!(
            found("select o.ID from orders o", &Driver::Postgresql, Some(&pg)),
            []
        );
        assert_eq!(
            found(
                "select o.\"ID\" from orders o",
                &Driver::Postgresql,
                Some(&pg)
            ),
            [(Inspection::UnknownColumn, "\"ID\"".to_string())]
        );
    }

    #[test]
    fn an_ambiguous_column_only_where_both_tables_are_known() {
        let cat = shop();
        assert_eq!(
            found(
                "select id from orders o join customers c on o.customer_id = c.id",
                &SQLITE,
                Some(&cat)
            ),
            [(Inspection::AmbiguousColumn, "id".to_string())]
        );
        assert_eq!(
            found(
                "select count(id) from orders, customers",
                &SQLITE,
                Some(&cat)
            ),
            [(Inspection::AmbiguousColumn, "id".to_string())]
        );
        for text in [
            "select total, email from orders o join customers c on o.customer_id = c.id",
            "select id from orders join customers using (id)",
            "select id from orders natural join customers",
            "select o.id as id from orders o, customers c order by id",
            "select id from orders o join unknown_fn() u on 1 = 1",
            "select id from orders where exists (select 1 from customers c where c.id = 1)",
            "insert into customers select id, 'x', null from orders",
            "select count(*) id from orders",
        ] {
            assert_eq!(found(text, &SQLITE, Some(&cat)), [], "{text}");
        }
    }

    #[test]
    fn a_change_of_every_row_is_a_weak_warning() {
        let cat = shop();
        let f = inspect("delete from orders; update orders set total = 0 where id = 1;\nupdate orders set total = 0", &SQLITE, Some(&cat));
        assert_eq!(f.len(), 2);
        assert!(f
            .iter()
            .all(|f| f.inspection == Inspection::WithoutWhere && f.severity == Severity::Weak));
        assert_eq!(f[0].range, 0..6);
        // Without a catalog too.
        assert_eq!(
            found("with x as (select 1) delete from orders", &SQLITE, None),
            [(Inspection::WithoutWhere, "delete".to_string())]
        );
    }

    #[test]
    fn half_typed_text_never_panics() {
        let cat = shop();
        let text = "with a as (select * from orders o join customers c on o.customer_id = c.id \
                    where \"x' and [y or `z) select a.* , (select 1 from \"Big Table\" b) \
                    from a, archive.old_orders x where x.id in (1,2,$$q$$) order by 1; \
                    insert into orders (id, total) values (1, 2) returning *; update orders set ";
        for driver in [Driver::Sqlite, Driver::Postgresql, Driver::Duckdb] {
            for end in 0..=text.chars().count() {
                let cut: String = text.chars().take(end).collect();
                let _ = inspect(&cut, &driver, Some(&cat));
            }
        }
    }
}
