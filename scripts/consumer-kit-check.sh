#!/bin/sh
# [REL-CONSUMER-ASSETS] Check the registry packages a consumer takes instead of
# a source checkout (#42, #69, #70), the way a consumer takes them: pack both
# for one runtime id, restore the engine NuGet package through a
# PackageReference, and build every fixture from the npm kit installed into a
# project outside this repository.
#
# Usage: scripts/consumer-kit-check.sh <dist-dir> <rid>
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <dist-dir> <rid>" >&2
  exit 2
fi
dist=$1
rid=$2
version=0.0.0-ci
root=$(cd "$(dirname "$0")/.." && pwd)
consumer=$(mktemp -d)
trap 'rm -rf "$consumer"' EXIT

sh "$root/scripts/pack-dotnet-engine.sh" "$version" "$dist" "$rid"
sh "$root/scripts/pack-consumer-kit.sh" "$version" "$dist"
dist=$(cd "$dist" && pwd)

# The engine: a PackageReference and a restore, from the packed feed plus
# nuget.org (the net8.0 targeting pack), into a private packages folder.
mkdir -p "$consumer/engine"
cat > "$consumer/engine/Consumer.csproj" <<EOF
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net8.0</TargetFramework>
    <RestorePackagesPath>$consumer/packages</RestorePackagesPath>
    <RestoreSources>$dist;https://api.nuget.org/v3/index.json</RestoreSources>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Nimblesite.LspProfiler.DotNet.Engine" Version="$version" />
  </ItemGroup>
</Project>
EOF
dotnet restore "$consumer/engine" --nologo
tools=$(dotnet msbuild "$consumer/engine" -getProperty:LspProfilerDotNetEngineTools)
case "$rid" in
  win-*) executable=lsp-profiler-dotnet-engine.exe ;;
  *) executable=lsp-profiler-dotnet-engine ;;
esac
for want in "$rid/$executable" "$rid/lsp-profiler-dotnet-engine.dll" \
  ../LICENSE ../THIRD-PARTY-NOTICES.md; do
  if [ ! -f "$tools$want" ]; then
    echo "engine package lacks $want" >&2
    exit 1
  fi
done

# The kit: an npm dev dependency, then every fixture built from node_modules.
mkdir -p "$consumer/kit"
(cd "$consumer/kit" && npm init -y >/dev/null &&
  npm install --save-dev --no-audit --no-fund "$dist/nimblesite-lspkit-consumer-kit-$version.tgz")
kit="$consumer/kit/node_modules/@nimblesite/lspkit-consumer-kit"
for want in LICENSE dotnet/Directory.Build.props dotnet/fixtures/HotLeakApp/Program.cs \
  dotnet/fixtures/HotLeakAppFs/Program.fs docs/specs/LSP-PROFILER-SPEC.md \
  docs/specs/LSP-PULL-SPEC.md test-support/state.rs scripts/typediagram/run-cli.mjs; do
  if [ ! -f "$kit/$want" ]; then
    echo "consumer kit lacks $want" >&2
    exit 1
  fi
done
if [ -n "$(find "$kit" -type d \( -name bin -o -name obj \))" ]; then
  echo "consumer kit ships build output" >&2
  exit 1
fi
for fixture in HotLeakApp HotLeakAppFs; do
  dotnet build "$kit/dotnet/fixtures/$fixture" --configuration Release --nologo
done
echo "consumer packages: engine restore, kit install and standalone fixture builds OK"
