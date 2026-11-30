# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/cbor-serde/src/meson.build', 'build-graph', ''],
  ['packages/cbor-serde/src/lib.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/error.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/observe.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/test_support.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/encode.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/decode.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/value.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/grammar.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/scalar.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/profile.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/reference.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/count.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/option_event.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/frame.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/key.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/ser.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cbor-serde/src/de.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
subdir('decode')
subdir('encode')
subdir('value')
