# Contributing to REngine

Start with the [build instructions](README.md#getting-started) and the [architecture](docs/ARCHITECTURE.md). Each phase should leave a working, testable workspace. Keep a change focused on one behavior or boundary and include a test that demonstrates it.

## Local checks

Run from the repository root on stable Rust. CI uses the committed lockfile on Windows and Ubuntu.

```sh
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Use `cargo fmt --all` to apply formatting. Update `Cargo.lock` in the same change as dependency updates. Check `cargo tree -p rengine_server` when moving code across crate boundaries. The server must remain independent of windowing, GPU, audio, AI and credential libraries.

## Design and review

- Use English for source, documentation, issues, pull requests and commit messages.
- Inherit workspace metadata, dependencies and lints. Document public types and invariants. Return typed errors with `thiserror`. Avoid panic paths, `unwrap()`, `expect()`, `unsafe` and `Rc<RefCell<T>>`.
- Pass owned data or immutable views across boundaries. Keep HTTP, keyring access and network waits off the UI thread.
- Keep local handles and credentials out of project and network types. Use synthetic fixtures. Never paste API keys, invite codes, user prompts or raw provider traces into reports.
- Update protocol examples and tests together. Explain compatibility, rollback and validation whenever a wire shape changes.
- Connect every visible action to real behavior. Include reproduction steps and a screenshot for UI changes. Document any platform or hardware you could not test.

For a bug report, include the commit, operating system, `rustc -Vv`, minimal reproduction and expected outcome. Report security issues privately to the maintainers before public disclosure.

## Licensing

Unless explicitly stated otherwise, contributions submitted for inclusion are dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at the recipient's option.
