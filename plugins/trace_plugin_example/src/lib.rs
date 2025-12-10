/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use clap::{value_parser, Arg, Command};
use trace_plugin::*;

struct {{struct-name}} {
    finish: bool,
}

impl {{struct-name}} {
    pub fn new() -> Self {
        {{struct-name}} {
            finish: false,
        }
    }
}

impl TracePlugin for {{struct-name}} {
    fn instruction(&mut self, inst: InstructionEvent) {
    }

    fn memory(&mut self, mem: MemoryEvent) {
    }

    fn is_finish(&self) -> bool {
        self.finish
    }

    fn finish(&mut self) {
        self.finish = true;
    }
}

#[no_mangle]
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {
    let cmd = Command::new("lib{{project-name}}.so")
        .get_matches_from(args);
    None
}
