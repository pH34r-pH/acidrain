# Contributing

You need Windows 11, [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo test --release --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
target\release\acidrain.exe --shot shots --demo --pair   # renders to files, without touching your desktop
```

- **Keep it light.** It should stay under half a percent of a desktop CPU and create no GPU context. Say what you measured.
- **Show readings, not noise.** Motion in the rig has to mean something, and panels are charts, numbers and abbreviations.
- **Patch nothing.** Theming uses documented settings, and `--undo` has to restore every one.
- **Use `--demo` for screenshots.** Real ones show your accounts and usage.

With the bundled fonts and plates installed, `./tools/check-renders.ps1` checks both painted views, the streaming panels and both generated templates. CI uses a disposable profile.

To add a usage meter you may not need code at all: see "Add a meter" in the README.

See the [desktop architecture review](docs/layout-review.md) for profile, widget and background extension points and local measurements.
