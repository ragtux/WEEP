# C and C++ in WEEP

WEEP uses separate tree-sitter grammars for C and C++. Highlighting, folding,
comments and the Symbols tool work with Smart Mode off. The Symbols tool
lists a member function defined outside its class under the class when the
file declares it. WEEP reads `.h` as C
and `.hpp`, `.hh` and `.hxx` as C++. Extensions are matched without regard
to case, so `.C` and `.H` are C too, as on Windows and on any volume that
does not keep the case apart. The compiler flags clangd uses for a
header can depend on the source file that includes it.

## Enable Smart Mode

1. Install clangd and put it on `PATH`. Check with `clangd --version`.
2. Open the project folder and a C or C++ file. Turn on Smart Mode.
3. For project-specific include paths and defines, give clangd a
   `compile_commands.json` or `compile_flags.txt`. For example, with CMake
   and Ninja, run `cmake -S . -B build -G Ninja -DCMAKE_EXPORT_COMPILE_COMMANDS=ON`.

C and C++ share one clangd process per project root. For a compilation
database outside clangd's search path, set `lsp.clangd.arguments` in your
user settings and restart Smart Mode. WEEP ignores launch arguments in
the workspace's `.fleet/settings.json`.

```json
{
  "lsp.clangd.arguments": ["--compile-commands-dir=/path/to/build"]
}
```

## Debug an executable

Build the program with debug information and put `lldb-dap` on `PATH`.
Point a `command` configuration in `.fleet/run.json` at the executable.
On Windows, include the `.exe` extension.

```json
{
  "configurations": [
    {
      "type": "command",
      "name": "Debug hello",
      "program": "$PROJECT_DIR$/build/hello"
    }
  ]
}
```

Set a breakpoint and debug **Debug hello** from **Run & Debug**.
Rebuild the executable after you change the source.
