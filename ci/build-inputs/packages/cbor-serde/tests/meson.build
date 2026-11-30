# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/cbor-serde/tests/meson.build', 'build-graph', ''],
  ['packages/cbor-serde/tests/validation.rs', 'fmt,clippy,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/tests/shapes.rs', 'fmt,clippy,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/tests/profiles.rs', 'fmt,clippy,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/tests/ref_word.rs', 'fmt,clippy,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/tests/completion.rs', 'fmt,clippy,tests,linter,observation-syntax', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
