# Security Policy

## Supported Versions

Security fixes are released for the latest minor version of `sharp-rs` and `sharp-rs-sys`.

| Version | Supported |
| :--- | :--- |
| `0.4.x` | Yes |
| `0.3.x` | No |
| `0.2.x` | No |
| `0.1.x` | No |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report them privately using [GitHub Security Advisories](https://github.com/alenpaulvarghese/sharp-rs/security/advisories/new). Include:

- A clear description of the issue and its impact (crash, memory corruption, DoS, information disclosure, etc.).
- Minimal reproduction steps or a sample input file.
- The `sharp-rs` version, target platform, and whether `bundled` or system `libvips` was used.

You can expect an initial response within 72 hours.

## Untrusted Input Threat Model

`sharp-rs` wraps `libvips` (C/C++) and is designed with safe defaults for user uploads, with important boundaries documented in [`README.md`](README.md#untrusted-input):

- **SVG is disabled by default.** Only enable `allow_svg()` for trusted SVG input; crafted SVGs can cause stack overflows or excessive CPU time in the underlying parser.
- **Tighten `limit_input_pixels` for web services.** The default (`16383 * 16383`) matches Node's `sharp` and can allow over 1 GB of decoded pixel buffers for worst-case inputs.
- **Treat `SharpError::Vips` messages as server logs, not client output.** `libvips` shares a single error buffer across the process, so concurrent failing pipelines can mix error text.
- **Upstream `libvips` CVEs.** When using the default `bundled` feature, `sharp-rs-sys` downloads a checksum-pinned `@img/sharp-libvips-*` release. Security updates to `libvips` are shipped by bumping the pinned version in `sharp-rs-sys/build.rs`.
