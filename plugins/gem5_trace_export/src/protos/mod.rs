/***************************************************************************************************
* File Name:        mod.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-06-09
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

pub mod generated_with_native {
    include!(concat!(env!("OUT_DIR"), "/generated_with_native/mod.rs"));
}

use flate2::write::GzEncoder;
use flate2::Compression;
use protobuf::MessageFull;
use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;

#[inline]
pub fn protobuf_to_stream<M: MessageFull>(stream: &mut dyn io::Write, packet: M) -> io::Result<()> {
    packet.write_length_delimited_to_writer(stream)?;
    Ok(())
}

pub struct GZFile {
    encoder: Option<GzEncoder<File>>,
}

impl GZFile {
    pub fn new(filename: PathBuf) -> GZFile {
        let mut encoder = GzEncoder::new(File::create(filename).unwrap(), Compression::default());
        encoder.write_all(b"gem5").unwrap();
        Self {
            encoder: Some(encoder),
        }
    }

    pub fn write_to_stream<M: MessageFull>(&mut self, packet: M) -> io::Result<()> {
        protobuf_to_stream(self.encoder.as_mut().unwrap(), packet)
    }

    pub fn close(&mut self) {
        self.encoder.take().unwrap().finish().unwrap();
    }
}
