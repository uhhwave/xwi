# stubs/

`stub-x64.exe` is the xWI runtime engine (`engine/rt`) before `xwi build`
patches in the plan, icon, version info and appends the payload overlay.
`xwi` ships beside this directory and copies the stub for every build; the
stub is never embedded in `xwi`.

`xwi` looks for `stub-x64.exe` in `stubs/` next to the `xwi` executable,
searching upward from the executable and then upward from the current working
directory (so running from a project subfolder finds the repo's `stubs/`).
Fallback is `./stubs/`. Override for one build with `--stub <path>` or
`XWI_STUB`.

## Rebuild

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-stub.ps1
```

Requires CMake >= 3.28 and MSVC x64. The engine uses the static CRT (`/MT`),
so installers built from the stub have no VC++ runtime dependency.

`stub-arm64.exe` is deferred for v1; `xwi doctor` reports it as an optional
warning while x64 installers remain fully supported.
