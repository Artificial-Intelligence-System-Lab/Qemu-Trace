/***************************************************************************************************
* File Name:        build.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use protobuf_codegen::Codegen;

fn main() {
    Codegen::new()
        .protoc()
        .cargo_out_dir("generated_with_native")
        .inputs([
            "src/protos/inst.proto",
            "src/protos/memory.proto",
            "src/protos/gem5_inst.proto",
            "src/protos/gem5_packet.proto",
            "src/protos/gem5_inst_dep_record.proto",
        ])
        .include("src/protos")
        .run_from_script();
}
