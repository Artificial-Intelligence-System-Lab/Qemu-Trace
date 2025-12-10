/***************************************************************************************************
* File Name:        hrd.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use crate::olken::LRUSplay;
use fxhash::FxHashMap;
use indicatif::ProgressBar;
use my_logger::log;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::prelude::*;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::thread::JoinHandle;
use trace_plugin::{InstructionEvent, MemoryEvent};

#[derive(Serialize, Deserialize)]
pub struct BasicBlockStats {
    block_id: u64,
    rd_result: Vec<FxHashMap<Option<usize>, usize>>,
    rw: Vec<usize>,
}

unsafe impl Send for BasicBlockStats {}

impl BasicBlockStats {
    pub fn new(block_id: u64, layers: usize) -> BasicBlockStats {
        let mut result = BasicBlockStats {
            block_id,
            rd_result: Vec::new(),
            /* rr, rw, wr, ww */
            rw: vec![0; 4],
        };
        for _ in 0..layers {
            result.rd_result.push(FxHashMap::default());
        }

        result
    }

    pub fn sum(&self) -> usize {
        self.rd_result.first().unwrap().values().sum::<usize>()
    }
}

enum RdMsg {
    Access(u64),
    Block(u64),
}

#[allow(clippy::upper_case_acronyms)]
pub struct HRD {
    block_size: Arc<Vec<u32>>,
    bb_seq: Arc<Mutex<Vec<BasicBlockStats>>>,
    thread_channel: Option<Sender<RdMsg>>,
    thread_handle: Option<JoinHandle<()>>,
    unique_id: u64,
    total: Arc<RwLock<usize>>,
    last_store: bool,
    access_count: u64,
}

impl HRD {
    pub fn new(block_size: Vec<u32>) -> HRD {
        let (thread_channel, recv): (Sender<RdMsg>, Receiver<RdMsg>) = mpsc::channel();
        let bb_seq: Arc<Mutex<Vec<BasicBlockStats>>> = Arc::new(Mutex::new(Vec::new()));
        let bb_size = block_size.clone();
        let total: Arc<RwLock<usize>> = Arc::new(RwLock::new(0));

        let bbseq = Arc::clone(&bb_seq);
        let inner_total = Arc::clone(&total);

        let handle = thread::spawn(move || {
            let mut rd_trees: Vec<LRUSplay<u64>> = Vec::new();
            let mut current_id: u64 = 0;
            let mut bar: Option<ProgressBar> = None;
            let mut count: u64 = 0;

            for _ in bb_size.iter() {
                rd_trees.push(LRUSplay::new());
            }

            while let Ok(msg) = recv.recv() {
                {
                    let total_value = inner_total.read().unwrap();
                    if *total_value > 0 {
                        bar = Some(ProgressBar::new(*total_value as u64));
                    }
                }
                match msg {
                    RdMsg::Block(id) => {
                        current_id = id;
                    }
                    RdMsg::Access(data) => {
                        let mut result: Vec<Option<usize>> = Vec::new();
                        count += 1;

                        /* calculate the rd for each layer and update the tree of it */
                        for (index, &mask) in bb_size.iter().enumerate() {
                            let addr = data & !(mask as u64 - 1);
                            let key = rd_trees[index].access(addr);
                            result.push(key);
                        }

                        let mut bbseq_handle = bbseq.lock().unwrap();
                        let rd_hashs = bbseq_handle.iter_mut().nth(current_id as usize).unwrap();
                        /* for rd dist, only update the deeper layer for infinity value */
                        for (index, &rd) in result.iter().enumerate() {
                            rd_hashs.rd_result[index]
                                .entry(rd)
                                .and_modify(|v| *v += 1)
                                .or_insert(1);
                            if rd.is_some() {
                                break;
                            }
                        }
                        if let Some(progress) = bar.as_ref() {
                            progress.inc(count);
                            count = 0;
                        }
                    }
                }
            }
            if let Some(progress) = bar.as_ref() {
                progress.finish();
            }
        });

        HRD {
            block_size: Arc::new(block_size),
            bb_seq,
            thread_channel: Some(thread_channel),
            thread_handle: Some(handle),
            unique_id: 0,
            total,
            last_store: false,
            access_count: 0,
        }
    }

    pub fn new_block(&mut self, inst: InstructionEvent) {
        if inst.vaddr == inst.block {
            self.bb_seq
                .lock()
                .unwrap()
                .push(BasicBlockStats::new(inst.block, self.block_size.len()));
            self.thread_channel
                .as_ref()
                .unwrap()
                .send(RdMsg::Block(self.unique_id))
                .unwrap();
            self.unique_id += 1;
        }
    }

    pub fn access(&mut self, value: MemoryEvent) {
        /* in fastforward senario, align it with the start of a basic block */
        if self.bb_seq.lock().unwrap().is_empty() {
            return;
        }
        self.thread_channel
            .as_ref()
            .unwrap()
            .send(RdMsg::Access(value.haddr))
            .unwrap();
        let mut rw = 0usize;
        if self.last_store {
            rw = 1 << 1;
        }
        if value.is_store {
            rw |= 1;
        }
        /* update the last operation */
        self.last_store = value.is_store;

        let mut bbs = self.bb_seq.lock().unwrap();
        let bb = bbs.last_mut().unwrap();
        bb.rw[rw] += 1;
        self.access_count += 1;
    }

    pub fn submit_and_write_to_file(&mut self, total: usize, file_path: PathBuf) {
        {
            let mut total_count = self.total.write().unwrap();
            *total_count = total;
        } // use the scope to unlock the mutex

        let _ = self.thread_channel.take();
        self.thread_handle.take().unwrap().join().unwrap();

        let mut file = File::create(file_path).unwrap();
        let block_chain = self.bb_seq.lock().unwrap();
        let statistic_sum: usize = block_chain.iter().map(|i| i.sum()).sum();
        log!(
            "Memory Access: {}, statistic count: {}",
            self.access_count,
            statistic_sum
        );

        for bb in block_chain.iter() {
            let mut content = format!("{}: {{", bb.block_id);
            for (index, layer) in bb.rd_result.iter().enumerate() {
                let mut rd_vec = format!("\"{}\": {{", index);
                for (rd, count) in layer {
                    if rd.is_some() {
                        rd_vec = rd_vec + &format!("\"{:?}\": {}, ", rd.unwrap(), count);
                    } else {
                        rd_vec = rd_vec + &format!("\"None\": {}, ", count);
                    }
                }
                rd_vec = rd_vec.trim_end().to_string();
                rd_vec = rd_vec.trim_end_matches(',').to_string();
                rd_vec += "},";
                content += rd_vec.as_str();
            }
            content += " \"rw\": [";
            for n in &bb.rw {
                content = content + &format!("{},", n);
            }
            content = content.trim_end_matches(',').to_string();
            content += "]}\n";
            file.write_all(content.as_bytes()).unwrap();
        }
    }
}
