#!/bin/bash
# Never shows a window: Unseen, asked for by the variable.
set -e
cd "$(dirname "$0")"
out=$1
swiftc -swift-version 5 -O -o "$out/mac" *.swift ../../macos/Sources/Pdfapp/Unseen.swift ../core/target/debug/libtyping_trial.a
PDFAPP_MEASURE_TRIAL=1 "$out/mac" ../../crates/pdfapp-page/fonts/LiberationSans-Regular.ttf "$out" >"$out/mac.txt" 2>"$out/mac.err"
