# Contributing

Thank you for wanting to help. For anything larger than a small fix, open an issue first, so nobody does work that does
not fit.

1. Read [Architecture](../docs/architecture.md). The rules that keep copies able to talk to each other matter most: there is
   no server to update, so a mistake in what is sent stays.
2. Make a branch for one change.
3. Add a test that fails without it.
4. Run `powershell -ExecutionPolicy Bypass -File scripts/check.ps1`.
5. Open a pull request that says what changes for the person using the app.

Building and testing are described in [Development](../docs/development.md). What you contribute is under the
[MIT licence](../LICENSE).
