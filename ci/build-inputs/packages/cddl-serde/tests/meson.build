# Source corpus retained with the notation parser's unit tests.
local_inputs = [
  ['ci/build-inputs/packages/cddl-serde/tests/meson.build', 'build-graph', ''],
  ['packages/cddl-serde/tests/corpus/rfc8610-abnf.txt', 'linter', ''],
  ['packages/cddl-serde/tests/corpus/rfc8610-appendix-d-prelude.cddl', 'clippy,test-build,tests,linter', ''],
  ['packages/cddl-serde/tests/corpus/rfc8610-appendix-h/reputon-compact.cddl', 'clippy,tests,linter', ''],
  ['packages/cddl-serde/tests/corpus/rfc8610-appendix-h/reputon-verbose.cddl', 'clippy,tests,linter', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
