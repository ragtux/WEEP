// WEEP's reporter for Jest (27 and later: the jest-circus events), passed
// to the user's run as `--reporters <this file>`. It writes WEEP's test
// protocol, a line of JSON after a marker, straight to the process's
// standard output (`crates/weep-run/src/testing/web.rs` has the protocol).
// WEEP's own, written from Jest's public reporter interface.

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

// Jest colours its messages whatever the output is.
function plain(value) {
  const s = text(value)
  // eslint-disable-next-line no-control-regex
  return s === undefined ? undefined : s.replace(/\u001b\[[0-9;]*m/g, '')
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
    const found = /\(?((?:[A-Za-z]:)?[^():\s][^():]*):(\d+):(\d+)\)?\s*$/.exec(line.trim())
    if (found && line.trim().startsWith('at ') && found[1] === inFile) {
      return { file: found[1], line: Number(found[2]), column: Number(found[3]) }
    }
  }
  return {}
}

function failures(result, inFile) {
  const messages = result.failureMessages || []
  const details = result.failureDetails || []
  return messages.map((message, index) => {
    const detail = details[index] || {}
    const matcher = detail.matcherResult
    const stack = plain(message)
    const compared = matcher && 'expected' in matcher && 'actual' in matcher
    return {
      message: plain(detail.message) || (stack || '').split('\n    at ')[0],
      stack,
      expected: compared ? shown(matcher.expected) : undefined,
      actual: compared ? shown(matcher.actual) : undefined,
      ...frame(stack, inFile),
    }
  })
}

function place(result) {
  return result.location ? { line: result.location.line, column: result.location.column + 1 } : {}
}

class WeepJestReporter {
  constructor(globalConfig) {
    this.config = globalConfig || {}
  }

  onRunStart() {
    send({ e: 'run', runner: 'jest', root: this.config.rootDir })
  }

  onTestFileStart(test) {
    send({ e: 'file', file: test.path })
  }

  onTestCaseStart(test, info) {
    send({ e: 'start', file: test.path, path: [...(info.ancestorTitles || []), info.title] })
  }

  onTestCaseResult(test, result) {
    this.report(test.path, result, true)
  }

  report(file, result, live) {
    const status = result.status
    // Left out by the run's name pattern: not of this run.
    if (status === 'pending' && this.config.testNamePattern) {
      const pattern = new RegExp(this.config.testNamePattern, 'i')
      if (!pattern.test(result.fullName)) return
    }
    const state = status === 'passed' ? 'pass' : status === 'failed' ? 'fail' : 'skip'
    if (live) this.live.add(file + '\n' + result.fullName)
    send({
      e: 'end',
      file,
      path: [...(result.ancestorTitles || []), result.title],
      state,
      ms: typeof result.duration === 'number' ? result.duration : undefined,
      note: status === 'todo' ? 'todo' : undefined,
      errors: failures(result, file),
      ...place(result),
    })
  }

  get live() {
    if (!this.reported) this.reported = new Set()
    return this.reported
  }

  onTestFileResult(test, fileResult) {
    const file = test.path
    // What was not said while the file ran (a runner without the case
    // events, skipped tests).
    for (const result of fileResult.testResults || []) {
      if (!this.live.has(file + '\n' + result.fullName)) this.report(file, result, false)
    }
    // Jest keeps a file's console until the file is done.
    for (const entry of fileResult.console || []) {
      send({
        e: 'out',
        file,
        stream: entry.type === 'error' || entry.type === 'warn' ? 'stderr' : 'stdout',
        text: text(entry.message) + '\n',
      })
    }
    const errors = []
    if (fileResult.testExecError || (fileResult.failureMessage && !(fileResult.testResults || []).length)) {
      const error = fileResult.testExecError || {}
      errors.push({
        message: plain(error.message) || plain(fileResult.failureMessage) || 'The file failed to run',
        stack: plain(error.stack) || plain(fileResult.failureMessage),
      })
    }
    const perf = fileResult.perfStats || {}
    send({
      e: 'file-end',
      file,
      ms: typeof perf.runtime === 'number' ? perf.runtime : undefined,
      errors,
    })
  }

  onRunComplete() {
    send({ e: 'done', errors: [] })
  }
}

module.exports = WeepJestReporter
