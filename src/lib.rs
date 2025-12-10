/***************************************************************************************************
* File Name:        lib.rs
* File Developer:   Zhenguo LIU
* Last Modified:    2025-11-15
*
* The copyright information of this software can be found in the file LICENSE.
*
**************************************************************************************************/

use chrono::{DateTime, Local};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Error, Result};
use ctor::ctor;
use lazy_static::lazy_static;
use libloading::os::unix::{Library, Symbol};
use my_logger::logw;
use qemu_plugin::{
    install::{Args, Info, Value},
    plugin::{HasCallbacks, Plugin, Register, PLUGIN},
    qemu_plugin_register_atexit_cb, qemu_plugin_uninstall, Instruction, MemRW, MemoryInfo,
    PluginId, TranslationBlock, VCPUIndex,
};

use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use std::process;

use rayon::prelude::*;
use std::collections::BTreeMap;
use trace_plugin::{InstructionEvent, MemoryEvent, TracePlugin};
use typed_builder::TypedBuilder;
use virtual_to_physical::VirtToPhysPagemap;
use yaxpeax_x86::amd64::InstDecoder;

lazy_static! {
    static ref MEM_QUEUE: Mutex<Option<SyncSender<MemoryEvent>>> = Mutex::new(None);
    static ref INST_QUEUE: Mutex<Option<SyncSender<InstructionEvent>>> = Mutex::new(None);
    static ref THREAD_HANDLE: Mutex<Vec<Option<JoinHandle<()>>>> = Mutex::new(Vec::new());
    static ref VIR_TO_PHY: Mutex<VirtToPhysPagemap> = Mutex::new(VirtToPhysPagemap::default());
    static ref GLOBAL_STOP: AtomicU64 = AtomicU64::new(0);
    static ref ENABLE_DETAIL: AtomicBool = AtomicBool::new(false);
    static ref FASTFORWARD: AtomicU64 = AtomicU64::new(0);
    static ref LIMIT: AtomicU64 = AtomicU64::new(0);
    static ref GLOBAL_COUNT: AtomicU64 = AtomicU64::new(0);
    static ref ONCE: Mutex<bool> = Mutex::new(false);
    static ref INSTRUCTION_CACHE: Mutex<BTreeMap<u64, String>> = Mutex::new(BTreeMap::new());
    static ref VADDR_TO_PADDR_CACHE: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
}

struct InstructionEventWrapper(InstructionEvent);

impl InstructionEventWrapper {
    fn try_from(value: &Instruction, block: u64) -> Result<Self> {
        let data = value.data();
        let mut disas = String::new();
        let mut haddr = value.haddr();
        if ENABLE_DETAIL.load(Ordering::Relaxed) {
            let vaddr = value.vaddr();
            {
                // Check the instruction cache
                let cache = INSTRUCTION_CACHE.lock().unwrap();
                if let Some(cached_disas) = cache.get(&vaddr) {
                    disas = cached_disas.clone();
                }
            }
            if disas.is_empty() {
                // Decode and cache the instruction
                let decoder = InstDecoder::default();
                disas = decoder
                    .decode_slice(&data)
                    .map(|d| d.to_string())
                    .or_else(|_| value.disas())?;
                {
                    let mut cache = INSTRUCTION_CACHE.lock().unwrap();
                    cache.insert(vaddr, disas.clone());
                }
            }

            haddr = {
                let mut cache = VADDR_TO_PADDR_CACHE.lock().unwrap();
                if let Some(cached_haddr) = cache.get(&vaddr) {
                    *cached_haddr
                } else {
                    let haddr = VIR_TO_PHY
                        .lock()
                        .unwrap()
                        .virtual_to_physical(vaddr)
                        .unwrap_or(0);
                    cache.insert(vaddr, haddr);
                    haddr
                }
            };
        }

        Ok(Self(
            InstructionEvent::builder()
                .tid(0)
                .vaddr(value.vaddr())
                .haddr(haddr)
                .size(value.size())
                .disas(disas)
                .symbol(value.symbol()?)
                .data(data)
                .block(block)
                .build(),
        ))
    }
}

struct MemoryEventWrapper(MemoryEvent);

impl MemoryEventWrapper {
    fn try_from(value: &MemoryInfo, pc: u64, vaddr: u64, block: u64, tid: u32) -> Result<Self> {
        let haddr = if ENABLE_DETAIL.load(Ordering::Relaxed) {
            let mut cache = VADDR_TO_PADDR_CACHE.lock().unwrap();
            if let Some(cached_haddr) = cache.get(&vaddr) {
                *cached_haddr
            } else {
                let haddr = VIR_TO_PHY
                    .lock()
                    .unwrap()
                    .virtual_to_physical(vaddr)
                    .unwrap_or(0);
                cache.insert(vaddr, haddr);
                haddr
            }
        } else {
            0
        };
        Ok(MemoryEventWrapper(
            MemoryEvent::builder()
                .tid(tid)
                .vaddr(vaddr)
                .haddr(haddr)
                .pc(pc)
                .size_shift(value.size_shift())
                .size_bytes(match value.size_shift() {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    3 => 8,
                    _ => 0,
                })
                .sign_extended(value.sign_extended())
                .is_store(value.is_store())
                .big_endian(value.big_endian())
                .block(block)
                .build(),
        ))
    }
}

#[derive(TypedBuilder, Clone, Debug)]
struct Tracer {
    pub plugin_id: u64,
    pub plugins: Vec<Arc<Library>>,
}

impl Tracer {
    pub fn new() -> Self {
        Self::builder().plugin_id(0).plugins(Vec::new()).build()
    }
}

impl HasCallbacks for Tracer {
    fn on_translation_block_translate(
        &mut self,
        _id: PluginId,
        tb: TranslationBlock,
    ) -> Result<()> {
        let mut block_id: u64 = 0;
        for (index, insn) in tb.instructions().enumerate() {
            if index == 0 {
                block_id = insn.vaddr();
            }
            let pc = insn.vaddr();
            insn.register_memory_access_callback(
                move |vcpu_index: VCPUIndex, info: MemoryInfo, vaddr: u64| {
                    let global_count = GLOBAL_COUNT.load(Ordering::Relaxed);
                    let fastforward = FASTFORWARD.load(Ordering::Relaxed);

                    if global_count >= fastforward {
                        let memory_event =
                            MemoryEventWrapper::try_from(&info, pc, vaddr, block_id, vcpu_index)
                                .unwrap()
                                .0;
                        if let Some(q) = MEM_QUEUE.lock().unwrap().as_ref() {
                            let _ = q.send(memory_event);
                        }
                    }
                },
                MemRW::QEMU_PLUGIN_MEM_RW,
            );

            let mut event = InstructionEventWrapper::try_from(&insn, block_id).unwrap();
            insn.register_execute_callback(move |vcpu_index: VCPUIndex| {
                let global_count = GLOBAL_COUNT.load(Ordering::Relaxed);
                let fastforward = FASTFORWARD.load(Ordering::Relaxed);

                if global_count >= fastforward {
                    event.0.tid = vcpu_index;
                    if let Some(q) = INST_QUEUE.lock().unwrap().as_ref() {
                        let _ = q.send(event.0.clone());
                    }
                }
                GLOBAL_COUNT.fetch_add(1, Ordering::Relaxed);
            });
        }
        Ok(())
    }
}

#[derive(TypedBuilder, Clone, Debug)]
pub struct PluginArgs {
    pub trace: Option<String>,
    pub fastforward: u64,
    pub limit: u64,
    pub detail: Option<bool>,
}

impl TryFrom<&Args> for PluginArgs {
    type Error = Error;

    fn try_from(value: &Args) -> Result<Self> {
        Ok(Self::builder()
            .trace(value.parsed.get("trace").and_then(|t| {
                if let Value::String(v) = t {
                    Some(v.clone())
                } else {
                    None
                }
            }))
            .detail(value.parsed.get("detail").map(
                |d| {
                    if let Value::Bool(v) = d {
                        *v
                    } else {
                        false
                    }
                },
            ))
            .fastforward(
                value
                    .parsed
                    .get("ff")
                    .map(|f| {
                        if let Value::Integer(v) = f {
                            *v as u64
                        } else {
                            0
                        }
                    })
                    .expect("Impossible here"),
            )
            .limit(
                value
                    .parsed
                    .get("limit")
                    .map(|l| {
                        if let Value::Integer(v) = l {
                            *v as u64
                        } else {
                            0
                        }
                    })
                    .expect("Impossible here"),
            )
            .build())
    }
}

impl Register for Tracer {
    fn register(&mut self, id: PluginId, args: &Args, _: &Info) -> Result<()> {
        self.plugin_id = id;
        let plugin_args: PluginArgs = PluginArgs::try_from(args)?;
        let mut inst_plugins_queue: Vec<Arc<Mutex<Box<dyn TracePlugin>>>> = Vec::new();
        let mut mem_plugins_queue: Vec<Arc<Mutex<Box<dyn TracePlugin>>>> = Vec::new();
        let mut total_plugins_queue: Vec<Arc<Mutex<Box<dyn TracePlugin>>>> = Vec::new();

        if let Some(params) = plugin_args.trace {
            let params = params.trim_matches('\"');
            let plugins_params: Vec<String> = params
                .split(';')
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .collect();
            for p in plugins_params.iter() {
                logw!("plugin args: {}", p);
                let name = p.split(' ').next().expect("plugin params error");

                unsafe {
                    let lib = Arc::new(Library::open(
                        Some(name),
                        libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_GLOBAL,
                    )?);
                    type PluginRegisterFunc = fn(Vec<String>) -> Option<Box<dyn TracePlugin>>;
                    let register_func: Symbol<PluginRegisterFunc> = lib
                        .get(b"register")
                        .unwrap_or_else(|_| panic!("No register interface in plugin: {}", name));
                    let plugin = register_func(p.split(' ').map(|s| s.to_string()).collect());
                    if let Some(instance) = plugin {
                        let mutex = Arc::new(Mutex::new(instance));

                        inst_plugins_queue.push(mutex.clone());
                        mem_plugins_queue.push(mutex.clone());
                        total_plugins_queue.push(mutex.clone());

                        self.plugins.push(lib);
                    }
                }
            }
            if total_plugins_queue.is_empty() {
                return Err(anyhow!("No plugins given"));
            }
        } else {
            return Err(anyhow!("No plugins given"));
        }

        let detail = plugin_args.detail.unwrap();
        ENABLE_DETAIL.store(detail, Ordering::Relaxed);
        let fastforward = plugin_args.fastforward;
        FASTFORWARD.store(fastforward, Ordering::Relaxed);
        let limit = plugin_args.limit;
        LIMIT.store(limit, Ordering::Relaxed);

        logw!("limit: {}", limit);

        let (sender, receiver): (SyncSender<MemoryEvent>, Receiver<MemoryEvent>) =
            sync_channel(8192);
        let (inst_sender, inst_receiver): (
            SyncSender<InstructionEvent>,
            Receiver<InstructionEvent>,
        ) = sync_channel(8192);
        {
            let mut mem_queue = MEM_QUEUE.lock().unwrap();
            *mem_queue = Some(sender);
            let mut inst_queue = INST_QUEUE.lock().unwrap();
            *inst_queue = Some(inst_sender);
        }

        let inst_plugins_thread = thread::spawn(move || {
            let mut processed_count: u64 = 0;
            let start_time = SystemTime::now();
            let limit = LIMIT.load(Ordering::Relaxed);

            while let Ok(value) = inst_receiver.recv() {
                let count = Mutex::new(0usize);

                inst_plugins_queue.par_iter_mut().for_each(|plugin| {
                    let mut plugin_handle = plugin.lock().unwrap();
                    if !plugin_handle.is_finish() {
                        plugin_handle.instruction(value.clone());
                    } else {
                        *count.lock().unwrap() += 1;
                    }
                });

                processed_count += 1;
                if processed_count % (limit / 1000) == 0 {
                    let elapsed = start_time.elapsed().unwrap();
                    let predicted_end_time =
                        start_time + elapsed.mul_f64((limit as f64) / (processed_count as f64));
                    let datetime: DateTime<Local> = predicted_end_time.into();
                    // print predicted_end_time in a system time
                    logw!(
                        "Processed: {}, Elapsed: {:?}, Predicted End Time: {}",
                        processed_count,
                        elapsed,
                        datetime
                    );
                    eprintln!(
                        "Processed: {}, Elapsed: {:?}, Predicted End Time: {}",
                        processed_count, elapsed, datetime
                    );
                }

                if limit > 0 && limit <= processed_count {
                    GLOBAL_STOP.store(1, Ordering::Relaxed);
                    logw!("Inst plugin thread finish: reach limitation");
                }

                if GLOBAL_STOP.load(Ordering::Relaxed) == 1 {
                    break;
                }

                if *count.lock().unwrap() == inst_plugins_queue.len() {
                    break;
                }
            }

            inst_plugins_queue.par_iter_mut().for_each(|plugin| {
                let mut plugin_handle = plugin.lock().unwrap();
                if !plugin_handle.is_finish() {
                    plugin_handle.finish();
                }
            });
            logw!("Inst plugin thread finish.");
        });

        let mem_plugins_thread = thread::spawn(move || {
            while let Ok(value) = receiver.recv() {
                let count = Mutex::new(0usize);
                mem_plugins_queue.par_iter_mut().for_each(|plugin| {
                    let mut plugin_handle = plugin.lock().unwrap();
                    if !plugin_handle.is_finish() {
                        plugin_handle.memory(value.clone());
                    } else {
                        *count.lock().unwrap() += 1;
                    }
                });

                if GLOBAL_STOP.load(Ordering::Relaxed) == 1
                    || (*count.lock().unwrap() == mem_plugins_queue.len())
                {
                    break;
                }
            }

            mem_plugins_queue.par_iter_mut().for_each(|plugin| {
                let mut plugin_handle = plugin.lock().unwrap();
                if !plugin_handle.is_finish() {
                    plugin_handle.finish();
                }
            });
            logw!("Mem plugin thread finish.");
        });

        let _ = thread::spawn(move || {
            loop {
                let count = total_plugins_queue
                    .iter()
                    .filter(|plugin| {
                        let plugin_handle = plugin.lock().unwrap();
                        !plugin_handle.is_finish()
                    })
                    .count();

                if GLOBAL_STOP.load(Ordering::Relaxed) == 1 || count == 0 {
                    GLOBAL_STOP.store(1, Ordering::Relaxed);
                    break;
                }

                thread::sleep(Duration::from_secs(1));
            }

            if !*ONCE.lock().unwrap() {
                let _ = qemu_plugin_uninstall(id, on_uninstall);
            }
        });

        let mut global_handle = THREAD_HANDLE.lock().unwrap();
        global_handle.push(Some(inst_plugins_thread));
        global_handle.push(Some(mem_plugins_thread));

        qemu_plugin_register_atexit_cb(id, |plugin_id: PluginId| on_uninstall(plugin_id)).unwrap();
        Ok(())
    }
}

impl Plugin for Tracer {}

#[ctor]
fn init() {
    PLUGIN
        .set(Mutex::new(Box::new(Tracer::new())))
        .map_err(|_| anyhow::anyhow!("Failed to set plugin"))
        .expect("Failed to set plugin");
}

fn on_uninstall(_id: u64) {
    *ONCE.lock().unwrap() = true;
    if GLOBAL_STOP.load(Ordering::Relaxed) == 0 {
        GLOBAL_STOP.store(1, Ordering::Relaxed);
    }
    logw!("Qemu Trace Plugin uninstall.");
    let _ = MEM_QUEUE.lock().unwrap().take().unwrap();
    let _ = INST_QUEUE.lock().unwrap().take().unwrap();
    let mut handles = THREAD_HANDLE.lock().unwrap();
    for handle in handles.iter_mut() {
        let h = handle.take().unwrap();
        let _ = h.join();
    }
    logw!("Qemu Trace Plugin finish.");

    let pid = Pid::from_raw(process::id() as i32);
    match kill(pid, Signal::SIGKILL) {
        Ok(_) => logw!("Never happen."),
        Err(e) => logw!("Qemu Trace Plugin failed to kill Qemu: {}", e),
    }
}
