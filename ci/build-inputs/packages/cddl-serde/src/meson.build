# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/packages/cddl-serde/src/meson.build', 'build-graph', ''],
  ['packages/cddl-serde/src/lib.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cddl-serde/src/ast.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cddl-serde/src/lex.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cddl-serde/src/parse.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cddl-serde/src/print.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
  ['packages/cddl-serde/src/resolve.rs', 'fmt,clippy,test-build,tests,linter,observation-syntax', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
