#!/bin/sh
# [REL-CONSUMER-ASSETS] Pack the consumer kit as the npm package
# @nimblesite/lspkit-consumer-kit (#70): the profiler fixtures (dotnet/fixtures,
# as source) with the dotnet/Directory.Build.props they build with, the specs
# consumers cite (LSP-PROFILER-SPEC.md, LSP-PULL-SPEC.md), test-support/ and
# scripts/typediagram/run-cli.mjs, under the MIT license.
#
# Usage: scripts/pack-consumer-kit.sh <version> <dist-dir>
set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <version> <dist-dir>" >&2
  exit 2
fi
version=$1
dist=$2
root=$(cd "$(dirname "$0")/.." && pwd)
kit=$(mktemp -d)
trap 'rm -rf "$kit"' EXIT
mkdir -p "$dist"

cp "$root/packages/lspkit-consumer-kit/package.json" "$root/packages/lspkit-consumer-kit/README.md" "$kit/"
mkdir -p "$kit/dotnet" "$kit/docs/specs" "$kit/scripts/typediagram"
# Fixtures ship as source; their build output never does.
tar -cf - -C "$root/dotnet" --exclude=bin --exclude=obj fixtures | tar -xf - -C "$kit/dotnet"
cp "$root/dotnet/Directory.Build.props" "$kit/dotnet/"
cp "$root/docs/specs/LSP-PROFILER-SPEC.md" "$root/docs/specs/LSP-PULL-SPEC.md" "$kit/docs/specs/"
cp -R "$root/test-support" "$kit/test-support"
cp "$root/scripts/typediagram/run-cli.mjs" "$kit/scripts/typediagram/"
cp "$root/LICENSE-MIT" "$kit/LICENSE"
(cd "$kit" && npm pkg set "version=$version")
npm pack "$kit" --pack-destination "$dist"
