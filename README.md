# Qemu-Trace

**Qemu-Trace** is a powerful program trace capture and analysis framework built on top of QEMU. It provides a plugin-based architecture for collecting and analyzing program execution traces, including instruction-level and memory access information. The framework is designed to be extensible, allowing researchers and developers to create custom analysis plugins for various use cases such as cache simulation, performance profiling, and program behavior analysis.

## Features

- 🚀 **High Performance**: Built with Rust for maximum performance and memory safety
- 🔌 **Plugin System**: Extensible plugin architecture for custom analysis
- 📊 **Rich Trace Data**: Captures instruction execution, memory accesses, and hardware addresses
- 🛠️ **Easy Integration**: Simple plugin interface with comprehensive documentation
- 🎯 **Multiple Analysis Types**: Supports cache simulation, SimPoint analysis, loop detection, and more

## Setup
1. Please install the nightly version Rust compiler.
2. Install Python dependency (required for QEMU build):
```bash
pip install distlib
```

3. Build the project.
```bash
# build release version (recommended)
cargo build --release

# or build debug version
cargo build
```

> **Note**: One `cargo build` command will build both the QEMU plugin library (`libtrace.so`) and the trace binary. No need to run it twice.

The Qemu version it used is specified by **Cargo.toml**:
```toml
qemu = { version = "9.0.0-v0", features = [
  "plugins",
  "x86_64-linux-user",
  "enable-feature-capstone",
  "enable-feature-avx2",
  "enable-feature-avx512bw",
  "enable-feature-avx512f",
  "binaries",
  "enable-feature-kvm",
] }
qemu-plugin = { version = "9.0.0-v0" }
```
You can check the features supported by this library by searching here: [https://lib.rs/crates/qemu/features](https://lib.rs/crates/qemu/features)

Most time, you don't need to modify this root project, what you only need to do is to implement a new plugin under the **plugins** directory.

And the plugin interface was defined by **trace_plugin** repository.

## Usage

```shell
mkdir output
# if you don't need the disassembling function and hardware addresses, use below command
target/release/trace plugin -t "./plugins/simple-cache-simulation/target/release/libsimple_cache_simulation.so -o ./output/cache.txt -i 10000000"  ./workload/gpt2_rust -- -p ./workload/llama-2-7b-chat.Q2_K.gguf

# or more details, use -d or --detail
target/release/trace plugin -d -t "./plugins/simple-cache-simulation/target/release/libsimple_cache_simulation.so -o ./output/cache.txt -i 10000000"  ./workload/gpt2_rust -- -p ./workload/llama-2-7b-chat.Q2_K.gguf
```
This is a simple example to run the **gpt2_rust** workload with **simple-cache-simulation** plugin. and the *"-o ./output/cache.txt -i 10000000"* is the parameters for the plugin.

The **plugin** is a subcommand of trace program, another subcommand is qemu, you can pass the parameters to the qemu directly by this subcommand.
```shell
target/release/trace qemu -- --version
```
This command will return the qemu version. This subcommand is useful when you want to know the features supported by the qemu we currently used.

## Plugins
The interface for a plugin is very simple, first, you need to implement a trait named **TracePlugin** defined under the **trace_plugin** directory:
```rust
pub trait TracePlugin: Send + Sync {
    fn instruction(&mut self, inst: InstructionEvent);

    fn memory(&mut self, mem: MemoryEvent);

    fn is_finish(&self) -> bool;

    fn finish(&mut self);
}
```
and a register function like below:
```rust
#[no_mangle]  /* don't forget this line */
pub fn register(args: Vec<String>) -> Option<Box<dyn TracePlugin>> {}
```
### InstructionEvent
```rust
pub struct InstructionEvent {
    pub tid: u32,
    pub vaddr: u64,
    pub haddr: u64,
    pub disas: String,
    pub size: usize,
    pub symbol: Option<String>,
    pub data: Vec<u8>,
    pub block: u64, /* represented by the virtual address of the first instruction in the block */
}
```
### MemoryEvent
```rust
pub struct MemoryEvent {
    pub tid: u32,
    pub vaddr: u64,
    pub haddr: u64,
    pub block: u64, /* represented by the virtual address of the first instruction in the block */
    pub pc: u64,
    pub size_shift: usize,
    pub size_bytes: usize,
    pub sign_extended: bool,
    pub is_store: bool,
    pub big_endian: bool,
}
```

You can find some examples under the **plugins** directory.

### Notice!
I provide a cargo generate style template to assist you to quickly get a plugin!
```shell
cargo install cargo-generate
#use local template
cargo generate --path ./plugins/trace_plugin_example
#then you need to input the project name like "jade_trace" in snake case style.
```

### Plugins Compilation
Every plugin is a standard rust library. You can compile it with `cargo build --release` under the home of a plugin.

And add this line in its **Cargo.toml** to declare it as a dynamic library:
```toml
[lib]
crate-type = ["dylib"]
```

