/***************************************************************************************************
* File Name:        trace.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-12-10
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use clap::{Parser, Subcommand};
use memfd_exec::{MemFdExecutable, Stdio};
use qemu::QEMU_X86_64_LINUX_USER;
use std::path::PathBuf;

#[derive(Parser, Debug)]
/// Trace a program with the Jaivana QEMU plugin
struct Args {
    #[clap(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Qemu {
        #[clap(num_args = 1.., last = true)]
        args: Vec<String>,
    },
    Plugin {
        #[clap(short, long)]
        trace_plugins: Vec<String>,

        #[clap(
            short,
            long,
            default_value_t = false,
            help = "Disassemble and find the hardware addresses"
        )]
        detail: bool,

        #[clap(short, long, default_value_t = 0, help = "fastforward instructions")]
        fastforward: u64,

        #[clap(
            short,
            long,
            default_value_t = 0,
            help = "Process how many instructions"
        )]
        limit: u64,

        #[clap(long, help = "libtrace.so path")]
        lib: Option<PathBuf>,

        /// The arguments to the program
        #[clap(num_args = 1.., last = true)]
        workload_and_args: Vec<String>,
    },
}

fn main() {
    let args = Args::parse();
    let command = args.command;

    match command {
        Command::Qemu { args } => {
            let mut exe = MemFdExecutable::new("qemu", QEMU_X86_64_LINUX_USER)
                .args(args)
                .stdin(Stdio::Inherit)
                .stdout(Stdio::Inherit)
                .stderr(Stdio::inherit())
                .spawn()
                .expect("Failed to spawn QEMU");
            exe.wait().expect("Failed to wait for QEMU");
        }
        Command::Plugin {
            trace_plugins,
            detail,
            fastforward,
            limit,
            lib,
            workload_and_args
        } => {
            // Determine plugin path with runtime detection
            let plugin_path = if let Some(lib_path) = lib {
                lib_path
            } else {
                // Try to find libtrace.so at runtime, preferring release build
                let manifest_dir = env!("CARGO_MANIFEST_DIR");
                let release_path = PathBuf::from(format!("{}/target/release/libtrace.so", manifest_dir));
                let debug_path = PathBuf::from(format!("{}/target/debug/libtrace.so", manifest_dir));
                
                if release_path.exists() {
                    release_path
                } else if debug_path.exists() {
                    debug_path
                } else {
                    eprintln!("Error: libtrace.so not found!");
                    eprintln!("Expected locations:");
                    eprintln!("  - {}", release_path.display());
                    eprintln!("  - {}", debug_path.display());
                    eprintln!("\nPlease run 'cargo build --release' first to build the trace library.");
                    std::process::exit(1);
                }
            };

            let trace_plugins = trace_plugins.join(";");

            let mut exe = MemFdExecutable::new("qemu", QEMU_X86_64_LINUX_USER)
                .arg("-cpu")
                .arg("max")
                .arg("-s")
                .arg("1073741824") // 1G
                .arg("-plugin")
                .arg(format!(
                    "{},detail={},ff={},limit={},trace=\"{}\"",
                    plugin_path.canonicalize().unwrap().to_string_lossy(),
                    detail,
                    fastforward,
                    limit,
                    trace_plugins
                ))
                .arg("-d")
                .arg("plugin")
                .arg("-E")
                .arg("OMP_NUM_THREADS=1")
                .arg("--")
                .args(workload_and_args)
                .stdin(Stdio::Inherit)
                .stdout(Stdio::Inherit)
                .stderr(Stdio::inherit())
                .spawn()
                .expect("Failed to spawn QEMU");

            exe.wait().expect("Failed to wait for QEMU");
        }
    }
}
