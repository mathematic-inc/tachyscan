# Upstream regression corpus

These files are copied unchanged from `regex` 1.13.2 (`testdata/`), by the
Rust project developers, under the MIT or Apache-2.0 license (see the license
files in this folder). They are the files that hold single-pattern
leftmost-first tests. The differential tests in `fixtures/diff` compile each
of those tests as a static matcher and compare it with the pinned `regex`
release.
