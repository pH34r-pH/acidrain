# Contributing

You need Windows 11, [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo test --release
cargo build --release
target\release\acidrain.exe --shot shots --demo   # renders to files, without touching your desktop
```

- **Keep it light.** It should stay under half a percent of a desktop CPU and create no GPU context. Say what you measured.
- **Show readings, not noise.** Motion in the rig has to mean something, and panels are charts, numbers and abbreviations.
- **Patch nothing.** Theming uses documented settings, and `--undo` has to restore every one.
- **Use `--demo` for screenshots.** Real ones show your accounts and usage.

To add a usage meter you may not need code at all: see "Add a meter" in the README.
