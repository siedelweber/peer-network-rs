# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/envelope/src/meson.build', 'build-graph', ''],
  ['packages/envelope/src/accept.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/envelope.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/error.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/internal/descriptor.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/internal/mod.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/internal/read/tests.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/internal/read.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/label.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/lib.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/observe.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/registry.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/theory/companion.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/theory/eval.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/theory/fragment.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/theory/inclusion.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/theory/mod.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/theory/restraint.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/envelope/src/version.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
