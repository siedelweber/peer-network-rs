# Explicit source-root paths, consuming gate steps and generated-file producer.
local_inputs = [
  ['ci/build-inputs/docs/templates/packages/cbor-serde/meson.build', 'build-graph', ''],
  ['docs/templates/packages/cbor-serde/README.md.j2', 'documents,datasets,linter', ''],
]
foreach row : local_inputs
  graph_files += files(meson.project_source_root() / row[0])
  graph_arguments += ['--input', row[0] + '\t' + row[1] + '\t' + row[2]]
endforeach
