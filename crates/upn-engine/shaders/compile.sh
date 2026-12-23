#!/usr/bin/env bash
# Compiles the shaders to crates/upn-engine/shaders/spv. The result is committed,
# so that building the engine needs no shader compiler. Requires glslang-tools
# and spirv-tools. A test checks that spv/SOURCES matches the sources.
set -euo pipefail
cd "$(dirname "$0")"
rm -rf spv
mkdir spv

build() { # name source defines...
  local name=$1 source=$2
  shift 2
  glslangValidator -V --target-env vulkan1.1 "$@" -o "spv/$name.raw" "$source" >/dev/null
  spirv-opt --target-env=vulkan1.1 -O --loop-unroll -O "spv/$name.raw" -o "spv/$name.spv"
  spirv-val --target-env vulkan1.1 "spv/$name.spv"
  rm "spv/$name.raw"
}

for fp in 16 32; do
  half=$((fp == 16 ? 1 : 0))
  for shader in pointwise resample load_rgba store_rgba peak; do
    build "$shader.fp$fp" "$shader.comp" "-DFP16=$half"
  done
  for block in 2x2 4x1 4x2 4x4; do
    build "conv_${block}.fp$fp" conv3x3.comp "-DFP16=$half" -DWPACKED=0 \
      "-DBW=${block%x*}" "-DBH=${block#*x}"
  done
done
for block in 2x2 4x1 4x2 4x4; do
  build "conv_${block}_packed.fp16" conv3x3.comp -DFP16=1 -DWPACKED=1 \
    "-DBW=${block%x*}" "-DBH=${block#*x}"
done
sha256sum ./*.comp ./*.glsl >spv/SOURCES
