# wiiload-oxide

[![Sponsor](https://img.shields.io/badge/Sponsor-DevYukine-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/DevYukine)

Sends homebrew to a Wii over the network or a USB Gecko, a Rust version of [wiiload](https://github.com/devkitPro/wiiload).

[Features](#supported-features) · [Install](#install) · [Quick start](#quick-start) · [Options](#options)

## Supported features

| Area | What is there |
|---|---|
| Network | Upload to the Homebrew Channel over TCP, by name or IPv4 address |
| USB Gecko | Upload through a serial device file on Linux and macOS |
| Compression | Files are compressed when that makes them smaller. ZIP files are sent as they are |
| Arguments | Strings that the program on the Wii receives |

## Install

You need [rustup](https://rustup.rs/). It reads `rust-toolchain.toml` and installs the toolchain that the project names.

```sh
# wiiload, into ~/.cargo/bin
cargo install --locked --git https://github.com/homebrew-oxide/wiiload-oxide wiiload
```

## Quick start

Open the Homebrew Channel on your Wii. It shows the address of the console. Put that address in place of the one below.

```sh
# Tell wiiload where the Wii is
export WIILOAD=tcp:192.168.0.30

# Send a program and start it
wiiload boot.dol

# Send a program with arguments
wiiload boot.dol first second
```

Without arguments, the program receives its file name. With arguments, it receives only those.

## Options

The environment variable `WIILOAD` names the destination.

| Option | Use it to |
|---|---|
| `WIILOAD=tcp:<host>` | Send over the network, to port 4299 |
| `WIILOAD=<device>` | Send through a USB Gecko, for example `/dev/ttyUSB0` |

USB Gecko devices do not work on Windows. Uploads have been tried against a test server and serial device files on the computer, not against a Wii or a USB Gecko.

## Development

```sh
cargo test
```

The tests run on your computer and need no console.

## Built with

- **Rust** nightly.
- **rustix** for the serial device.

## Contributing

Issues are welcome, and so are changes with a test. Run `cargo test` first. Commit subjects follow [Conventional Commits](https://www.conventionalcommits.org/).

## License

[GPL version 2 or later](LICENSE). `crates/zlib6` is [Zlib](crates/zlib6/LICENSE). [NOTICE](NOTICE) names the upstream version.

## Acknowledgments

The protocol and behavior come from [wiiload](https://github.com/devkitPro/wiiload) by dhewg.
