/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use clap::{value_parser, Arg, Command};
use olken::LRUSplay;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Write;
use std::{collections::BTreeMap, path::PathBuf};
use trace_plugin::*;
mod olken;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use serde_json;
use serde_with::serde_as;

struct RdAnalysis {
    rd_tree: LRUSplay<u64>,
    finish: bool,
    current_rds: BTreeMap<u64, u32>,
    current_mem: BTreeSet<u64>,
    current_inst: u32,
    infinity_bound: usize,
    current_bb: Option<BasicBlockRdDist>,
    gz_file: Option<GzEncoder<File>>,
}

#[serde_as]
#[derive(Serialize, Deserialize, Debug, Clone)]
struct BasicBlockRdDist {
    block_id: u64,
    inst_count: u32,
    mem_range: BTreeSet<u64>,
    /* rd = inf, value = 0 */
    /* rd = 0, value = 1 */
    #[serde_as(as = "Vec<(_, _)>")]
    dist: BTreeMap<u64, u32>,
}

impl BasicBlockRdDist {
    pub fn new(block_id: u64) -> Self {
        BasicBlockRdDist {
            block_id,
            inst_count: 0,
            mem_range: BTreeSet::new(),
            dist: BTreeMap::new(),
        }
    }
}

impl RdAnalysis {
    pub fn new(filename: PathBuf, infinity_bound: usize) -> Self {
        let file = File::create(filename).unwrap();
        let gz_file = GzEncoder::new(file, Compression::default());

        RdAnalysis {
            rd_tree: LRUSplay::new(),
            finish: false,
            current_rds: BTreeMap::new(),
            current_mem: BTreeSet::new(),
            current_inst: 0,
            infinity_bound,
            current_bb: None,
            gz_file: Some(gz_file),
        }
    }
}

impl TracePlugin for RdAnalysis {
    fn instruction(&mut self, inst: InstructionEvent) {
        if self.finish {
            return;
        }

        if inst.block == inst.vaddr {
            let mut bb = std::mem::replace(
                &mut self.current_bb,
                Some(BasicBlockRdDist::new(inst.block)),
            );
            if let Some(bb) = bb.as_mut() {
                bb.inst_count = self.current_inst;
                bb.dist = self.current_rds.clone();
                bb.mem_range = self.current_mem.clone();
                let data: Vec<u8> = serde_json::to_vec(&bb).unwrap();
                if let Some(gz_file_ref) = self.gz_file.as_mut() {
                    gz_file_ref.write_all(&data).unwrap();
                    gz_file_ref.write_all(b";").unwrap();
                }
            }
            /* re-init the information recording */
            self.current_rds.clear();
            self.current_inst = 0;
            self.current_mem.clear();
        }

        self.current_inst += 1;
    }

    fn memory(&mut self, mem: MemoryEvent) {
        while self.infinity_bound != 0 && self.rd_tree.len() > self.infinity_bound {
            self.rd_tree.drop_the_oldest();
        }
        let rd = match self.rd_tree.access(mem.vaddr) {
            Some(dist) => dist + 1,
            None => 0,
        };
        self.current_rds
            .entry(rd as u64)
            .and_modify(|c| *c += 1)
            .or_insert(1);
        // align the address to 4KB
        self.current_mem.insert((mem.vaddr >> 12) << 12);
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        if !self.finish {
            self.finish = true;
            let gz_file = std::mem::replace(&mut self.gz_file, None);
            let _ = gz_file.expect("GZ file closed").finish();
        }
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("librd_analysis.so")
        .arg(
            Arg::new("output")
                .short('o')
                .long("output")
                .default_value("rd_analysis_output.gz")
                .help("the output file path")
                .value_parser(value_parser!(PathBuf)),
        )
        .arg(
            Arg::new("infinity")
                .short('i')
                .long("infinity")
                .default_value("0")
                .help("The bound to define the infinity reuse distance")
                .value_parser(value_parser!(u64)),
        )
        .get_matches_from(args);

    let path = cmd.get_one::<PathBuf>("output").unwrap();
    let infinity_bound = cmd.get_one::<u64>("infinity").unwrap();

    Some(Box::new(RdAnalysis::new(
        path.clone(),
        *infinity_bound as usize,
    )))
}
