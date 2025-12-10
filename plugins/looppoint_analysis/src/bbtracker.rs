/***************************************************************************************************
* File Name:        bbtracker.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-07-23
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use core::panic;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

struct BbNode {
    count: u32,
    bb_id: u32,
}

pub struct BbTracker {
    bb_hash: HashMap<u64, BbNode>,
    bb_id: u32,
    #[allow(dead_code)]
    pub file_path: PathBuf,
    gzfile: Option<GzEncoder<BufWriter<File>>>,
    total_inst: i64,
    count_insts_in_bb: bool,
}

impl BbTracker {
    pub fn new(dir_name: &str, out_name: &str, count_insts_in_bb: bool) -> Self {
        let mut path = PathBuf::from(dir_name);
        path.push(out_name);
        let file = File::create(&path).unwrap();
        let gzfile = GzEncoder::new(BufWriter::new(file), Compression::default());

        BbTracker {
            bb_hash: HashMap::new(),
            bb_id: 0,
            file_path: path,
            gzfile: Some(gzfile),
            total_inst: 0,
            count_insts_in_bb,
        }
    }

    fn create_bb_node(&mut self, num_inst: u32) -> BbNode {
        let node = BbNode {
            bb_id: self.bb_id,
            count: num_inst,
        };
        self.bb_id += 1;
        node
    }

    fn find_or_create_bb_node(&mut self, pc: u64, num_inst: u32) -> u32 {
        let entry = self.bb_hash.entry(pc);
        if let std::collections::hash_map::Entry::Occupied(mut node) = entry {
            node.get_mut().count += num_inst;
            return node.get().bb_id;
        } else {
            let node = self.create_bb_node(num_inst);
            let id = node.bb_id;
            self.bb_hash.insert(pc, node);
            return id;
        }
    }

    fn print_bb_hash(&mut self) {
        let mut bb_array = vec![0; self.bb_id as usize];

        for node in self.bb_hash.values_mut() {
            bb_array[node.bb_id as usize] = node.count;
            node.count = 0; // Clear stats
        }

        write!(self.gzfile.as_mut().unwrap(), "T").unwrap();
        for (i, &count) in bb_array.iter().enumerate() {
            if count > 0 {
                write!(self.gzfile.as_mut().unwrap(), ":{}:{}   ", i + 1, count).unwrap();
            }
        }
        writeln!(self.gzfile.as_mut().unwrap()).unwrap();
        self.gzfile.as_mut().unwrap().flush().unwrap();
    }

    pub fn bb_tracker(&mut self, pc: u64, num_inst: u32, end: bool) -> Option<u32> {
        if self.gzfile.is_none() {
            panic!("Gzfile is already closed!");
        }
        let mut num_inst = num_inst;
        if !self.count_insts_in_bb {
            num_inst = 1; // Count only the first instruction in the basic block
        }
        let mut bb_id = None;
        if num_inst > 0 && pc != 0 {
            bb_id = Some(self.find_or_create_bb_node(pc, num_inst));
            self.total_inst += num_inst as i64;
        }

        if end {
            self.print_bb_hash();
        }

        bb_id
    }

    pub fn close(&mut self) {
        self.print_bb_hash();
        let gzfile = self.gzfile.take().unwrap();
        gzfile.finish().unwrap();
    }
}
