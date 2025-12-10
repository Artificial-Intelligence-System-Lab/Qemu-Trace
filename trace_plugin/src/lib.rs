/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use serde::{Deserialize, Serialize};
use std::marker::Send;
use typed_builder::TypedBuilder;

#[derive(TypedBuilder, Clone, Debug, Deserialize, Serialize)]
pub struct InstructionEvent {
    pub tid: u32,
    pub vaddr: u64,
    pub haddr: u64,
    pub disas: String,
    pub size: usize,
    pub symbol: Option<String>,
    pub data: Vec<u8>,
    pub block: u64,
}

#[derive(TypedBuilder, Clone, Debug, Deserialize, Serialize)]
pub struct MemoryEvent {
    pub tid: u32,
    pub vaddr: u64,
    pub haddr: u64,
    pub block: u64,
    pub pc: u64,
    pub size_shift: usize,
    pub size_bytes: usize,
    pub sign_extended: bool,
    pub is_store: bool,
    pub big_endian: bool,
}

pub trait TracePlugin: Send + Sync {
    fn instruction(&mut self, inst: InstructionEvent);

    fn memory(&mut self, mem: MemoryEvent);

    fn is_finish(&self) -> bool;

    fn finish(&mut self);
}

// Define a function like below to register this plugin.
//
//#[no_mangle]
//pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
//    let cmd = Command::new("liblog.so")
//        .arg(
//            Arg::new("limit")
//                .short('l')
//                .long("limit")
//                .required(true)
//                .help("How many instructions you want to print")
//                .value_parser(value_parser!(u64)),
//        )
//        .get_matches_from(args);
//    if let Some(limit) = cmd.get_one::<u64>("limit") {
//        Some(Box::new(TraceLogger::new(*limit)))
//    } else {
//        None
//    }
//}
