# Vendored numbat

This directory contains a trimmed copy of the **numbat** crate, version 1.24.0.

- Upstream: https://github.com/sharkdp/numbat
- Published crate: https://crates.io/crates/numbat/1.24.0
- License: MIT OR Apache-2.0

The source is vendored so Pirsa's calculator can be built offline and so unused
language features, modules, and dependencies can be removed. Changes from
upstream are limited to removing unused code and replacing the embedded module
loader; the calculator semantics for the supported expressions are unchanged.
