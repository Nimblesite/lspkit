# @nimblesite/lspkit-consumer-kit

What a language server built on [lspkit](https://lspkit.dev) needs from lspkit's source to run the profiler's end-to-end tests, published at the same version as the crates:

- `dotnet/fixtures/`: the .NET programs the profiler tests profile (`HotLeakApp`, `HotLeakAppFs`), as source, with the `dotnet/Directory.Build.props` they build with.
- `docs/specs/`: `LSP-PROFILER-SPEC.md` and `LSP-PULL-SPEC.md`, which consumer tests cite.
- `test-support/`: the Rust test helpers.
- `scripts/typediagram/run-cli.mjs`.

Add it as a dev dependency and read it from `node_modules/@nimblesite/lspkit-consumer-kit/`:

```sh
npm install --save-dev --save-exact @nimblesite/lspkit-consumer-kit@x.y.z
```

MIT licensed ([LICENSE](LICENSE)).
