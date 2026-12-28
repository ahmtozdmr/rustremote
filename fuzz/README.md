# Broken files and answers

[cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) changes examples at random, millions of times, and reports when a reader panics, hangs or uses too much memory. For development only: nothing here is part of the app, and GitHub does not run it.

| Target | Reads |
|---|---|
| `csv` | host list as CSV |
| `mremoteng` | `confCons.xml` of mRemoteNG |
| `excel` | device passwords from Excel |
| `tables` | port, neighbour, MAC and ARP tables of switches |
| `devices` | inventory, state and firewall answers |

On Linux (on Windows it also needs the C++ AddressSanitizer of Visual Studio):

```bash
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz --locked
node fuzz/seeds.mjs                                       # examples from the unit tests
cargo +nightly fuzz run csv -- -max_total_time=120 -timeout=10
```

A finding is written to `fuzz/artifacts/`. Fix it and add the case as a unit test. Run the target of a reader you changed before a release. Random changes hardly ever nest things deeply; limits on depth and size need unit tests of their own.
