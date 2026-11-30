# Nimblesite.LspProfiler.DotNet.Engine

The out-of-process .NET profiling engine that the [`lsp-profiler-dotnet`](https://crates.io/crates/lsp-profiler-dotnet) crate launches. Part of [lspkit](https://lspkit.dev).

Each runtime id has its own framework-dependent build (net8.0, rolls forward to the latest installed major) under `tools/<rid>/`: `linux-x64`, `linux-arm64`, `osx-x64`, `osx-arm64`, `win-x64` and `win-arm64`.

## Use

Reference the package at the same version as `lsp-profiler-dotnet`:

```xml
<PackageReference Include="Nimblesite.LspProfiler.DotNet.Engine" Version="x.y.z" />
```

After `dotnet restore`, the `LspProfilerDotNetEngineTools` property names the `tools/` folder:

```sh
dotnet msbuild -getProperty:LspProfilerDotNetEngineTools
```

Ship `tools/<rid>/` beside your language server, or point `LSP_PROFILER_DOTNET_ENGINE` at its `lsp-profiler-dotnet-engine` executable. NuGet does not keep Unix file modes, so `chmod +x` the executable on Linux and macOS.

## Licenses

The engine is MIT ([LICENSE](LICENSE)). [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) carries the license and notices of every library each build ships.
