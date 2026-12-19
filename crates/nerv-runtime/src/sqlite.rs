//! A thin SQLite layer shaped after the subset of `bun:sqlite` that ARK uses. It answers
//! at once on the JS thread, as `bun:sqlite` does: a query is faster there than a trip to
//! another thread and back. The databases a script opens live in the host.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, ErrorCode, OpenFlags, Statement};

/// A SQLite value: Null, Integer(i64), Real(f64), Text(String) or Blob(Vec<u8>).
pub type Value = SqlValue;

const STATEMENT_CACHE: usize = 256;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlError {
    /// A name like `SQLITE_CONSTRAINT`, or `ERR_SQLITE_PARAMS` for bad bindings.
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for SqlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SqlError {}

pub type SqlResult<T> = Result<T, SqlError>;

/// Parameters of one statement execution.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Params {
    #[default]
    None,
    Positional(Vec<Value>),
    /// Names as written by the caller, with or without a `$`, `:` or `@` prefix.
    Named(Vec<(String, Value)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenOptions {
    pub readonly: bool,
    pub create: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunResult {
    pub changes: u64,
    pub last_insert_rowid: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

pub struct Database {
    conn: Connection,
}

fn convert(err: rusqlite::Error) -> SqlError {
    let message = err.to_string();

    let code = match &err {
        rusqlite::Error::SqliteFailure(failure, _) => match failure.code {
            ErrorCode::ReadOnly => "SQLITE_READONLY",
            ErrorCode::ConstraintViolation => "SQLITE_CONSTRAINT",
            ErrorCode::CannotOpen => "SQLITE_CANTOPEN",
            ErrorCode::DatabaseBusy => "SQLITE_BUSY",
            ErrorCode::DatabaseLocked => "SQLITE_LOCKED",
            _ => "SQLITE_ERROR",
        },
        _ => "SQLITE_ERROR",
    };

    SqlError { code, message }
}

fn bad_params(message: String) -> SqlError {
    SqlError {
        code: "ERR_SQLITE_PARAMS",
        message,
    }
}

fn named_index(stmt: &Statement<'_>, name: &str) -> SqlResult<usize> {
    let candidates = [
        name.to_string(),
        format!(":{name}"),
        format!("${name}"),
        format!("@{name}"),
    ];

    for candidate in &candidates {
        if let Some(index) = stmt.parameter_index(candidate).map_err(convert)? {
            return Ok(index);
        }
    }

    Err(bad_params(format!("no such parameter: {name}")))
}

fn bind(stmt: &mut Statement<'_>, params: &Params) -> SqlResult<()> {
    match params {
        Params::None => Ok(()),
        Params::Positional(values) => {
            if values.len() > stmt.parameter_count() {
                return Err(bad_params(format!(
                    "{} parameters given, statement has {}",
                    values.len(),
                    stmt.parameter_count()
                )));
            }

            for (offset, value) in values.iter().enumerate() {
                stmt.raw_bind_parameter(offset + 1, value)
                    .map_err(convert)?;
            }

            Ok(())
        }
        Params::Named(pairs) => {
            for (name, value) in pairs {
                let index = named_index(stmt, name)?;

                stmt.raw_bind_parameter(index, value).map_err(convert)?;
            }

            Ok(())
        }
    }
}

fn flags_of(options: OpenOptions) -> OpenFlags {
    let access = match (options.readonly, options.create) {
        (true, _) => OpenFlags::SQLITE_OPEN_READ_ONLY,
        (false, true) => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        (false, false) => OpenFlags::SQLITE_OPEN_READ_WRITE,
    };

    access | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

impl Database {
    /// Opens `path` (or `:memory:`). Dropping the value closes the database.
    pub fn open(path: &str, options: OpenOptions) -> SqlResult<Self> {
        let conn =
            Connection::open_with_flags(Path::new(path), flags_of(options)).map_err(convert)?;

        conn.busy_timeout(BUSY_TIMEOUT).map_err(convert)?;
        conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);

        Ok(Self { conn })
    }

    /// Runs one or more statements without parameters or results.
    pub fn exec(&self, sql: &str) -> SqlResult<()> {
        self.conn.execute_batch(sql).map_err(convert)
    }

    /// Checks that `sql` compiles, keeps the prepared statement cached for reuse, and
    /// gives its column names.
    pub fn prepare(&self, sql: &str) -> SqlResult<Vec<String>> {
        let statement = self.conn.prepare_cached(sql).map_err(convert)?;

        Ok(statement.column_names().map(str::to_string).collect())
    }

    /// Executes one statement, discarding any rows it produces.
    pub fn run(&self, sql: &str, params: &Params) -> SqlResult<RunResult> {
        let mut stmt = self.conn.prepare_cached(sql).map_err(convert)?;

        bind(&mut stmt, params)?;

        let writes = !stmt.readonly();
        let mut rows = stmt.raw_query();

        while rows.next().map_err(convert)?.is_some() {}

        Ok(RunResult {
            changes: if writes { self.conn.changes() } else { 0 },
            last_insert_rowid: self.conn.last_insert_rowid(),
        })
    }

    /// Executes one statement once per row of parameters, all in one transaction unless
    /// the caller already opened one, and gives the totals for the whole batch.
    pub fn run_many(&self, sql: &str, rows: &[Params]) -> SqlResult<RunResult> {
        let own_transaction = self.conn.is_autocommit();

        if own_transaction {
            self.conn.execute_batch("BEGIN").map_err(convert)?;
        }

        let mut changes = 0u64;

        let outcome = rows.iter().try_for_each(|params| {
            let mut stmt = self.conn.prepare_cached(sql).map_err(convert)?;

            bind(&mut stmt, params)?;

            {
                let mut result = stmt.raw_query();

                while result.next().map_err(convert)?.is_some() {}
            }

            changes += self.conn.changes();

            Ok(())
        });

        match (&outcome, own_transaction) {
            (Ok(()), true) => self.conn.execute_batch("COMMIT").map_err(convert)?,
            (Err(_), true) => {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
            _ => {}
        }

        outcome?;

        Ok(RunResult {
            changes,
            last_insert_rowid: self.conn.last_insert_rowid(),
        })
    }

    /// Executes one statement and collects up to `limit` rows (all when `None`).
    pub fn query(&self, sql: &str, params: &Params, limit: Option<usize>) -> SqlResult<Rows> {
        let mut stmt = self.conn.prepare_cached(sql).map_err(convert)?;

        bind(&mut stmt, params)?;

        let columns: Vec<String> = stmt.column_names().map(str::to_string).collect();
        let mut collected = Vec::new();
        let mut rows = stmt.raw_query();

        while limit.is_none_or(|max| collected.len() < max) {
            let Some(row) = rows.next().map_err(convert)? else {
                break;
            };
            let values = (0..columns.len())
                .map(|index| row.get::<_, Value>(index))
                .collect::<Result<Vec<_>, _>>()
                .map_err(convert)?;

            collected.push(values);
        }

        Ok(Rows {
            columns,
            rows: collected,
        })
    }
}

/// The open databases of one program, by id.
#[derive(Default)]
pub struct Databases {
    next_id: std::cell::Cell<u64>,
    open: std::cell::RefCell<std::collections::HashMap<u64, Database>>,
}

fn op_error(error: SqlError) -> nerv_engine::OpError {
    nerv_engine::OpError::new(error.code, error.message)
}

fn closed() -> nerv_engine::OpError {
    nerv_engine::OpError::new("ERR_SQLITE_CLOSED", "the database is closed")
}

impl Databases {
    pub fn open(
        &self,
        path: &str,
        readonly: bool,
        create: bool,
    ) -> Result<JsValue, nerv_engine::OpError> {
        let database = Database::open(path, OpenOptions { readonly, create }).map_err(op_error)?;
        let id = self.next_id.get() + 1;

        self.next_id.set(id);
        self.open.borrow_mut().insert(id, database);

        Ok(JsValue::Number(id as f64))
    }

    pub fn close(&self, id: u64) -> JsValue {
        JsValue::Bool(self.open.borrow_mut().remove(&id).is_some())
    }

    fn with<T>(
        &self,
        id: u64,
        call: impl FnOnce(&Database) -> SqlResult<T>,
    ) -> Result<T, nerv_engine::OpError> {
        let open = self.open.borrow();
        let database = open.get(&id).ok_or_else(closed)?;

        call(database).map_err(op_error)
    }

    pub fn exec(&self, id: u64, sql: &str) -> Result<JsValue, nerv_engine::OpError> {
        self.with(id, |database| database.exec(sql))?;

        Ok(JsValue::Undefined)
    }

    /// Compiles `sql`, keeping it cached, and gives its column names.
    pub fn prepare(&self, id: u64, sql: &str) -> Result<JsValue, nerv_engine::OpError> {
        let columns = self.with(id, |database| database.prepare(sql))?;

        Ok(JsValue::Array(
            columns.into_iter().map(JsValue::String).collect(),
        ))
    }

    pub fn run(
        &self,
        id: u64,
        sql: &str,
        params: JsValue,
    ) -> Result<JsValue, nerv_engine::OpError> {
        let params = params_of(params)?;
        let result = self.with(id, |database| database.run(sql, &params))?;

        Ok(JsValue::Object(vec![
            ("changes".into(), JsValue::Number(result.changes as f64)),
            (
                "lastInsertRowid".into(),
                JsValue::Number(result.last_insert_rowid as f64),
            ),
        ]))
    }

    /// Runs `sql` once per row of parameters, in one transaction, and gives the totals.
    pub fn run_many(
        &self,
        id: u64,
        sql: &str,
        rows: JsValue,
    ) -> Result<JsValue, nerv_engine::OpError> {
        let JsValue::Array(items) = rows else {
            return Err(nerv_engine::OpError::new(
                "ERR_SQLITE_PARAMS",
                "rows are an array of parameter arrays or objects",
            ));
        };

        let rows = items
            .into_iter()
            .map(params_of)
            .collect::<Result<Vec<_>, _>>()?;

        let result = self.with(id, |database| database.run_many(sql, &rows))?;

        Ok(JsValue::Object(vec![
            ("changes".into(), JsValue::Number(result.changes as f64)),
            (
                "lastInsertRowid".into(),
                JsValue::Number(result.last_insert_rowid as f64),
            ),
        ]))
    }

    /// Rows as objects keyed by column, or as arrays of values; `limit` of 0 takes them all.
    pub fn query(
        &self,
        id: u64,
        sql: &str,
        params: JsValue,
        as_values: bool,
        limit: usize,
    ) -> Result<JsValue, nerv_engine::OpError> {
        let params = params_of(params)?;
        let rows = self.with(id, |database| {
            database.query(sql, &params, (limit > 0).then_some(limit))
        })?;

        let shaped = rows
            .rows
            .into_iter()
            .map(|row| row.into_iter().map(from_sql).collect::<Vec<_>>());

        if as_values {
            return Ok(JsValue::Array(shaped.map(JsValue::Array).collect()));
        }

        Ok(JsValue::Records {
            keys: rows.columns,
            rows: shaped.collect(),
        })
    }
}

type JsValue = nerv_engine::Value;

fn params_of(params: JsValue) -> Result<Params, nerv_engine::OpError> {
    match params {
        JsValue::Undefined | JsValue::Null => Ok(Params::None),
        JsValue::Array(values) => values
            .into_iter()
            .map(to_sql)
            .collect::<Result<_, _>>()
            .map(Params::Positional),
        JsValue::Object(pairs) => pairs
            .into_iter()
            .map(|(name, value)| Ok((name, to_sql(value)?)))
            .collect::<Result<_, _>>()
            .map(Params::Named),
        _ => Err(nerv_engine::OpError::new(
            "ERR_SQLITE_PARAMS",
            "parameters are an array or an object",
        )),
    }
}

/// A JS value as SQLite keeps it: whole numbers as integers, booleans as 0 and 1.
fn to_sql(value: JsValue) -> Result<Value, nerv_engine::OpError> {
    match value {
        JsValue::Undefined | JsValue::Null => Ok(Value::Null),
        JsValue::Bool(flag) => Ok(Value::Integer(i64::from(flag))),
        JsValue::Number(number)
            if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 =>
        {
            Ok(Value::Integer(number as i64))
        }
        JsValue::Number(number) => Ok(Value::Real(number)),
        JsValue::String(text) => Ok(Value::Text(text)),
        JsValue::Bytes(bytes) => Ok(Value::Blob(bytes)),
        _ => Err(nerv_engine::OpError::new(
            "ERR_SQLITE_PARAMS",
            "a parameter is null, a boolean, a number, a string or a Uint8Array",
        )),
    }
}

fn from_sql(value: Value) -> JsValue {
    match value {
        Value::Null => JsValue::Null,
        Value::Integer(number) => JsValue::Number(number as f64),
        Value::Real(number) => JsValue::Number(number),
        Value::Text(text) => JsValue::String(text),
        Value::Blob(bytes) => JsValue::Bytes(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Database {
        let options = OpenOptions {
            readonly: false,
            create: true,
        };

        Database::open(":memory:", options).unwrap()
    }

    #[test]
    fn insert_and_select_with_positional_and_named_params() {
        let db = memory();

        db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, score REAL)")
            .unwrap();

        let first = db
            .run(
                "INSERT INTO t (name, score) VALUES (?, ?)",
                &Params::Positional(vec![Value::Text("a".into()), Value::Real(1.5)]),
            )
            .unwrap();

        assert_eq!((first.changes, first.last_insert_rowid), (1, 1));

        db.run(
            "INSERT INTO t (name, score) VALUES (:name, $score)",
            &Params::Named(vec![
                ("name".into(), Value::Text("b".into())),
                ("$score".into(), Value::Integer(2)),
            ]),
        )
        .unwrap();

        let rows = db
            .query("SELECT name, score FROM t ORDER BY id", &Params::None, None)
            .unwrap();

        assert_eq!(rows.columns, ["name", "score"]);
        assert_eq!(rows.rows.len(), 2);
        assert_eq!(rows.rows[1], [Value::Text("b".into()), Value::Real(2.0)]);
    }

    #[test]
    fn limit_stops_early() {
        let db = memory();
        let rows = db
            .query(
                "SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3",
                &Params::None,
                Some(1),
            )
            .unwrap();

        assert_eq!(rows.rows.len(), 1);
    }

    #[test]
    fn run_many_inserts_every_row_in_one_transaction() {
        let db = memory();

        db.exec("CREATE TABLE t (name TEXT)").unwrap();

        let rows = vec![
            Params::Positional(vec![Value::Text("a".into())]),
            Params::Positional(vec![Value::Text("b".into())]),
        ];
        let result = db
            .run_many("INSERT INTO t (name) VALUES (?)", &rows)
            .unwrap();

        assert_eq!(result.changes, 2);

        let count = db
            .query("SELECT count(*) FROM t", &Params::None, None)
            .unwrap();

        assert_eq!(count.rows[0][0], Value::Integer(2));
    }

    #[test]
    fn run_many_rolls_back_the_whole_batch_on_a_failing_row() {
        let db = memory();

        db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY)").unwrap();

        let rows = vec![
            Params::Positional(vec![Value::Integer(1)]),
            Params::Positional(vec![Value::Integer(1)]),
        ];

        assert_eq!(
            db.run_many("INSERT INTO t VALUES (?)", &rows)
                .unwrap_err()
                .code,
            "SQLITE_CONSTRAINT"
        );

        let count = db
            .query("SELECT count(*) FROM t", &Params::None, None)
            .unwrap();

        assert_eq!(count.rows[0][0], Value::Integer(0));
    }

    #[test]
    fn unknown_named_parameter_is_rejected() {
        let db = memory();
        let err = db
            .run("SELECT :a", &Params::Named(vec![("b".into(), Value::Null)]))
            .unwrap_err();

        assert_eq!(err.code, "ERR_SQLITE_PARAMS");
    }

    #[test]
    fn constraint_violation_has_sqlite_code() {
        let db = memory();

        db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY)").unwrap();
        db.exec("INSERT INTO t VALUES (1)").unwrap();

        assert_eq!(
            db.exec("INSERT INTO t VALUES (1)").unwrap_err().code,
            "SQLITE_CONSTRAINT"
        );
    }

    #[test]
    fn readonly_open_rejects_writes() {
        let path = std::env::temp_dir().join(format!("nerv-core-ro-{}.db", std::process::id()));
        let path = path.to_str().unwrap();
        let rw = OpenOptions {
            readonly: false,
            create: true,
        };
        let ro = OpenOptions {
            readonly: true,
            create: false,
        };

        Database::open(path, rw)
            .unwrap()
            .exec("CREATE TABLE t (x)")
            .unwrap();

        let err = Database::open(path, ro)
            .unwrap()
            .exec("INSERT INTO t VALUES (1)")
            .unwrap_err();

        std::fs::remove_file(path).unwrap();

        assert_eq!(err.code, "SQLITE_READONLY");
    }
}
