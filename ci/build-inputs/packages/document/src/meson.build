# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/document/src/meson.build', 'build-graph', ''],
  ['packages/document/src/evaluation/borrowed.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/evaluation/control.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/evaluation/error.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/evaluation/mod.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/evaluation/prepared.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/evaluation/regexp.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/evaluation/regexp_oracle.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/internal/bridge.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/internal/bridge/tests.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/internal/budget.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/internal/limits.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/internal/mod.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/document/src/lib.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
