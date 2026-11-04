# Contributing

`cargo test` needs nothing installed: it downloads a pinned libvips on first build, and no Node or network is needed after that.

## Tests

| Suite | What it checks |
| :--- | :--- |
| `sharp-rs/tests/api.rs` | The public API. |
| `sharp-rs/tests/parity.rs` | 983 cases against output from Node's sharp, stored in `tests/parity/`. |
| `sharp-rs/tests/hostile.rs` | Corrupt and malicious input. Anything that could crash runs in a child process. |
| `sharp-rs/tests/stress.rs` | Leaks and concurrency. Unix only. |
| `fuzz/` | See [`fuzz/README.md`](fuzz/README.md). |

`#[ignore = "LIMITATION: ..."]` tests document known problems that can't be fixed from here. Run them with `cargo test -p sharp-rs --test hostile -- --ignored`, and the exhaustive byte-flipping sweeps with `-- --ignored exhaustive`.

## Make sure a new test can fail

A test that can't fail is worse than none. This project has had a leak test that loaded a text file, a comparison that passed deliberately broken code, and a fuzzer that couldn't reach the bug it was looking for. So after writing a test, break the code it protects and check that it fails.

## Changing behaviour

Sizing, alpha, colour and encoder settings should match Node's sharp unless `README.md` says otherwise. If a change is meant to alter output, regenerate the expected results and say why in the commit:

```sh
cd sharp-rs/tests/parity && npm install sharp@0.35.5 && node generate.cjs
```

Other fixtures are regenerated the same way, with `generate.cjs` in `sharp-rs/tests/fixtures`, `sharp-rs/tests/hostile` and `fuzz/seeds`.

## Updating libvips

Update `VERSION` and the checksums in `sharp-rs-sys/build.rs`. Check any new or changed bindings in `src/bindings.rs` against the headers from `@img/sharp-libvips-dev`, as a wrong declaration fails silently. Then regenerate the parity results with the matching version of sharp.

## Before sending a change

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

Unsafe code belongs in `sharp-rs/src/vips.rs`.

Benchmarks are in [`bench/`](bench/README.md).
