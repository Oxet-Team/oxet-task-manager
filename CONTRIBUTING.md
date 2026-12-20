# Contributing

This repository is private until launch. These rules apply to Oxet team members and invited contributors.

## Ground rules

- One app = one repository = one folder. Do not add another app to this workspace.
- No webviews, browser engines, JavaScript runtimes, GPU UI renderers, or shared resident runtimes.
- Keep process/system Win32 calls inside `tm-win` and UI window/control code inside `tm-ui`.
- Keep `tm-core` free of Windows and UI dependencies.
- Do not add a dependency without considering binary size, memory, background threads, and license obligations.
- Sign off every commit (`git commit -s`) to certify the Developer Certificate of Origin 1.1.

## Before opening a pull request

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Describe user-visible changes, resource impact, and any new Windows API usage in the pull request.
