# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/cbor-serde/meson.build', 'build-graph', ''],
  ['packages/cbor-serde/Cargo.toml', 'vendor-set,fmt,clippy,test-build,tests,protected-packages,testkit-guard,linter', ''],
  ['packages/cbor-serde/README.md', 'documents,linter', 'fixed-point-write'],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
subdir('src')
subdir('tests')
