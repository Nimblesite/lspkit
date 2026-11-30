#!/bin/sh
# [REL-CONSUMER-ASSETS] Pack the .NET profiler engine as the NuGet package
# Nimblesite.LspProfiler.DotNet.Engine.<version>.nupkg (#69): one
# framework-dependent build (net8.0, RollForward=LatestMajor) per runtime id
# under tools/<rid>/, the MIT license, and the licenses and notices of every
# library the builds ship, gated by scripts/licenses.py.
#
# Usage: scripts/pack-dotnet-engine.sh <version> <dist-dir> [rid ...]
set -eu

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <version> <dist-dir> [rid ...]" >&2
  exit 2
fi
version=$1
dist=$2
shift 2
if [ "$#" -eq 0 ]; then
  set -- linux-x64 linux-arm64 osx-x64 osx-arm64 win-x64 win-arm64
fi

root=$(cd "$(dirname "$0")/.." && pwd)
project="$root/dotnet/LspProfiler.DotNet.Engine"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$dist"
dist=$(cd "$dist" && pwd)

for rid in "$@"; do
  out="$work/tools/$rid"
  dotnet publish "$project" --configuration Release --runtime "$rid" \
    --self-contained false --output "$out" --nologo
  case "$rid" in
    win-*) executable=lsp-profiler-dotnet-engine.exe ;;
    *) executable=lsp-profiler-dotnet-engine ;;
  esac
  if [ ! -f "$out/$executable" ]; then
    echo "pack-dotnet-engine: $rid publish has no $executable" >&2
    exit 1
  fi
done

python3 "$root/scripts/licenses.py" notices "$work/tools" "$work/THIRD-PARTY-NOTICES.md"
cp -R "$project/package/." "$work/"
cp "$root/LICENSE-MIT" "$work/LICENSE"
dotnet pack "$project" --no-build --nologo --output "$dist" \
  -p:NuspecFile="$work/Nimblesite.LspProfiler.DotNet.Engine.nuspec" \
  -p:NuspecBasePath="$work" -p:NuspecProperties="version=$version"
ls -l "$dist"
