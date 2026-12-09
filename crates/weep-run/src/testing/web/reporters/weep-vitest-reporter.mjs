// WEEP's reporter for Vitest (3 and later: the reported-tasks API), passed
// to the user's run as `--reporter <this file>`. It writes WEEP's test
// protocol, a line of JSON after a marker, straight to the process's
// standard output (`crates/weep-run/src/testing/web.rs` has the protocol).
// WEEP's own, written from Vitest's public reporter interface.

import { writeSync } from 'node:fs'

const MARK = '##weep-test:'

function send(record) {
  const line = MARK + JSON.stringify(record) + '\n'
  const bytes = Buffer.from(line, 'utf8')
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

// The titles from the outermost `describe` to the task itself.
function path(task) {
  const names = []
  for (let at = task; at && at.type !== 'module'; at = at.parent) names.unshift(at.name)
  return names
}

function file(task) {
  return task.module ? task.module.moduleId : task.moduleId
}

// The first frame of a stack that lies in `inFile`: where a test failed.
function frame(error, inFile) {
  const stacks = Array.isArray(error.stacks) ? error.stacks : []
  const own = stacks.find((s) => s.file === inFile) || stacks[0]
  if (own) return { file: own.file, line: own.line, column: own.column }
  return {}
}

function failure(error, inFile) {
  const at = frame(error, inFile)
  return {
    name: text(error.name),
    message: text(error.message) || '',
    stack: text(error.stack),
    // The two sides as the runner printed them, only where it compared.
    expected: error.showDiff === false ? undefined : text(error.expected),
    actual: error.showDiff === false ? undefined : text(error.actual),
    file: at.file,
    line: at.line,
    column: at.column,
  }
}

function place(task) {
  return task.location ? { line: task.location.line, column: task.location.column } : {}
}

function found(collection, out) {
  for (const task of collection) {
    if (task.type === 'suite') {
      found(task.children, out)
    } else {
      out.push(task)
    }
  }
}

// Whether the run's name pattern leaves the test out. Vitest reports such
// a test as skipped, which it is not: it is not of this run. The pattern
// is tried on the name as Vitest 2 joined it (spaces) and as later ones do.
function filtered(pattern, names) {
  if (!(pattern instanceof RegExp)) return false
  const matches = (name) => {
    pattern.lastIndex = 0
    return pattern.test(name)
  }
  return !matches(names.join(' > ')) && !matches(names.join(' ')) && !matches(' ' + names.join(' '))
}

export default class WeepVitestReporter {
  onInit(vitest) {
    this.tasks = new Map()
    this.root = vitest && vitest.config ? vitest.config.root : process.cwd()
    this.pattern = vitest && vitest.config ? vitest.config.testNamePattern : undefined
    this.version = vitest ? vitest.version : undefined
  }

  // Vitest 3 and later call this; an older one never does, says nothing
  // through this reporter, and WEEP reads its own report instead.
  onTestRunStart() {
    send({ e: 'run', runner: 'vitest', version: this.version, root: this.root })
  }

  onTestModuleCollected(module) {
    const all = []
    found(module.children, all)
    const tests = all.filter((test) => !filtered(this.pattern, path(test)))
    send({ e: 'file', file: module.moduleId, count: tests.length })
    for (const test of tests) {
      this.tasks.set(test.id, { file: module.moduleId, path: path(test) })
      const mode = test.options ? test.options.mode : undefined
      send({
        e: 'found',
        file: module.moduleId,
        path: path(test),
        skip: mode === 'skip' || mode === 'todo',
        ...place(test),
      })
    }
  }

  onTestSuiteReady(suite) {
    send({ e: 'suite', file: file(suite), path: path(suite), ...place(suite) })
  }

  onTestSuiteResult(suite) {
    send({ e: 'suite-end', file: file(suite), path: path(suite) })
  }

  onTestCaseReady(test) {
    if (filtered(this.pattern, path(test))) return
    send({ e: 'start', file: file(test), path: path(test), ...place(test) })
  }

  onTestCaseResult(test) {
    if (filtered(this.pattern, path(test))) return
    const result = test.result()
    const diagnostic = test.diagnostic()
    const inFile = file(test)
    const state =
      result.state === 'passed' ? 'pass' : result.state === 'failed' ? 'fail' : 'skip'
    send({
      e: 'end',
      file: inFile,
      path: path(test),
      state,
      ms: diagnostic ? diagnostic.duration : undefined,
      note: text(result.note),
      errors: (result.errors || []).map((error) => failure(error, inFile)),
      ...place(test),
    })
  }

  onUserConsoleLog(log) {
    const task = this.tasks.get(log.taskId)
    send({
      e: 'out',
      file: task ? task.file : undefined,
      path: task ? task.path : undefined,
      stream: log.type === 'stderr' ? 'stderr' : 'stdout',
      text: text(log.content) || '',
    })
  }

  onTestModuleEnd(module) {
    const diagnostic = module.diagnostic()
    send({
      e: 'file-end',
      file: module.moduleId,
      ms: diagnostic ? diagnostic.duration : undefined,
      errors: module.errors().map((error) => failure(error, module.moduleId)),
    })
  }

  onTestRunEnd(modules, errors) {
    // A file that could not be collected is never started: say it here.
    send({
      e: 'done',
      errors: (errors || []).map((error) => failure(error, undefined)),
    })
  }
}
