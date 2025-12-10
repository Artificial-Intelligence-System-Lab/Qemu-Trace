/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

mod protos;
use std::fs;
use std::path::PathBuf;

use clap::{value_parser, Arg, Command};
use protos::generated_with_native::gem5_inst_dep_record::{
    inst_dep_record::RecordType, InstDepRecord, InstDepRecordHeader,
};
use protos::generated_with_native::gem5_packet::{Packet, PacketHeader};
use protos::GZFile;
use trace_plugin::*;

struct GemTraceExporter {
    inst_file: GZFile,
    mem_file: GZFile,
    cache_block_size: u64,
    tick: u64,
    seq_num: u64,
    finish: bool,
}

impl GemTraceExporter {
    pub fn new(output_dir: PathBuf, cache_block_size: u64) -> Self {
        let inst_path = output_dir.join("inst.proto.gz");
        let mem_path = output_dir.join("mem.proto.gz");

        let mut inst_file = GZFile::new(inst_path);
        let mut mem_file = GZFile::new(mem_path);

        let mut inst_header = PacketHeader::new();
        inst_header.set_obj_id("gem5".to_string());
        inst_header.set_ver(0);
        inst_header.set_tick_freq(1_000_000_000_000);
        inst_file.write_to_stream(inst_header).unwrap();

        let mut mem_header = InstDepRecordHeader::new();
        mem_header.set_obj_id("gem5".to_string());
        mem_header.set_ver(0);
        mem_header.set_tick_freq(1_000_000_000_000);
        mem_header.set_window_size(576);
        mem_file.write_to_stream(mem_header).unwrap();

        GemTraceExporter {
            inst_file,
            mem_file,
            cache_block_size,
            tick: 0,
            seq_num: 0,
            finish: false,
        }
    }
}

impl TracePlugin for GemTraceExporter {
    fn instruction(&mut self, inst: InstructionEvent) {
        let paddr = inst.haddr;

        let offset = paddr & (self.cache_block_size - 1);
        let mut size_of_data = inst.size as u64;
        let mut addr_len: Vec<(u64, u64)> = Vec::new();
        if size_of_data + offset > self.cache_block_size {
            let mut fake_addr = paddr;
            let writed_size = self.cache_block_size - offset;
            addr_len.push((fake_addr, writed_size));
            size_of_data -= writed_size;
            fake_addr += writed_size;
            while size_of_data > 0 {
                if size_of_data > self.cache_block_size {
                    addr_len.push((fake_addr, self.cache_block_size));
                    size_of_data -= self.cache_block_size;
                    fake_addr += self.cache_block_size;
                } else {
                    addr_len.push((fake_addr, size_of_data));
                    size_of_data = 0;
                }
            }
        } else {
            addr_len.push((paddr, inst.size as u64));
        }

        for (addr, len) in addr_len {
            let mut inst_packet = Packet::new();

            inst_packet.set_tick(self.tick);
            /* always 1 read */
            inst_packet.set_cmd(1);
            inst_packet.set_addr(addr);
            inst_packet.set_size(len as u32);
            inst_packet.set_pc(paddr);
            self.inst_file.write_to_stream(inst_packet).unwrap();
            self.tick += 3545637745;
        }
    }

    fn memory(&mut self, mem: MemoryEvent) {
        let paddr = mem.haddr;
        let offset = paddr & (self.cache_block_size - 1);
        let mut size_of_data = mem.size_bytes as u64;
        let mut addr_len: Vec<(u64, u64)> = Vec::new();
        if size_of_data + offset > self.cache_block_size {
            let mut fake_addr = paddr;
            let writed_size = self.cache_block_size - offset;
            addr_len.push((fake_addr, writed_size));
            size_of_data -= writed_size;
            fake_addr += writed_size;
            while size_of_data > 0 {
                if size_of_data > self.cache_block_size {
                    addr_len.push((fake_addr, self.cache_block_size));
                    size_of_data -= self.cache_block_size;
                    fake_addr += self.cache_block_size;
                } else {
                    addr_len.push((fake_addr, size_of_data));
                    size_of_data = 0;
                }
            }
        } else {
            addr_len.push((paddr, mem.size_bytes as u64));
        }

        for (addr, len) in addr_len {
            let mut mem_packet = InstDepRecord::new();
            let record_type = if mem.is_store {
                RecordType::STORE
            } else {
                RecordType::LOAD
            };
            mem_packet.set_seq_num(self.seq_num);
            self.seq_num += 1;
            mem_packet.set_type(record_type);
            mem_packet.set_p_addr(addr);
            mem_packet.set_size(len as u32);
            mem_packet.set_pc(mem.pc);
            mem_packet.set_comp_delay(10_000);
            self.mem_file.write_to_stream(mem_packet).unwrap();
        }
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        if !self.finish {
            self.finish = true;
            self.inst_file.close();
            self.mem_file.close();
        }
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("libgem5_trace_export.so")
        .arg(
            Arg::new("output")
                .short('o')
                .long("output")
                .default_value("./output")
                .help("the output directory")
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("cache_block_size")
                .short('c')
                .long("cache")
                .default_value("64")
                .value_parser(value_parser!(u64)),
        )
        .get_matches_from(args);

    let path = cmd.get_one::<PathBuf>("output").unwrap();
    if !path.exists() || !path.is_dir() {
        fs::create_dir_all(path).unwrap();
    }
    let cache_block_size = cmd.get_one::<u64>("cache_block_size").unwrap();
    Some(Box::new(GemTraceExporter::new(
        path.clone(),
        *cache_block_size,
    )))
}
