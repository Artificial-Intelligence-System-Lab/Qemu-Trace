/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use clap::{value_parser, Arg, Command};
use flate2::write::GzEncoder;
use flate2::Compression;
use my_logger::log;
use std::io::Write;
use std::{fs::File, path::Path};
use trace_plugin::TracePlugin;

struct CacheSim {
    /* settings */
    #[allow(dead_code)]
    block_size: usize,
    associativity: usize,
    #[allow(dead_code)]
    capacity: usize,
    #[allow(dead_code)]
    miss_penalty: usize,
    #[allow(dead_code)]
    dirty_wb_penalty: usize,

    set_offset: usize,
    tag_offset: usize,
    set_mask: usize,

    /* records */
    tags: Vec<u64>,
    dirty: Vec<bool>,
    valid: Vec<bool>,
    priority: Vec<u32>,

    /* statistic */
    writes: u64,
    mem_accesses: u64,
    misses: u32,
    dirty_wb: u64,
    instructions: u64,

    /* analysis */
    finish: bool,
    interval: u64,
    log_file: Option<GzEncoder<File>>,
}

impl CacheSim {
    pub fn new(
        block_size: usize,
        associativity: usize,
        capacity: usize,
        miss_penalty: usize,
        dirty_wb_penalty: usize,
        interval: u64,
        log_file: File,
    ) -> Self {
        let num_blocks = capacity / block_size;
        let block_bits = (block_size - 1).count_ones();
        let sets = capacity / (block_size * associativity);
        let set_bits = (sets - 1).count_ones();

        CacheSim {
            block_size,
            associativity,
            capacity,
            miss_penalty,
            dirty_wb_penalty,
            set_offset: block_bits as usize,
            tag_offset: (block_bits + set_bits) as usize,
            set_mask: sets - 1,
            tags: vec![0; num_blocks],
            dirty: vec![false; num_blocks],
            valid: vec![false; num_blocks],
            priority: vec![0; num_blocks],
            writes: 0,
            mem_accesses: 0,
            misses: 0,
            dirty_wb: 0,
            instructions: 0,
            finish: false,
            interval,
            log_file: Some(GzEncoder::new(log_file, Compression::default())),
        }
    }

    fn get_set(&self, address: u64) -> usize {
        (address as usize >> self.set_offset) & self.set_mask
    }

    fn get_tag(&self, address: u64) -> usize {
        address as usize >> self.tag_offset
    }

    pub fn update_stats(&mut self, rw: bool, hit: bool, dirty_wb: bool) {
        self.mem_accesses += 1;
        self.writes += if rw { 1 } else { 0 };
        self.misses += if !hit { 1 } else { 0 };
        self.dirty_wb += if dirty_wb { 1 } else { 0 };
    }

    pub fn probe(&mut self, rw: bool, address: u64) -> (bool, bool) {
        let set = self.get_set(address);
        let tag = self.get_tag(address);

        let base = set * self.associativity;
        let range = base..(base + self.associativity);
        let local_tags = &mut self.tags[range.clone()];
        let local_dirty = &mut self.dirty[range.clone()];
        let local_valid = &self.valid[range.clone()];
        let local_priority = &mut self.priority[range.clone()];

        let mut hit = false;
        let mut invalid_index: Option<usize> = None;
        let mut hit_index = 0;

        for (index, value) in local_valid.iter().enumerate() {
            if *value {
                invalid_index = Some(index);
                continue;
            }

            if tag != local_tags[index] as usize {
                continue;
            }

            hit = true;
            local_dirty[index] |= rw;
            hit_index = index;
            break;
        }

        let mut dirty_wb = false;
        if !hit {
            if let Some(invalid_index) = invalid_index {
                hit_index = invalid_index;
            } else {
                let hit_index = local_priority
                    .iter()
                    .enumerate()
                    .max_by(|&(_, a), &(_, b)| a.cmp(b))
                    .map(|(i, _)| i)
                    .unwrap();
                dirty_wb = local_dirty[hit_index];
            }

            local_tags[hit_index] = tag as u64;
            local_dirty[hit_index] = rw;
        }

        for p in local_priority.iter_mut() {
            if (*p as usize) < self.associativity {
                *p += 1;
            }
        }

        /* initial priority for new value */
        local_priority[hit_index] = 0;

        (hit, dirty_wb)
    }
}

impl TracePlugin for CacheSim {
    fn instruction(&mut self, _inst: trace_plugin::InstructionEvent) {
        self.instructions += 1;
        if self.instructions % self.interval == 0 {
            if let Some(f) = &mut self.log_file {
                f.write_all(&self.misses.to_le_bytes()).unwrap();
            }
            self.misses = 0;
        }
    }

    fn memory(&mut self, mem: trace_plugin::MemoryEvent) {
        let address = mem.vaddr;
        let rw = mem.is_store;
        let (hit, dirty_wb) = self.probe(rw, address);
        self.update_stats(rw, hit, dirty_wb);
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        if !self.finish {
            self.finish = true;
            if self.log_file.is_some() {
                self.log_file.take().unwrap().finish().unwrap();
            }
            log!("simple cache simulation finished");
        }
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("libsimple_cache_simulation.so")
        .arg(
            Arg::new("output")
                .short('o')
                .long("output")
                .default_value("./output/cache_miss.gz")
                .help("output file path")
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
        .get_matches_from(args);

    let path = Path::new(cmd.get_one::<String>("output").unwrap());
    let directory = path.parent().unwrap();
    if !directory.exists() {
        panic!(
            "The directory {} doesn't exist.",
            directory.to_str().unwrap()
        );
    }

    let file = File::create(path).unwrap();
    let interval = *cmd.get_one::<u64>("interval").unwrap();

    log!("Block size: {}\n Assoc: {}\n Size: {}\n", 64, 2, 65536);
    Some(Box::new(CacheSim::new(64, 2, 65536, 4, 4, interval, file)))
}
