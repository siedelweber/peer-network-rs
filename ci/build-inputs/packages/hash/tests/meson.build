# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/hash/tests/meson.build', 'build-graph', ''],
  ['packages/hash/tests/ordinary_vectors.rs', 'fmt,clippy,tests,linter,hash-citations', ''],
  ['packages/hash/tests/protocol.rs', 'fmt,clippy,tests,linter', ''],
  ['packages/hash/tests/std_adapter.rs', 'fmt,clippy,tests,linter', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
