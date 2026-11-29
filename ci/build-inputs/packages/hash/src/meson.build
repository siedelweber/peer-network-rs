# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/hash/src/meson.build', 'build-graph', ''],
  ['packages/hash/src/lib.rs', 'fmt,clippy,test-build,tests,linter', ''],
  ['packages/hash/src/backend.rs', 'fmt,clippy,test-build,tests,linter', ''],
  ['packages/hash/src/std_adapter.rs', 'fmt,clippy,test-build,tests,linter', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
