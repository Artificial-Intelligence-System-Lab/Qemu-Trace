/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use core::panic;
use hrd::HRD;
use std::{fs, path::PathBuf};
use trace_plugin::*;
mod hrd;
mod olken;
use clap::{value_parser, Arg, Command};
use my_logger::log;

struct HrdWrapper {
    hrd: HRD,
    finish: bool,
    fastforward: u64,
    record: u64,
    global_count: u64,
    record_count: u64,
    output: PathBuf,
}

impl HrdWrapper {
    pub fn new(block_size: Vec<u32>, fastforward: u64, record: u64, output: PathBuf) -> Self {
        HrdWrapper {
            hrd: HRD::new(block_size),
            finish: false,
            fastforward,
            record,
            global_count: 0,
            record_count: 0,
            output,
        }
    }
}

impl TracePlugin for HrdWrapper {
    fn instruction(&mut self, inst: InstructionEvent) {
        if self.global_count > self.fastforward {
            if (self.record == 0) || (self.record > 0 && self.record_count <= self.record) {
                self.hrd.new_block(inst);
                self.record_count += 1;
            } else {
                self.finish = true;
            }
        }
        self.global_count += 1;
    }

    fn memory(&mut self, mem: MemoryEvent) {
        if self.global_count > self.fastforward {
            if (self.record == 0) || (self.record > 0 && self.record_count <= self.record) {
                self.hrd.access(mem);
            } else {
                self.finish = true;
            }
        }
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        self.finish = true;
        if !self.output.exists() {
            fs::create_dir_all(&self.output).unwrap();
        }
        self.hrd.submit_and_write_to_file(
            self.record_count as usize,
            self.output.join("hrd_output.txt"),
        );
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("libbasic_block_hrd_analysis.so")
        .version("0.1")
        .arg(
            Arg::new("layers")
                .short('l')
                .long("layers")
                .help("A list of numbers separated by , to represent each layer size")
                .num_args(1..)
                .value_terminator(" ")
                .value_parser(value_parser!(u32))
                .required(true),
        )
        .arg(
            Arg::new("forward")
                .short('f')
                .long("forward")
                .value_parser(value_parser!(u64))
                .default_value("0"),
        )
        .arg(
            Arg::new("record")
                .short('r')
                .long("record")
                .value_parser(value_parser!(u64))
                .default_value("0"),
        )
        .arg(
            Arg::new("output")
                .short('o')
                .long("output")
                .help("output directory")
                .value_parser(value_parser!(PathBuf))
                .default_value("./output"),
        )
        .get_matches_from(args);
    let mut layers: Vec<u32> = cmd
        .get_many("layers")
        .unwrap_or_else(|| panic!("wrong layer parameters for basic block hrd analysis plugin"))
        .copied()
        .collect();
    assert!(layers.len() > 1, "the number of layers should beyond 1");

    let fastforward = cmd.get_one::<u64>("forward").unwrap();
    let record = cmd.get_one::<u64>("record").unwrap();
    let output_dir = cmd.get_one::<PathBuf>("output").unwrap();

    layers.sort_unstable();

    log!("layers: {:?}", layers);
    let hrd = Box::new(HrdWrapper::new(
        layers,
        *fastforward,
        *record,
        output_dir.clone(),
    ));
    Some(hrd)
}
