// WEEP's reporter for Mocha (8 and later), passed to the user's run as
// `--reporter <this file>`. It writes WEEP's test protocol, a line of JSON
// after a marker, straight to the process's standard output
// (`crates/weep-run/src/testing/web.rs` has the protocol). WEEP's own,
// written from Mocha's public reporter interface (the runner's events).

'use strict'

const { writeSync } = require('node:fs')

const MARK = '##weep-test:'

function send(record) {
  const bytes = Buffer.from(MARK + JSON.stringify(record) + '\n', 'utf8')
  let at = 0
  let tries = 0
  while (at < bytes.length) {
    try {
      at += writeSync(1, bytes, at)
    } catch (error) {
      // A pipe that is full for the moment: again.
      if (error && error.code === 'EAGAIN' && tries++ < 10000) continue
      return
    }
  }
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
  } catch (_) {
    // Circular or a BigInt: as a string.
  }
  return String(value)
}

// `at ... (file:line:column)` or `at file:line:column`: the first frame
// in `inFile`.
function frame(stack, inFile) {
  if (!stack || !inFile) return {}
  for (const line of String(stack).split('\n')) {
    const trimmed = line.trim()
    const found = /\(?((?:file:\/\/)?(?:[A-Za-z]:)?[^():\s][^():]*):(\d+):(\d+)\)?$/.exec(trimmed)
    if (!found || !trimmed.startsWith('at ')) continue
    let file = found[1]
    if (file.startsWith('file://')) {
      try {
        file = require('node:url').fileURLToPath(file)
      } catch (_) {
        continue
      }
    }
    // Node prints a CommonJS file's path against the working directory.
    file = require('node:path').resolve(file)
    if (file === inFile) return { file, line: Number(found[2]), column: Number(found[3]) }
  }
  return {}
}

function failure(error, inFile) {
  const err = error || {}
  const compared = err.showDiff !== false && 'expected' in err && 'actual' in err
  return {
    name: text(err.name),
    message: text(err.message) || text(err) || '',
    stack: text(err.stack),
    expected: compared ? shown(err.expected) : undefined,
    actual: compared ? shown(err.actual) : undefined,
    ...frame(err.stack, inFile),
  }
}

// The titles from the outermost `describe` to the test or suite itself.
function path(item) {
  return typeof item.titlePath === 'function' ? item.titlePath() : [item.title]
}

function fileOf(item) {
  for (let at = item; at; at = at.parent) {
    if (at.file) return at.file
  }
  return undefined
}

function WeepMochaReporter(runner) {
  const files = new Set()
  let running = null
  let restore = null

  function open(file) {
    if (file && !files.has(file)) {
      files.add(file)
      send({ e: 'file', file })
    }
  }

  // What a test writes while it runs is its output. Only where the tests
  // run in this process (not under `--parallel`, whose workers write for
  // themselves).
  function capture(test) {
    release()
    const streams = [
      ['stdout', process.stdout],
      ['stderr', process.stderr],
    ]
    const originals = streams.map(([, stream]) => stream.write)
    streams.forEach(([name, stream]) => {
      stream.write = function (chunk, encoding, callback) {
        const said = typeof chunk === 'string' ? chunk : Buffer.from(chunk).toString('utf8')
        send({ e: 'out', file: fileOf(test), path: path(test), stream: name, text: said })
        const done = typeof encoding === 'function' ? encoding : callback
        if (typeof done === 'function') done()
        return true
      }
    })
    restore = () => streams.forEach(([, stream], index) => (stream.write = originals[index]))
  }

  function release() {
    if (restore) restore()
    restore = null
  }

  runner.on('start', () => {
    send({ e: 'run', runner: 'mocha', root: process.cwd(), count: runner.total })
  })
  runner.on('suite', (suite) => {
    if (suite.root) return
    open(fileOf(suite))
    send({ e: 'suite', file: fileOf(suite), path: path(suite) })
  })
  runner.on('suite end', (suite) => {
    if (suite.root) return
    send({ e: 'suite-end', file: fileOf(suite), path: path(suite) })
  })
  runner.on('test', (test) => {
    open(fileOf(test))
    running = test
    send({ e: 'start', file: fileOf(test), path: path(test) })
    if (!runner.isParallelMode || !runner.isParallelMode()) capture(test)
  })
  runner.on('pass', (test) => {
    release()
    send({ e: 'end', file: fileOf(test), path: path(test), state: 'pass', ms: test.duration, errors: [] })
  })
  runner.on('pending', (test) => {
    open(fileOf(test))
    send({ e: 'end', file: fileOf(test), path: path(test), state: 'skip', errors: [] })
  })
  runner.on('fail', (item, error) => {
    release()
    const file = fileOf(item)
    open(file)
    // A failed hook is no test of its own: it is said of the file.
    if (item.type === 'hook') {
      send({ e: 'file-end', file, errors: [{ ...failure(error, file), hook: item.title }] })
      return
    }
    send({
      e: 'end',
      file,
      path: path(item),
      state: 'fail',
      ms: item.duration,
      errors: [failure(error, file)],
    })
  })
  runner.on('test end', (test) => {
    if (running === test) running = null
    release()
  })
  runner.once('end', () => {
    release()
    for (const file of files) send({ e: 'file-end', file, errors: [] })
    send({ e: 'done', errors: [] })
  })
}

module.exports = WeepMochaReporter
