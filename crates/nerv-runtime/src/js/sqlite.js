import { opSync } from "nerv:internal/ops"

// SQLite in the shape of bun:sqlite, which ARK is written against: a query answers at once,
// rows come as objects keyed by column (or as arrays with `values`), and a transaction is a
// function that commits when it returns and rolls back when it throws. `bun:sqlite` is the
// same module.

const isParamBag = (value) => {
  if (Array.isArray(value)) return true

  return value !== null && typeof value === "object" && !ArrayBuffer.isView(value)
}

// `get(1, 2)`, `get([1, 2])` and `get({ $name: 1 })` are all one call.
const paramsOf = (args) => {
  if (args.length === 0) return undefined

  return args.length === 1 && isParamBag(args[0]) ? args[0] : args
}

export class SQLiteError extends Error {
  get name() {
    return "SQLiteError"
  }
}

// Errors keep their SQLite code (`SQLITE_CONSTRAINT` and the like). A value that cannot
// even be passed (a function) stays the caller's TypeError.
const failed = (error) => {
  if (error.code === undefined) return error

  return Object.assign(new SQLiteError(error.message), { code: error.code })
}

// The calls a statement makes on every use take their arguments one by one: spreading them
// costs more than the query itself.
const query = (database, sql, params, values, limit) => {
  try {
    return opSync("sqlite.query", database, sql, params, values, limit)
  } catch (error) {
    throw failed(error)
  }
}

const run = (database, sql, params) => {
  try {
    return opSync("sqlite.run", database, sql, params)
  } catch (error) {
    throw failed(error)
  }
}

const call = (name, ...args) => {
  try {
    return opSync(name, ...args)
  } catch (error) {
    throw failed(error)
  }
}

const CREATE = Symbol("create")

export class Statement {
  #database
  #sql
  #columns

  constructor(token, database, sql) {
    if (token !== CREATE) throw new TypeError("statements are made with db.query() or db.prepare()")

    this.#database = database
    this.#sql = sql
    this.#columns = call("sqlite.prepare", database, sql)
  }

  get columnNames() {
    return [...this.#columns]
  }

  all(...params) {
    return query(this.#database, this.#sql, paramsOf(params), false, 0)
  }

  get(...params) {
    return query(this.#database, this.#sql, paramsOf(params), false, 1)[0] ?? null
  }

  values(...params) {
    return query(this.#database, this.#sql, paramsOf(params), true, 0)
  }

  run(...params) {
    return run(this.#database, this.#sql, paramsOf(params))
  }

  /** Runs this statement once per row of parameters, all in one transaction. */
  runMany(rows) {
    return call("sqlite.runMany", this.#database, this.#sql, rows)
  }

  *iterate(...params) {
    yield* this.all(...params)
  }

  [Symbol.iterator]() {
    return this.iterate()
  }

  finalize() {}

  toString() {
    return this.#sql
  }
}

export class Database {
  #id
  #filename
  #queries = new Map()
  #depth = 0

  constructor(filename = ":memory:", options = {}) {
    const { readonly = false, create = !readonly } = typeof options === "object" && options !== null ? options : {}

    this.#filename = String(filename)
    this.#id = call("sqlite.open", this.#filename, Boolean(readonly), Boolean(create))
  }

  get filename() {
    return this.#filename
  }

  get inTransaction() {
    return this.#depth > 0
  }

  /** A statement kept for this SQL, so a query used in a loop is compiled once. */
  query(sql) {
    const text = String(sql)
    const cached = this.#queries.get(text)

    if (cached) return cached

    const statement = new Statement(CREATE, this.#id, text)

    this.#queries.set(text, statement)

    return statement
  }

  prepare(sql) {
    return new Statement(CREATE, this.#id, String(sql))
  }

  // Without parameters it may be several statements; with them, one.
  run(sql, ...params) {
    if (params.length === 0) {
      call("sqlite.exec", this.#id, String(sql))

      return { changes: 0, lastInsertRowid: 0 }
    }

    return run(this.#id, String(sql), paramsOf(params))
  }

  /** Prepares `sql` once and runs it for every row of parameters, all in one transaction. */
  runMany(sql, rows) {
    return this.query(sql).runMany(rows)
  }

  exec(sql, ...params) {
    return this.run(sql, ...params)
  }

  /**
   * `fn` wrapped in a transaction: BEGIN before it, COMMIT when it returns, ROLLBACK when it
   * throws. Inside another transaction it is a savepoint instead.
   */
  transaction(fn) {
    const wrap = (begin) => (...args) => {
      const depth = this.#depth
      const savepoint = `nerv_${depth}`

      call("sqlite.exec", this.#id, depth === 0 ? begin : `SAVEPOINT ${savepoint}`)
      this.#depth = depth + 1

      try {
        const result = fn(...args)

        call("sqlite.exec", this.#id, depth === 0 ? "COMMIT" : `RELEASE ${savepoint}`)

        return result
      } catch (error) {
        call("sqlite.exec", this.#id, depth === 0 ? "ROLLBACK" : `ROLLBACK TO ${savepoint}; RELEASE ${savepoint}`)
        throw error
      } finally {
        this.#depth = depth
      }
    }

    const transaction = wrap("BEGIN")

    transaction.deferred = wrap("BEGIN DEFERRED")
    transaction.immediate = wrap("BEGIN IMMEDIATE")
    transaction.exclusive = wrap("BEGIN EXCLUSIVE")

    return transaction
  }

  close() {
    this.#queries.clear()
    opSync("sqlite.close", this.#id)
  }

  [Symbol.dispose]() {
    this.close()
  }
}

export default Database
