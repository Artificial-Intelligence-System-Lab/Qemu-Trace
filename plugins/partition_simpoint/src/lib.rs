/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-19
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use clap::{value_parser, Arg, Command};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use trace_plugin::*;
mod bbtracker;
use bbtracker::{BbTracker, SignatureMeta, RepresentMethod};
mod olken;
use olken::LRUSplay;

struct SimPoint {
    partitions: Vec<usize>,
    bbtracker: BbTracker,
    inst_count: u32,
    bb_rd: HashMap<u32, u32>,
    global_rd: LRUSplay<u64>,
    global_ri: BTreeMap<u64, u32>,
    last_bb: u64,
    bb_count: usize,
    infinity: u32,
    finish: bool,
    signature: SignatureMeta,
    #[allow(unused)]
    represent: RepresentMethod,
}

impl SimPoint {
    pub fn new(input: &Path, output: &Path, infinity: u32, signature: SignatureMeta, represent: RepresentMethod) -> Self {
        if !input.is_file() {
            println!("Input file does not exist");
            std::process::exit(1);
        }

        let output_dir = output.parent().unwrap();
        if !output_dir.exists() {
            std::fs::create_dir_all(output_dir).unwrap();
        }
        let output_file = output.file_name().unwrap().to_str().unwrap();
        if output_file.is_empty() {
            println!("Output file name is empty");
            std::process::exit(1);
        }

        let partitions = Self::parse_partitions(input).unwrap_or_else(|| {
            println!("Failed to parse partitions file");
            std::process::exit(1);
        });

        let bbtracker = BbTracker::new(output_dir.to_str().unwrap(), output_file, signature, represent);

        Self {
            partitions,
            bbtracker,
            last_bb: 0,
            inst_count: 0,
            bb_rd: HashMap::new(),
            global_rd: LRUSplay::new(),
            global_ri: BTreeMap::new(),
            bb_count: 0,
            infinity,
            finish: false,
            signature,
            represent,
        }
    }

    fn parse_partitions(input: &Path) -> Option<Vec<usize>> {
        let mut partitions = Vec::new();

        if let Ok(file) = File::open(input) {
            let lines = io::BufReader::new(file).lines().map_while(Result::ok);

            for line in lines {
                let parts: Vec<&str> = line.trim().split(',').collect();
                if let Some(partition) = parts.first() {
                    let partition_list: Vec<usize> = partition
                        .split(';')
                        .filter_map(|s| s.trim().parse::<usize>().ok())
                        .collect();
                    partitions.extend(partition_list);
                }
            }

            if partitions.is_empty() {
                return None;
            }
            Some(partitions)
        } else {
            None
        }
    }
}

impl TracePlugin for SimPoint {
    fn instruction(&mut self, inst: InstructionEvent) {
        if self.finish {
            return;
        }

        if inst.block == inst.vaddr {
            /* enter a new basic block */
            if self.inst_count > 0 {
                let rd = if self.signature.needs_data_rd() {
                    Some(self.bb_rd.clone())
                } else {
                    None
                };
                self.bb_rd.clear();

                let ri = if self.signature.needs_bb_ri() {
                    let value = self.global_ri
                        .get(&self.last_bb)
                        .map_or(self.infinity, |last_count| self.bb_count as u32 - last_count);
                    self.global_ri.insert(self.last_bb, self.bb_count as u32);
                    Some(value)
                } else {
                    None
                };

                self.bb_count += 1;
                if let Some(&boundary) = self.partitions.first() {
                    if self.bb_count == boundary {
                        self.bbtracker.bb_tracker(self.last_bb, self.inst_count, rd, ri, true);
                        self.partitions.remove(0);
                    } else {
                        self.bbtracker.bb_tracker(self.last_bb, self.inst_count, rd, ri, false);
                    }
                } else {
                    println!("All partitions are done");
                    self.finish();
                }
            }

            /* re-init the information recording */
            self.inst_count = 0;
            self.last_bb = inst.block;
        }

        self.inst_count += 1;
    }

    fn memory(&mut self, mem: MemoryEvent) {
        if self.finish || !self.signature.needs_data_rd() {
            return;
        }
        while self.infinity != 0 && self.global_rd.len() > self.infinity as usize {
            self.global_rd.drop_the_oldest();
        }
        let rd = match self.global_rd.access(mem.vaddr) {
            Some(dist) => dist as u32 + 1,
            None => self.infinity as u32,
        };
        self.bb_rd
            .entry(rd as u32)
            .and_modify(|c| *c += 1)
            .or_insert(1);
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        if !self.finish {
            if !self.partitions.is_empty() {
                println!("Not all partitions are done, and the last partition is not finished");
            }
            self.bbtracker.close();
            self.finish = true;
        }
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("libpartition_simpoint.so")
        .arg(
            Arg::new("input")
                .required(true)
                .short('i')
                .long("input")
                .help("Input partition file")
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("output")
                .required(true)
                .short('o')
                .long("output")
                .help("Output directory")
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("infinity")
                .short('i')
                .long("infinity")
                .default_value("2000000")
                .help("The bound of the rd infinity")
                .value_parser(value_parser!(u32)),
        ).arg(
            Arg::new("signature_meta")
                .short('s')
                .long("signature-meta")
                .help("Select involved signature meta: 0=BbvOnly, 1=BbvRd, 2=BbvRi, 3=BbvRdRi")
                .default_value("3")
                .value_parser(value_parser!(u32)),
        ).arg(
            Arg::new("represent_method")
                .short('r')
                .long("represent-method")
                .help("Select representation method from histogram: 0=Median, 1=LargestValue, 2=Mean, 3=LargestFreq")
                .default_value("3")
                .value_parser(value_parser!(u32)),
        )
        .get_matches_from(args);
    let input = cmd.get_one::<PathBuf>("input").unwrap();
    let output = cmd.get_one::<PathBuf>("output").unwrap();
    let infinity = cmd.get_one::<u32>("infinity").unwrap();
    let signatue_meta = cmd.get_one::<u32>("signature_meta").unwrap();
    let represent_method = cmd.get_one::<u32>("represent_method").unwrap();

    let signature_meta_type = match signatue_meta {
        0 => SignatureMeta::BbvOnly,
        1 => SignatureMeta::BbvRd,
        2 => SignatureMeta::BbvRi,
        3 => SignatureMeta::BbvRdRi,
        _ => panic!("Invalid signature meta"),
    };

    let represent_method_type = match represent_method {
        0 => RepresentMethod::Median,
        1 => RepresentMethod::LargestValue,
        2 => RepresentMethod::Mean,
        3 => RepresentMethod::LargestFreq,
        _ => panic!("Invalid represent method"),
    };

    Some(Box::new(SimPoint::new(input, output, *infinity, signature_meta_type, represent_method_type)))
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    #[test]
    fn test_parse_partitions() {
        let current_dir = env::current_dir().expect("Failed to get current directory");
        println!("{:?}", current_dir);
        let partitions =
            SimPoint::parse_partitions(current_dir.join("test/partition.txt").as_path()).unwrap();
        let differences: Vec<usize> = partitions.windows(2).map(|w| w[1] - w[0]).collect();
        let mean_difference = differences.iter().sum::<usize>() / differences.len();
        println!("{:?}", mean_difference);
        assert!(partitions.len() == 211);
        assert!(mean_difference == 133138);
    }
}
