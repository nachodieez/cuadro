# Install

## Download a binary

The quickest way. Grab the archive for your system from the
[releases page](https://github.com/SpollaL/datasight/releases), unpack it, and put
`datasight` somewhere on your `PATH`:

| System | File |
|---|---|
| Linux (Intel/AMD) | `datasight-x86_64-unknown-linux-gnu.tar.xz` |
| Linux (ARM) | `datasight-aarch64-unknown-linux-gnu.tar.xz` |
| macOS (Apple silicon) | `datasight-aarch64-apple-darwin.tar.xz` |
| macOS (Intel) | `datasight-x86_64-apple-darwin.tar.xz` |
| Windows | `datasight-x86_64-pc-windows-msvc.zip` |

## Build it with cargo

You need Rust 1.75 or newer ([rustup](https://rustup.rs) installs it).

```bash
cargo install datasight
```

## Check it works

```bash
datasight --version
```
