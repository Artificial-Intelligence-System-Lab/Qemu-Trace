## This is a trace exporter, will generate the protobuf format trace file to run in Jade.

args:
1. -o, --output output directory
2. -c, --cache  specify the cache block size, default value: 64

Jade Example:
```shell
workspace/x64-3level_msi_mosi_cmp_directory_3level_inclusive/bin/jade.
exec -w architectures/net/mesh_4x4.txt --mtsyn applications/x64/spec/bzip2/1.txt --trace-file /home/blam
e/workspace/qemu_rust_plugin/trace/output/jade.proto.gz
```

