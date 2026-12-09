// WEEP's reporter for Node's own test runner (`node --test`, Node 20 and
// later), passed to the user's run as `--test-reporter=<this file>` with
// `--test-reporter-destination=stdout`. It yields WEEP's test protocol, a
// line of JSON after a marker (`crates/weep-run/src/testing/web.rs` has
// the protocol). WEEP's own, written from the events Node documents for
// custom reporters.

import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const MARK = '##weep-test:'

function line(record) {
  return MARK + JSON.stringify(record) + '\n'
}

function text(value) {
  if (value === undefined || value === null) return undefined
  return typeof value === 'string' ? value : String(value)
}

// A value as a comparison shows it: a string as it is, anything else as
// JSON where it has one.
function shown(value) {
  if (typeof value === 'string') return value
  try {
    const json = JSON.stringify(value, null, 2)
    if (json !== undefined) return json
  } catch {
    // Circular or a BigInt: as a string.
  }
  return String(value)
}

function fileOf(data) {
  if (!data.file) return undefined
  if (data.file.startsWith('file://')) {
    try {
      return fileURLToPath(data.file)
    } catch {
      return data.file
    }
  }
  return resolve(data.file)
}

// `at ... (file:line:column)` or `at file:line:column`: the first frame
// in `inFile`.
function frame(stack, inFile) {
  if (!stack || !inFile) return {}
  for (const raw of String(stack).split('\n')) {
    const trimmed = raw.trim()
    const found = /\(?((?:file:\/\/)?(?:[A-Za-z]:)?[^():\s][^():]*):(\d+):(\d+)\)?$/.exec(trimmed)
    if (!found || !trimmed.startsWith('at ')) continue
    const file = fileOf({ file: found[1] })
    if (file === inFile) return { file, line: Number(found[2]), column: Number(found[3]) }
  }
  return {}
}

// The runner wraps what a test threw: the cause is the test's own error.
function failure(error, inFile) {
  const outer = error || {}
  const cause = outer.cause && typeof outer.cause === 'object' ? outer.cause : outer
  const compared = 'expected' in cause && 'actual' in cause
  return {
    name: text(cause.name),
    message: text(cause.message) || text(outer.message) || '',
    stack: text(cause.stack) || text(outer.stack),
    expected: compared ? shown(cause.expected) : undefined,
    actual: compared ? shown(cause.actual) : undefined,
    kind: text(outer.failureType),
    ...frame(cause.stack || outer.stack, inFile),
  }
}

export default async function* weepNodeReporter(source) {
  yield line({ e: 'run', runner: 'node', version: process.version, root: process.cwd() })
  // Per file, the names of the tests open at each nesting: a result's
  // name is the last part of its path.
  const open = new Map()
  const files = new Set()
  const ended = new Set()
  // What was enqueued, by file and id (Node 24 gives ids), for the path of
  // a test that starts; and the tests that have tests of their own.
  const known = new Map()
  const parents = new Set()
  const stack = (file) => {
    if (!open.has(file)) open.set(file, [])
    return open.get(file)
  }
  const path = (file, data) => [...stack(file).slice(0, data.nesting), data.name]
  const key = (file, names) => file + '\n' + names.join('\n')
  // The path of an enqueued test from its parents' ids; nothing where
  // the chain is not known.
  const chain = (file, id) => {
    const names = []
    for (let at = id, steps = 0; at; steps++) {
      const item = known.get(file + '#' + at)
      if (!item || steps > 64) return undefined
      names.unshift(item.name)
      at = item.parent
    }
    return names
  }
  for await (const event of source) {
    const data = event.data || {}
    const file = fileOf(data)
    const records = []
    // The file's own entry (the process that runs it) is no test: what a
    // file's tests say carries `entryFile` where Node gives ids.
    const inFile = data.entryFile !== undefined && data.testId !== undefined
    if (file && !files.has(file) && event.type.startsWith('test:')) {
      files.add(file)
      records.push({ e: 'file', file })
    }
    const suite = data.details && data.details.type === 'suite'
    switch (event.type) {
      case 'test:enqueue':
        if (inFile) {
          known.set(file + '#' + data.testId, { name: data.name, parent: data.parentId, type: data.type })
        }
        break
      case 'test:dequeue': {
        if (!inFile) break
        const item = known.get(file + '#' + data.testId)
        const names = chain(file, data.testId)
        if (!item || !names) break
        if (data.parentId) {
          const above = chain(file, data.parentId)
          if (above) parents.add(key(file, above))
        }
        records.push({
          e: item.type === 'suite' ? 'suite' : 'start',
          file,
          path: names,
          line: data.line,
          column: data.column,
        })
        break
      }
      case 'test:start': {
        const names = stack(file)
        names.length = data.nesting
        if (data.nesting > 0) parents.add(key(file, names))
        names.push(data.name)
        break
      }
      case 'test:pass':
      case 'test:fail': {
        const names = path(file, data)
        const ms = data.details ? data.details.duration_ms : undefined
        const error = data.details ? data.details.error : undefined
        // A suite fails with its tests; only an error of its own is news.
        const own = error && error.failureType !== 'subtestsFailed'
        if (suite) {
          records.push({
            e: 'suite-end',
            file,
            path: names,
            ms,
            errors: event.type === 'test:fail' && own ? [failure(error, file)] : [],
          })
          break
        }
        // A test with tests of its own failed by itself only when the
        // error is its own.
        const failed = event.type === 'test:fail' && (own || !parents.has(key(file, names)))
        const skipped = data.skip !== undefined || data.todo !== undefined
        const note = typeof data.skip === 'string' ? data.skip : typeof data.todo === 'string' ? data.todo : undefined
        records.push({
          e: 'end',
          file,
          path: names,
          state: failed ? 'fail' : skipped ? 'skip' : 'pass',
          ms,
          note,
          line: data.line,
          column: data.column,
          errors: failed ? [failure(error, file)] : [],
        })
        break
      }
      case 'test:stdout':
      case 'test:stderr':
        records.push({
          e: 'out',
          file,
          stream: event.type === 'test:stderr' ? 'stderr' : 'stdout',
          text: text(data.message) || '',
        })
        break
      case 'test:diagnostic':
        break
      case 'test:summary':
        if (data.file) {
          ended.add(file)
          records.push({ e: 'file-end', file, ms: data.duration_ms, errors: [] })
        } else {
          for (const each of files) {
            if (!ended.has(each)) records.push({ e: 'file-end', file: each, errors: [] })
          }
          records.push({ e: 'done', errors: [] })
        }
        break
      default:
        break
    }
    for (const record of records) yield line(record)
  }
}
