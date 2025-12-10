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
use protos::generated_with_native::jade::{jade_packet::RecordType, JadePacket};
use protos::GZFile;
use std::sync::Mutex;
use trace_plugin::*;

struct JadeTraceExport {
    gz_file: Mutex<GZFile>,
    cache_block_size: u64,
    finish: bool,
}

impl JadeTraceExport {
    pub fn new(output_dir: PathBuf, cache_block_size: u64) -> Self {
        let filename = output_dir.join("jade.proto.gz");
        let gz_file = GZFile::new(filename);
        JadeTraceExport {
            gz_file: Mutex::new(gz_file),
            cache_block_size,
            finish: false,
        }
    }
}

impl TracePlugin for JadeTraceExport {
    fn instruction(&mut self, inst: InstructionEvent) {
        let paddr = inst.vaddr;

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
            let mut inst_packet = JadePacket::new();

            inst_packet.set_type(RecordType::INST);
            inst_packet.set_v_addr(addr);
            inst_packet.set_size(len as u32);
            inst_packet.set_tid(inst.tid);
            inst_packet.set_pc(inst.vaddr);
            self.gz_file
                .lock()
                .unwrap()
                .write_to_stream(inst_packet)
                .unwrap();
        }
    }

    fn memory(&mut self, mem: MemoryEvent) {
        let paddr = mem.vaddr;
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
            let mut mem_packet = JadePacket::new();
            let record_type = if mem.is_store {
                RecordType::STORE
            } else {
                RecordType::LOAD
            };
            mem_packet.set_type(record_type);
            mem_packet.set_v_addr(addr);
            mem_packet.set_size(len as u32);
            mem_packet.set_tid(mem.tid);
            mem_packet.set_pc(mem.pc);
            self.gz_file
                .lock()
                .unwrap()
                .write_to_stream(mem_packet)
                .unwrap();
        }
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        if !self.finish {
            self.finish = true;
            self.gz_file.lock().unwrap().close();
        }
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("libjade_trace_export.so")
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

    Some(Box::new(JadeTraceExport::new(
        path.clone(),
        *cache_block_size,
    )))
}
