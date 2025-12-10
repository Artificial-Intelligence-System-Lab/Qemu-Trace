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
use std::path::Path;
use trace_plugin::*;
use std::fs::File;
use std::collections::HashMap;
use serde_pickle::{DeOptions, from_reader};
use std::io::BufReader;

struct BasicBlockVector {
    finish: bool,
    last_bb: u64,
    last_block_count: u32,
    instructions: usize,
    dict: Option<HashMap<u64, u32>>,
    interval_size: u64,
    interval_count: u64,
    limit: usize,
    tracker: BbTracker,
}

impl TracePlugin for BasicBlockVector {
    fn instruction(&mut self, inst: InstructionEvent) {
        if self.limit > 0 && self.instructions > self.limit {
            self.finish();
            return;
        }
        // identify the beginning of a basic block
        if inst.block == inst.vaddr {
            if self.last_block_count == 0 {
                self.last_bb = inst.block;
            } else {
                let end_flag = self.interval_count >= self.interval_size;
                if end_flag {
                    self.interval_count = 0;
                }
                let assigned_addr: u64 = if let Some(dict) = &self.dict {
                    dict.get(&self.last_bb).copied().map(Into::into).unwrap_or_else(|| {
                        eprintln!("{} not in dict", self.last_bb);
                        self.last_bb
                    })
                } else {
                    self.last_bb
                };
                self.tracker
                    .bb_tracker(assigned_addr, self.last_block_count, end_flag);
                self.last_block_count = 0;
                self.last_bb = inst.block;
            }
        }
        self.last_block_count += 1;
        self.instructions += 1;
        self.interval_count += 1;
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
        .arg(Arg::new("dict")
            .short('d')
            .long("dict")
            .help("The dictionary file path (optional)")
            .required(false)
            .value_parser(value_parser!(String)),
        )
        .arg(
            Arg::new("limit")
                .short('l')
                .long("limit")
                .default_value("0")
                .help("The limitation of instructions we should process")
                .value_parser(value_parser!(usize)),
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
    let tracker = BbTracker::new(directory.to_str().unwrap(), filename);
    log!("BBTracker inited.");

    let dict_path = cmd.get_one::<String>("dict");
    // Load dictionary file
    let dict = if let Some(path) = dict_path {
        // Try to open file
        match File::open(path) {
            Ok(file) => {
                let reader = BufReader::new(file);
                // Load Python dictionary from file using serde_pickle
                match from_reader(reader, DeOptions::new()) {
                    Ok(value) => {
                        // Convert serde_pickle::Value to HashMap<u64, u32>
                        if let serde_pickle::Value::Dict(pickle_dict) = value {
                            // Convert dictionary key-value pairs
                            let mut result_dict = HashMap::new();
                            for (k, v) in pickle_dict {
                                // Try to convert key to u64
                                let key = match k {
                                    serde_pickle::HashableValue::I64(i) => Some(i as u64),
                                    serde_pickle::HashableValue::String(s) => s.parse::<u64>().ok(),
                                    _ => None,
                                };
                                
                                // Try to convert value to u32
                                let value = match v {
                                    serde_pickle::Value::I64(i) => Some(i as u32),
                                    serde_pickle::Value::String(s) => s.parse::<u32>().ok(),
                                    _ => None,
                                };
                                
                                // If both key and value are successfully converted, add to result dictionary
                                if let (Some(k), Some(v)) = (key, value) {
                                    result_dict.insert(k, v);
                                }
                            }
                            log!("Successfully loaded dictionary from {}, containing {} entries", path, result_dict.len());
                            Some(result_dict)
                        } else {
                            log!("Loaded data is not in dictionary format: {:?}", value);
                            None
                        }
                    },
                    Err(e) => {
                        log!("Failed to parse dictionary file: {}", e);
                        None
                    }
                }
            },
            Err(e) => {
                log!("Cannot open dictionary file {}: {}", path, e);
                None
            }
        }
    } else {
        None
    };

    Some(Box::new(BasicBlockVector {
        finish: false,
        last_bb: 0,
        last_block_count: 0,
        interval_size: *interval_size,
        interval_count: 0,
        instructions: 0,
        limit,
        tracker,
        dict
    }))
}
