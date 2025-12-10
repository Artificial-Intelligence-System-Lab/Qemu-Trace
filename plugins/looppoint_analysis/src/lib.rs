/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-12-10
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

mod bbtracker;
use bbtracker::BbTracker;
use clap::{value_parser, Arg, Command};
use core::panic;
use my_logger::log;
use serde_pickle;
use std::{collections::HashMap, path::Path};
use trace_plugin::*;
use iced_x86::*;

struct BasicBlockVector {
    finish: bool,
    last_bb: u64,
    last_block_count: u32,
    instructions: usize,
    basic_blocks: usize,
    interval_size: u64,
    interval_count: u64,
    limit: usize,
    tracker: BbTracker,
    loop_count: HashMap<u64, u32>,
    last_branch: u64
}

fn is_control_flow_instruction(inst_data: &[u8], inst_ip: u64) -> bool {
    if inst_data.is_empty() {
        return false;
    }

    // Create decoder (assuming x86_64)
    let mut decoder = Decoder::with_ip(64, inst_data, inst_ip, DecoderOptions::NONE);
    
    // Decode instruction
    let instruction = decoder.decode();
    
    // Check if decoding was successful
    if instruction.is_invalid() {
        return false;
    }
    
    // Get flow control information
    let flow_control = instruction.flow_control();
    
    // Determine if it's a control flow instruction and direct control flow
    match flow_control {
        FlowControl::UnconditionalBranch | 
        FlowControl::ConditionalBranch |     // Add conditional branch
        FlowControl::IndirectBranch => true,
        _ => false,
    }
}


impl TracePlugin for BasicBlockVector {
    fn instruction(&mut self, inst: InstructionEvent) {
        if self.limit > 0 && self.instructions >= self.limit {
            self.finish();
            return;
        }

        // identify the beginning of a basic block
        if inst.block == inst.vaddr {
            if self.last_block_count == 0 {
                self.last_bb = inst.block;
            } else {
                let mut end_flag: bool = false;
                if self.last_branch != 0 && inst.vaddr < self.last_branch {
                    // update global loop states
                    // use the entry of the loop body
                    *self.loop_count.entry(inst.vaddr).or_insert(0) += 1;
                    // align the end to the loop header
                    end_flag = self.interval_count >= self.interval_size;
                    if end_flag {
                        self.interval_count = 0;
                    }
                }

                self.tracker
                    .bb_tracker(self.last_bb, self.last_block_count, end_flag);
                self.last_block_count = 0;
                self.last_bb = inst.block;
            }
            self.basic_blocks += 1;
        }
        self.last_block_count += 1;
        self.instructions += 1;
        self.interval_count += 1;
        if is_control_flow_instruction(&inst.data, inst.vaddr) {
            self.last_branch = inst.vaddr;
        } else {
            self.last_branch = 0;
        }
    }

    fn memory(&mut self, _mem: MemoryEvent) {}

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        if self.finish {
            return;
        }
        println!("BasicBlockVector finish");
        println!("Total instructions: {}", self.instructions);
        println!("Total basic blocks: {}", self.basic_blocks);

        self.tracker.close();
        self.finish = true;
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("libsimpoint_analysis.so")
        .arg(
            Arg::new("output")
                .short('o')
                .long("output")
                .default_value("./output/file")
                .help("output directory path")
                .value_parser(value_parser!(String)),
        )
        .arg(
            Arg::new("interval")
                .short('i')
                .long("interval")
                .default_value("10000000")
                .help("The interval for the statistic of basic block vector")
                .value_parser(value_parser!(u64)),
        )
        .arg(
            Arg::new("limit")
                .short('l')
                .long("limit")
                .default_value("0")
                .help("The limitation of instructions we should process")
                .value_parser(value_parser!(usize)),
        )
        .arg(
            Arg::new("weight_insts")
                .short('w')
                .long("weight_insts")
                .default_value("true")
                .help("Whether to count the number of instructions in each basic block")
                .value_parser(value_parser!(bool)),
        )
        .get_matches_from(args);
    let path = Path::new(cmd.get_one::<String>("output").unwrap());

    let directory = path.parent().unwrap();
    if !directory.exists() {
        panic!(
            "The directory {} doesn't exist.",
            directory.to_str().unwrap()
        );
    }
    let filename = path.file_name().unwrap().to_str().unwrap();
    let interval_size = cmd.get_one::<u64>("interval").unwrap();
    let limit = *cmd.get_one::<usize>("limit").unwrap();
    let weight_insts = *cmd.get_one::<bool>("weight_insts").unwrap();
    let tracker = BbTracker::new(directory.to_str().unwrap(), filename, weight_insts);
    log!("BBTracker inited.");
    println!("weight_insts: {}", weight_insts);

    Some(Box::new(BasicBlockVector {
        finish: false,
        last_bb: 0,
        last_block_count: 0,
        interval_size: *interval_size,
        interval_count: 0,
        instructions: 0,
        basic_blocks: 0,
        limit,
        tracker,
        loop_count: HashMap::new(),
        last_branch: 0,
    }))
}
